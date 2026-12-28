//! Opens the window. Its own process: loading the plug-in again after the other host tests, in the
//! same process, trips an X11 close inside the editor.

use std::path::PathBuf;

use lg_host::Backend;

fn bundles(name: &str) -> (PathBuf, PathBuf) {
    let deps = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let so = [deps.join("libsession_drummer.so"), deps.parent().unwrap().join("libsession_drummer.so")]
        .into_iter()
        .find(|p| p.exists())
        .expect("the plug-in library");
    let d = deps.parent().unwrap().join("session-drummer-tests").join(name);
    let _ = std::fs::remove_dir_all(&d);
    let v = d.join("Session Drummer.vst3");
    let inner = v.join("Contents").join(format!("{}-linux", std::env::consts::ARCH));
    std::fs::create_dir_all(&inner).unwrap();
    let c = d.join("SessionDrummer.clap");
    std::fs::copy(&so, &c).unwrap();
    std::fs::copy(&so, inner.join("Session Drummer.so")).unwrap();
    (c, v)
}

fn draw(p: &mut dyn Backend) {
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < 400 {
        p.idle();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn windows_open_inside_the_host() {
    if std::env::var_os("LG_HOST_GUI_TEST").is_none() || !lg_host::editor::x11_available() {
        eprintln!("window check skipped: set LG_HOST_GUI_TEST=1 and DISPLAY to a headless X");
        return;
    }
    let (c, v) = bundles("window");
    let i = lg_host::clap::describe(&c).unwrap().remove(0);
    let mut a = lg_host::clap::ClapPlugin::open(&c, &i.id, 48000.0).unwrap();
    a.open_editor("Session Drummer CLAP").unwrap();
    draw(&mut a);
    assert_eq!(a.editor_window().unwrap().children().len(), 1);
    a.close_editor();
    let i = lg_host::vst3::describe(&v).unwrap().remove(0);
    let mut b = lg_host::vst3::Vst3Plugin::open(&v, &i.id, 48000.0).unwrap();
    b.open_editor("Session Drummer VST3").unwrap();
    draw(&mut b);
    assert_eq!(b.editor_window().unwrap().children().len(), 1);
    b.close_editor();
}
