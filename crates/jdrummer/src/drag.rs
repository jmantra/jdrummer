//! Drag a MIDI file out of the plug-in.
//!
//! On Linux the XDND source runs on its own thread and its own X connection, the way jdrummer's
//! LinuxFileDragSource does: a Qt host that reads the drop on the GUI thread would otherwise wait
//! for a reply that thread cannot give. The file is offered as `text/uri-list` and as Qtractor's
//! `qtractor/file-channel`, and its path is put on the clipboard.
//!
//! macOS and Windows are not built here. The export still writes the file; the platform drag is
//! left to those builds.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Where a drag writes the phrase. Files older than an hour are removed on the next export.
pub fn export_dir() -> PathBuf {
    std::env::temp_dir().join("jdrummer")
}

/// Write `bytes` to `/tmp/jdrummer/<name>.mid` and return the path.
pub fn write_phrase(name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dir = export_dir();
    std::fs::create_dir_all(&dir)?;
    clean_old(&dir);
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    let path = dir.join(format!("{safe}.mid"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

fn clean_old(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let hour = Duration::from_secs(3600);
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("mid") {
            continue;
        }
        let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d > hour);
        if old {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Qtractor's file-channel payload for a format-0 file whose notes are all on channel 10.
/// The track-channel is the MIDI channel counted from 0, so channel 10 is 9.
pub fn qtractor_channel(path: &Path) -> Vec<u8> {
    let path = path.to_string_lossy();
    let mut data = Vec::new();
    data.extend_from_slice(&1u16.to_ne_bytes());
    data.extend_from_slice(&9u16.to_ne_bytes());
    data.extend_from_slice(path.as_bytes());
    data.push(0);
    data
}

fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for c in path.bytes() {
        let unreserved = c.is_ascii_alphanumeric() || matches!(c, b'/' | b'-' | b'_' | b'.' | b'~');
        if unreserved {
            uri.push(c as char);
        } else {
            uri.push('%');
            uri.push_str(&format!("{c:02X}"));
        }
    }
    uri.push_str("\r\n");
    uri
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::os::unix::io::AsRawFd;
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Instant;

    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask, KeyButMask, PropMode,
        SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, Window, WindowClass,
    };
    use x11rb::protocol::Event;
    use x11rb::rust_connection::RustConnection;

    const XDND_VERSION: u32 = 5;

    struct Request {
        uri: String,
        extra: Vec<(String, Vec<u8>)>,
        clipboard: Option<String>,
        drag: bool,
        clip: bool,
    }

    struct Inner {
        req: Mutex<Request>,
        wake: i32,
        usable: AtomicBool,
        drag_active: AtomicBool,
        exit: AtomicBool,
    }

    /// The drag source. Dropping it stops the worker.
    pub struct FileDrag {
        inner: Arc<Inner>,
        thread: Option<JoinHandle<()>>,
    }

    impl FileDrag {
        pub fn new() -> FileDrag {
            let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
            let inner = Arc::new(Inner {
                req: Mutex::new(Request { uri: String::new(), extra: Vec::new(), clipboard: None, drag: false, clip: false }),
                wake,
                usable: AtomicBool::new(false),
                drag_active: AtomicBool::new(false),
                exit: AtomicBool::new(false),
            });
            let (tx, rx) = mpsc::channel();
            let worker = inner.clone();
            let thread = std::thread::Builder::new()
                .name("jdrummer-drag".into())
                .spawn(move || run(worker, tx))
                .ok();
            let _ = rx.recv_timeout(Duration::from_secs(2));
            FileDrag { inner, thread }
        }

        pub fn available(&self) -> bool {
            self.inner.usable.load(Ordering::Relaxed)
        }

        /// Put the path on the clipboard and start dragging the file. The button must still be down.
        pub fn start(&self, path: &Path) -> bool {
            if !self.available() || self.inner.drag_active.swap(true, Ordering::Relaxed) {
                return false;
            }
            let text = path.to_string_lossy().into_owned();
            let mut req = self.inner.req.lock().unwrap();
            req.uri = file_uri(&text);
            req.extra = vec![("qtractor/file-channel".into(), qtractor_channel(path))];
            req.clipboard = Some(text);
            req.drag = true;
            req.clip = true;
            drop(req);
            wake(self.inner.wake);
            true
        }
    }

    impl Drop for FileDrag {
        fn drop(&mut self) {
            self.inner.exit.store(true, Ordering::Relaxed);
            wake(self.inner.wake);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            if self.inner.wake >= 0 {
                unsafe { libc::close(self.inner.wake) };
            }
        }
    }

    fn wake(fd: i32) {
        if fd < 0 {
            return;
        }
        let one = 1u64;
        unsafe { libc::write(fd, &one as *const u64 as *const libc::c_void, 8) };
    }

    struct Atoms {
        aware: Atom,
        selection: Atom,
        enter: Atom,
        position: Atom,
        status: Atom,
        leave: Atom,
        drop: Atom,
        finished: Atom,
        action_copy: Atom,
        uri_list: Atom,
        targets: Atom,
        clipboard: Atom,
        utf8: Atom,
        text: Atom,
        text_plain: Atom,
        text_plain_utf8: Atom,
    }

    fn intern(conn: &RustConnection, name: &str) -> Option<Atom> {
        conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok().map(|r| r.atom)
    }

    fn run(inner: Arc<Inner>, ready: mpsc::Sender<bool>) {
        let Ok((conn, screen)) = RustConnection::connect(None) else {
            let _ = ready.send(false);
            return;
        };
        let root = conn.setup().roots[screen].root;
        let Ok(window) = conn.generate_id() else {
            let _ = ready.send(false);
            return;
        };
        if conn
            .create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new())
            .is_err()
        {
            let _ = ready.send(false);
            return;
        }
        let Some(atoms) = (|| {
            Some(Atoms {
                aware: intern(&conn, "XdndAware")?,
                selection: intern(&conn, "XdndSelection")?,
                enter: intern(&conn, "XdndEnter")?,
                position: intern(&conn, "XdndPosition")?,
                status: intern(&conn, "XdndStatus")?,
                leave: intern(&conn, "XdndLeave")?,
                drop: intern(&conn, "XdndDrop")?,
                finished: intern(&conn, "XdndFinished")?,
                action_copy: intern(&conn, "XdndActionCopy")?,
                uri_list: intern(&conn, "text/uri-list")?,
                targets: intern(&conn, "TARGETS")?,
                clipboard: intern(&conn, "CLIPBOARD")?,
                utf8: intern(&conn, "UTF8_STRING")?,
                text: intern(&conn, "TEXT")?,
                text_plain: intern(&conn, "text/plain")?,
                text_plain_utf8: intern(&conn, "text/plain;charset=utf-8")?,
            })
        })() else {
            let _ = ready.send(false);
            return;
        };
        let _ = conn.flush();
        inner.usable.store(true, Ordering::Relaxed);
        let _ = ready.send(true);

        let mut phase = Phase::Idle;
        let mut uri = String::new();
        let mut clip = String::new();
        let mut extra: Vec<(Atom, Vec<u8>)> = Vec::new();
        let mut target: Window = 0;
        let mut version = 0u32;
        let mut awaiting = false;
        let mut accepts = false;
        let mut px = 0i16;
        let mut py = 0i16;
        let mut sent = (i16::MIN, i16::MIN);
        let mut deadline = Instant::now();
        let xfd = conn.stream().as_raw_fd();

        while !inner.exit.load(Ordering::Relaxed) {
            // Take a drag or a clipboard request.
            {
                let mut req = inner.req.lock().unwrap();
                if req.clip {
                    req.clip = false;
                    clip = req.clipboard.take().unwrap_or_default();
                    let _ = conn.set_selection_owner(window, atoms.clipboard, x11rb::CURRENT_TIME);
                    let _ = conn.set_selection_owner(window, u32::from(AtomEnum::PRIMARY), x11rb::CURRENT_TIME);
                }
                if req.drag {
                    req.drag = false;
                    uri = std::mem::take(&mut req.uri);
                    extra.clear();
                    for (mime, data) in req.extra.drain(..) {
                        if extra.len() < 2 {
                            if let Some(atom) = intern(&conn, &mime) {
                                extra.push((atom, data));
                            }
                        }
                    }
                    let _ = conn.set_selection_owner(window, atoms.selection, x11rb::CURRENT_TIME);
                    phase = Phase::Dragging;
                    target = 0;
                    awaiting = false;
                    accepts = false;
                    sent = (i16::MIN, i16::MIN);
                }
            }
            dispatch(&conn, &atoms, window, &uri, &clip, &extra, target, &mut awaiting, &mut accepts, &mut phase, &inner);
            if phase != Phase::Idle {
                update(
                    &conn, &atoms, window, root, &extra, &mut phase, &mut target, &mut version, &mut awaiting, &mut accepts, &mut px, &mut py,
                    &mut sent, &mut deadline, &inner,
                );
                dispatch(&conn, &atoms, window, &uri, &clip, &extra, target, &mut awaiting, &mut accepts, &mut phase, &inner);
            }
            let _ = conn.flush();
            let timeout = if phase == Phase::Idle { -1 } else { 10 };
            let mut fds = [
                libc::pollfd { fd: xfd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: inner.wake, events: libc::POLLIN, revents: 0 },
            ];
            unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
            let mut buf = 0u64;
            unsafe { libc::read(inner.wake, &mut buf as *mut u64 as *mut libc::c_void, 8) };
        }
        if phase != Phase::Idle && target != 0 {
            send(&conn, target, atoms.leave, window, 0, 0, 0, 0);
            let _ = conn.flush();
        }
        inner.drag_active.store(false, Ordering::Relaxed);
        inner.usable.store(false, Ordering::Relaxed);
    }

    #[derive(PartialEq)]
    enum Phase {
        Idle,
        Dragging,
        Releasing,
        Waiting,
    }

    fn dispatch(
        conn: &RustConnection,
        atoms: &Atoms,
        window: Window,
        uri: &str,
        clip: &str,
        extra: &[(Atom, Vec<u8>)],
        target: Window,
        awaiting: &mut bool,
        accepts: &mut bool,
        phase: &mut Phase,
        inner: &Inner,
    ) {
        while let Ok(Some(ev)) = conn.poll_for_event() {
            match ev {
                Event::SelectionRequest(req) => serve(conn, atoms, &req, uri, clip, extra),
                Event::ClientMessage(msg) if msg.format == 32 => {
                    let d = msg.data.as_data32();
                    if d[0] != target || target == 0 {
                        continue;
                    }
                    if msg.type_ == atoms.status && (*phase == Phase::Dragging || *phase == Phase::Releasing) {
                        *awaiting = false;
                        *accepts = d[1] & 1 != 0;
                    } else if msg.type_ == atoms.finished && *phase == Phase::Waiting {
                        *phase = Phase::Idle;
                        inner.drag_active.store(false, Ordering::Relaxed);
                    }
                }
                _ => {}
            }
        }
        let _ = window;
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        conn: &RustConnection,
        atoms: &Atoms,
        window: Window,
        root: Window,
        extra: &[(Atom, Vec<u8>)],
        phase: &mut Phase,
        target: &mut Window,
        version: &mut u32,
        awaiting: &mut bool,
        accepts: &mut bool,
        px: &mut i16,
        py: &mut i16,
        sent: &mut (i16, i16),
        deadline: &mut Instant,
        inner: &Inner,
    ) {
        let now = Instant::now();
        if *phase == Phase::Waiting {
            if now >= *deadline {
                *phase = Phase::Idle;
                inner.drag_active.store(false, Ordering::Relaxed);
            }
            return;
        }
        if *phase == Phase::Dragging {
            let Ok(cookie) = conn.query_pointer(root) else { return };
            let Ok(ptr) = cookie.reply() else { return };
            *px = ptr.root_x;
            *py = ptr.root_y;
            let down = ptr.mask.contains(KeyButMask::BUTTON1) || ptr.mask.contains(KeyButMask::BUTTON2) || ptr.mask.contains(KeyButMask::BUTTON3);
            let under = ptr.child;
            retarget(conn, atoms, window, under, extra, target, version, awaiting, accepts, sent);
            if !down {
                if *target == 0 {
                    *phase = Phase::Idle;
                    inner.drag_active.store(false, Ordering::Relaxed);
                    return;
                }
                *phase = Phase::Releasing;
                *deadline = now + Duration::from_secs(2);
            }
        }
        if *target != 0 && !*awaiting && (*px, *py) != *sent {
            let packed = ((*px as u32) << 16) | (*py as u32 & 0xffff);
            send(conn, *target, atoms.position, window, 0, packed, x11rb::CURRENT_TIME, atoms.action_copy);
            *sent = (*px, *py);
            *awaiting = true;
        }
        if *phase == Phase::Releasing {
            let answered = !*awaiting && (*px, *py) == *sent;
            if answered || now >= *deadline {
                if *accepts {
                    send(conn, *target, atoms.drop, window, 0, x11rb::CURRENT_TIME, 0, 0);
                    *phase = Phase::Waiting;
                    *deadline = now + Duration::from_secs(10);
                } else {
                    if *target != 0 {
                        send(conn, *target, atoms.leave, window, 0, 0, 0, 0);
                    }
                    *phase = Phase::Idle;
                    inner.drag_active.store(false, Ordering::Relaxed);
                }
            }
        }
        if *phase == Phase::Idle {
            inner.drag_active.store(false, Ordering::Relaxed);
        }
    }

    fn retarget(
        conn: &RustConnection,
        atoms: &Atoms,
        window: Window,
        mut under: Window,
        extra: &[(Atom, Vec<u8>)],
        target: &mut Window,
        version: &mut u32,
        awaiting: &mut bool,
        accepts: &mut bool,
        sent: &mut (i16, i16),
    ) {
        let mut found = 0;
        let mut ver = 0u32;
        for _ in 0..32 {
            if under == 0 {
                break;
            }
            let aware = conn
                .get_property(false, under, atoms.aware, 0u32, 0, 1)
                .ok()
                .and_then(|c| c.reply().ok())
                .filter(|r| r.type_ != u32::from(AtomEnum::NONE) && r.format == 32 && r.value.len() >= 4);
            if let Some(r) = aware {
                ver = u32::from_ne_bytes(r.value[..4].try_into().unwrap());
                found = under;
                break;
            }
            under = conn.query_pointer(under).ok().and_then(|c| c.reply().ok()).map(|p| p.child).unwrap_or(0);
        }
        if found == *target {
            return;
        }
        if *target != 0 {
            send(conn, *target, atoms.leave, window, 0, 0, 0, 0);
        }
        *target = found;
        *version = ver.min(XDND_VERSION);
        *awaiting = false;
        *accepts = false;
        *sent = (i16::MIN, i16::MIN);
        if *target != 0 {
            let t0 = extra.first().map(|e| e.0).unwrap_or(0);
            let t1 = extra.get(1).map(|e| e.0).unwrap_or(0);
            send(conn, *target, atoms.enter, window, *version << 24, atoms.uri_list, t0, t1);
        }
    }

    fn send(conn: &RustConnection, target: Window, ty: Atom, source: Window, d1: u32, d2: u32, d3: u32, d4: u32) {
        let ev = ClientMessageEvent::new(32, target, ty, ClientMessageData::from([source, d1, d2, d3, d4]));
        let _ = conn.send_event(false, target, EventMask::NO_EVENT, ev);
    }

    fn serve(conn: &RustConnection, atoms: &Atoms, req: &x11rb::protocol::xproto::SelectionRequestEvent, uri: &str, clip: &str, extra: &[(Atom, Vec<u8>)]) {
        let property = if req.property == 0 { req.target } else { req.property };
        let is_drag = req.selection == atoms.selection;
        let is_clip = req.selection == atoms.clipboard || req.selection == u32::from(AtomEnum::PRIMARY);
        let mut served = false;
        if req.target == atoms.targets && (is_drag || is_clip) {
            let mut types = vec![atoms.targets];
            if is_drag {
                types.push(atoms.uri_list);
                types.extend(extra.iter().map(|e| e.0));
            } else {
                types.extend([atoms.utf8, atoms.text_plain_utf8, atoms.text_plain, atoms.text, u32::from(AtomEnum::STRING)]);
            }
            let mut bytes = Vec::new();
            for t in &types {
                bytes.extend_from_slice(&t.to_ne_bytes());
            }
            let _ = conn.change_property(PropMode::REPLACE, req.requestor, property, AtomEnum::ATOM, 32, types.len() as u32, &bytes);
            served = true;
        } else if is_drag && req.target == atoms.uri_list {
            let _ = conn.change_property(PropMode::REPLACE, req.requestor, property, atoms.uri_list, 8, uri.len() as u32, uri.as_bytes());
            served = true;
        } else if is_drag {
            if let Some((_, data)) = extra.iter().find(|(t, _)| *t == req.target) {
                let _ = conn.change_property(PropMode::REPLACE, req.requestor, property, req.target, 8, data.len() as u32, data);
                served = true;
            }
        } else if is_clip
            && (req.target == atoms.utf8
                || req.target == atoms.text_plain_utf8
                || req.target == atoms.text_plain
                || req.target == atoms.text
                || req.target == u32::from(AtomEnum::STRING))
        {
            let ty = if req.target == atoms.text { atoms.utf8 } else { req.target };
            let _ = conn.change_property(PropMode::REPLACE, req.requestor, property, ty, 8, clip.len() as u32, clip.as_bytes());
            served = true;
        }
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: req.time,
            requestor: req.requestor,
            selection: req.selection,
            target: req.target,
            property: if served { property } else { 0 },
        };
        let _ = conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify);
        let _ = conn.flush();
    }
}

#[cfg(target_os = "linux")]
pub use linux::FileDrag;

#[cfg(not(target_os = "linux"))]
pub struct FileDrag;

#[cfg(not(target_os = "linux"))]
impl FileDrag {
    pub fn new() -> FileDrag {
        FileDrag
    }
    pub fn available(&self) -> bool {
        false
    }
    pub fn start(&self, _path: &Path) -> bool {
        false
    }
}
