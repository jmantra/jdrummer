# jdrummer overview

jdrummer is a drum instrument. One library builds a VST3, a CLAP, and a standalone app. The window chooses a drummer, a kit, or a MIDI groove. That choice becomes a phrase of notes. Preview plays the phrase through the current kit. Dragging the phrase strip writes a MIDI file the DAW can drop.

```mermaid
flowchart LR
  window[WindowAndPanel] --> session[Session]
  session --> notes[PhraseNotes]
  notes --> engine[Engine]
  midiIn[HostMidi] --> engine
  engine --> kit[KitEngine]
  kit --> audio[MainStereo]
  kit --> outs[SixteenPadBuses]
  notes --> drag[MidiDrag]
```

## How it works

The plugin has two threads that share one `Session`.

The window thread edits the session: drummer, kit, groove, XY pad, knobs, Details, Manual grid, bars, Preview. Each edit rebuilds the notes and writes the session back under a mutex.

The audio thread copies those notes when `generation` changes, opens the kit named by `kit_key()`, and renders Main stereo plus 16 dry pad buses. Incoming MIDI always plays the kit. Preview is what loops the phrase. Host transport does not play the phrase, so a DAW MIDI region can play the kit and stop when the region ends. Main always carries the full mix. Each extra bus carries one drum group, using the same GM note map as main-branch jdrummer.

A phrase comes from one of two sources:

- A drummer generates notes in `lg-players`.
- A groove loads embedded MIDI, converts 192 ticks to 960, then the same controls reshape those notes.

`Session::rebuild` is the join point. It generates or loads, applies controls, applies the manual grid, and bumps `generation`.

Kit keys:

- `sample:drums-modern:0` and the other sampled kits, falling back to a synthesized kit if the sample library is missing
- `synth:0` through `synth:6`
- `dmd:0` through `dmd:4`

Choosing a kit keeps the current drummer or groove. Choosing a groove keeps the current kit. Choosing a drummer leaves groove mode and returns to that drummer’s generated phrase on the last kit.

Phrase length follows the time signature. Generated phrases are 4/4, 3840 ticks per bar. A 3/4 or 6/8 groove uses 2880 ticks per bar. Preview, the ruler, the manual grid, and the drag file all use that length.

Save and restore write the session as text, including kit and groove id. Preview is not restored as playing.

## Plugin crate: `crates/jdrummer`

### `src/lib.rs`

This is the plugin itself: name, audio layout, process loop, and the VST3/CLAP exports.

```1:16:crates/jdrummer/src/lib.rs
//! jdrummer as a VST3 and CLAP plug-in and an app of its own.

pub mod app;
pub mod drag;
pub mod engine;
pub mod matcher;
pub mod midi;
pub mod pads;
mod shared;
mod window;
```

Lines 1–16 declare the modules. `app` is the standalone entry. `drag` and `midi` export the phrase. `engine` plays it. `shared` holds parameters and the session. `window` is the editor.

```18:29:crates/jdrummer/src/lib.rs
pub struct Jdrummer {
    engine: Engine,
    shared: Arc<Shared>,
    rate: f32,
}
```

Lines 18–29 own the engine, the shared session, and the sample rate. Default builds a new `Shared` and an engine pointed at it.

```31:57:crates/jdrummer/src/lib.rs
impl Plugin for Jdrummer {
    const NAME: &'static str = "jdrummer";
    const VENDOR: &'static str = "jmantra and Bramble Apps";
    ...
    fn activate(...) { ... self.engine.start(b.sample_rate); true }
    fn reset(&mut self) { self.engine.reset(); }
```

Lines 52–85 set the plugin identity, Main stereo plus 16 named stereo aux outputs, MIDI input, and sample-accurate automation. The aux names are Kick, Snare, HiHat Closed, HiHat Open, Tom Low, Tom Mid, Tom High, Crash, Ride, Rim, Clap, Tambourine, Cowbell, Perc 1, Perc 2, and Perc 3. `params` returns `Shared`. `editor` opens the window. `activate` starts the engine at the host rate. `reset` clears pending notes and the preview clock.

```58:88:crates/jdrummer/src/lib.rs
    fn process(...) {
        ...
            (t.tempo.filter(|b| *b > 0.0).unwrap_or(120.0), false, t.pos_beats.unwrap_or(0.0))
        ...
        let phrase_ticks = self.shared.doc.try_lock().map(|s| s.length_ticks()).unwrap_or(8 * 3840).max(1) as f64;
        while at < n {
            ...
            self.engine.event(e, tick);
            ...
            self.engine.render_multi(&mut l[at..to], &mut r[at..to], host_tick, playing, preview, bpm);
            copy_groups(aux, self.engine.groups(), at, to);
```

The audio callback takes tempo from the host. `playing` is forced false, so the host transport does not loop the phrase. The buffer is split at each MIDI event. Each event is converted to a phrase tick using `length_ticks()`, so 3/4 and 6/8 grooves wrap at the right place. Then the engine renders that slice to Main and fills the 16 group buffers. `copy_groups` writes those groups into any aux outputs the host provided. Missing aux buffers are skipped, so a stereo-only host still hears Main.

```91:105:crates/jdrummer/src/lib.rs
impl ClapPlugin for Jdrummer { ... }
impl Vst3Plugin for Jdrummer { ... }
nice_export_clap!(Jdrummer);
nice_export_vst3!(Jdrummer);
```

Lines 91–105 publish the CLAP id, VST3 class id, and the two plugin exports.

### `src/main.rs` and `src/app.rs`

```1:3:crates/jdrummer/src/main.rs
fn main() {
    jdrummer::app::run();
}
```

The standalone binary just calls `app::run`.

```1:5:crates/jdrummer/src/app.rs
//! The standalone app. MIDI keyboards are the wrapper's business.

pub fn run() {
    nice_plug::prelude::nice_export_standalone::<crate::Jdrummer>();
}
```

`nice_export_standalone` opens the same plugin as an app. Keyboard MIDI is handled by that wrapper.

### `src/shared.rs`

This is the bridge between the host, the window, and the audio thread.

```10:20:crates/jdrummer/src/shared.rs
pub struct Shared {
    pub complexity: FloatParam,
    pub intensity: FloatParam,
    pub fills: FloatParam,
    pub swing: FloatParam,
    pub bars: FloatParam,
    pub preview: FloatParam,
    pub doc: Mutex<Session>,
    pub loaded: AtomicU64,
}
```

Lines 10–20 expose six host parameters and the locked session. `loaded` tells an open window that the host restored a save.

```22:35:crates/jdrummer/src/shared.rs
    pub fn new() -> Shared {
        let s = Session::default();
        Shared {
            complexity: FloatParam::new("Complexity", s.params.complexity, ...),
            ...
            preview: FloatParam::new("Preview", 0.0, ...),
```

Lines 22–35 create the default session and matching parameters.

```37:62:crates/jdrummer/src/shared.rs
    pub fn apply_host(&self, s: &mut Session) {
        ...
        if dirty {
            s.rebuild();
        }
    }
```

Lines 37–62 copy host automation into the session. Complexity, intensity, fills, swing, and bars rebuild the notes when they move. Preview is copied without a rebuild.

```65:88:crates/jdrummer/src/shared.rs
unsafe impl Params for Shared {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> { ... }
    fn serialize_fields(&self) -> BTreeMap<String, String> {
        let s = self.doc.lock().unwrap();
        BTreeMap::from([("session".into(), s.write())])
    }
    fn deserialize_fields(&self, f: &BTreeMap<String, String>) {
        ...
            self.loaded.fetch_add(1, Ordering::Relaxed);
```

Lines 65–88 list the parameters for the host and save or restore the whole session text.

### `src/window.rs`

The editor owns undo, search strings, and the drag source. The panel talks to `Editor`, which holds a local session copy.

```19:29:crates/jdrummer/src/window.rs
pub struct Window {
    shared: Arc<Shared>,
    gui: Option<GuiContext>,
    undo: Vec<String>,
    picking: bool,
    drummer_query: String,
    kit_query: String,
    groove_query: String,
    drag: FileDrag,
    seen: u64,
}
```

Lines 19–29 keep the shared session, undo stack, browser state, and drag worker.

```31:51:crates/jdrummer/src/window.rs
    fn sync_params(&self, s: &Session) {
        ...
            (&self.shared.complexity, s.params.complexity),
            ...
            (&self.shared.preview, if s.preview { 1.0 } else { 0.0 }),
```

Lines 31–51 push window edits back to the host parameters.

```53:70:crates/jdrummer/src/window.rs
impl DrummerHost for Window {
    fn session(&mut self) -> &mut Session {
        unreachable!("session is served from the local copy")
    }
```

Lines 53–70 are stubs. The panel never talks to `Window` directly.

```72:123:crates/jdrummer/src/window.rs
impl DrummerHost for Editor<'_> {
    fn edit(...) {
        let before = self.local.write();
        f(self.local);
        self.local.rebuild();
        ...
        self.commit();
    }
    fn regenerate(&mut self) {
        ...
        self.local.params = self.local.params.regenerated();
        self.local.rebuild();
```

Lines 78–123 implement the panel. `edit` snapshots the session, applies the change, rebuilds, and pushes undo if the text changed. `regenerate` keeps the groove or drummer and changes the seed. `drag_phrase` writes MIDI named after the groove or character.

```125:136:crates/jdrummer/src/window.rs
    fn commit(&mut self) {
        {
            let mut doc = self.win.shared.doc.lock().unwrap();
            *doc = self.local.clone();
        }
        self.win.sync_params(self.local);
    }
```

Lines 125–136 write the local session back.

```143:161:crates/jdrummer/src/window.rs
pub fn editor(shared: Arc<Shared>) -> Option<EguiEditor<Window>> {
    let state = EguiEditorState::from_size(LogicalSize::new(panel::W as f64, panel::H as f64), 1.0);
```

Lines 143–161 create a resizable 1100×640 editor.

```163:202:crates/jdrummer/src/window.rs
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut nice_plug_egui::Frame) {
        ...
        let mut local = self.shared.doc.lock().unwrap().clone();
        if loaded != self.seen {
            self.seen = loaded;
            self.undo.clear();
        }
        ...
            ed.win.shared.apply_host(ed.local);
            panel::show(ui, &mut ed, &mut picking, &mut drummer_query, &mut kit_query, &mut groove_query);
            ed.commit();
```

Lines 170–198 are one frame. The window clones the session, reloads after a host restore, applies host automation, draws the panel, and commits.

### `src/engine.rs`

The engine plays the phrase and incoming MIDI through one kit.

```16:44:crates/jdrummer/src/engine.rs
enum Kit {
    Synth(StudioDrumKit),
    Machine(DrumMachineDesigner),
    Sampled(SampledInstrument),
}
```

Lines 16–44 wrap the three kit engines behind note-on, note-off, and render.

```46:61:crates/jdrummer/src/engine.rs
fn open_kit(key: &str, rate: f32) -> Kit {
    if let Some(style) = key.strip_prefix("dmd:") {
        return Kit::Machine(DrumMachineDesigner::with_style(rate, style.parse().unwrap_or(0)));
    }
    if let Some(rest) = key.strip_prefix("sample:") {
        ...
        if let Some(s) = SampledInstrument::load(id, rate) {
            return Kit::Sampled(s);
        }
        return Kit::Synth(StudioDrumKit::with_kit(rate, synth));
    }
```

Lines 46–61 open a drum machine, a sampled kit, or a synthesized kit. A missing sample library falls back to the matching synth kit.

```68:104:crates/jdrummer/src/engine.rs
pub struct Engine {
    ...
    notes: Vec<Note>,
    bars: u32,
    phrase_len: u32,
    seen_gen: u64,
    preview_tick: f64,
    pending: Vec<Pending>,
    brush_sweep: bool,
}
```

Lines 68–99 hold the current notes, phrase length, preview clock, and scheduled note-offs.

```119:146:crates/jdrummer/src/engine.rs
    fn pull(&mut self) {
        let Ok(mut s) = self.shared.doc.try_lock() else { return };
        self.shared.apply_host(&mut s);
        ...
        if s.generation != self.seen_gen {
            self.notes = s.notes.clone();
            self.phrase_len = s.length_ticks();
```

Lines 114–136 copy the session if the lock is free. A new generation copies notes and phrase length. A kit-key change reopens the kit.

```145:159:crates/jdrummer/src/engine.rs
    pub fn event<S>(&mut self, e: NoteEvent<S>, _tick: u32) {
        ...
                self.kit.note_on(pitch, vel);
```

Lines 145–159 play host MIDI on the kit.

```171:210:crates/jdrummer/src/engine.rs
    pub fn render_multi(...) {
        self.render_inner(..., true);
    }
```

`render` keeps the old Main-only path for tests. `render_multi` is what the plugin calls. It renders Main as before, and also asks the kit to fan each dry hit out to its jdrummer group. Matcher clip audio and the Main peak limiter stay on Main. Preview advances its own clock. When neither host phrase playback nor Preview is active, sounding notes are released. Then due note-offs fire and the kit renders.

```212:253:crates/jdrummer/src/engine.rs
    fn trigger(&mut self, t0: f64, t1: f64, len: f64) {
        ...
        if wrapped {
            ...
            self.hits(0.0, t1 - len, 0.0);
        }
    }
    fn hits(...) {
        ...
                if self.kit_key.starts_with("sample:drums-brush") && !self.brush_sweep {
                    if pitch == 39 {
                        pitch = 38;
```

Lines 212–253 start notes whose positions fall in the slice, including a loop wrap. On the sampled Brush Kit, ghost notes are kept from triggering the long sweep samples unless a brush drummer is in Sweep mode.

```256:258:crates/jdrummer/src/engine.rs
    pub fn previewing(&self) -> bool {
        self.shared.doc.try_lock().map(|s| s.preview).unwrap_or(false) || self.shared.preview.value() > 0.5
    }
```

Preview is on if either the session flag or the host Preview parameter is on.

### `src/midi.rs`

This writes and reads the phrase MIDI file.

```7:40:crates/jdrummer/src/midi.rs
pub fn write(notes: &[Note], bpm: f32) -> Vec<u8> {
    ...
        events.push((n.pos, 0x99, n.pitch, n.velocity.max(1)));
        events.push((n.pos.saturating_add(n.len.max(1)), 0x89, n.pitch, 0));
```

Lines 7–40 write a format-0 file at 960 ticks, with a tempo event and channel-10 notes.

```42:56:crates/jdrummer/src/midi.rs
fn write_vlq(out: &mut Vec<u8>, mut v: u32) {
```

Lines 42–56 encode MIDI variable-length deltas.

```58:98:crates/jdrummer/src/midi.rs
pub fn note_ons(bytes: &[u8]) -> Vec<(u32, u8, u8)> {
```

Lines 58–98 read note-ons back from a format-0 file. Tests use this to check the export.

```100:128:crates/jdrummer/src/midi.rs
fn read_vlq(...)
...
    fn phrase_midi_matches_the_notes() {
```

Lines 100–128 decode deltas and check that a default phrase round-trips.

### `src/drag.rs`

This writes the MIDI file and, on Linux, drags it with XDND.

```16:45:crates/jdrummer/src/drag.rs
pub fn export_dir() -> PathBuf {
    std::env::temp_dir().join("jdrummer")
}
pub fn write_phrase(name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    ...
    clean_old(&dir);
```

Lines 16–45 write `/tmp/jdrummer/<name>.mid` and delete MIDI files older than an hour.

```47:72:crates/jdrummer/src/drag.rs
pub fn qtractor_channel(path: &Path) -> Vec<u8> {
    ...
    data.extend_from_slice(&9u16.to_ne_bytes());
...
fn file_uri(path: &str) -> String {
```

Lines 47–72 build Qtractor’s channel payload and a `file://` URI.

```74:132:crates/jdrummer/src/drag.rs
mod linux {
    ...
        pub fn new() -> FileDrag {
            let wake = unsafe { libc::eventfd(...) };
            ...
                .spawn(move || run(worker, tx))
```

Lines 114–132 start a drag thread with its own X connection, so a Qt host is not blocked on the GUI thread.

```134:166:crates/jdrummer/src/drag.rs
        pub fn start(&self, path: &Path) -> bool {
            if !self.available() || self.inner.drag_active.swap(true, Ordering::Relaxed) {
                return false;
            }
```

Lines 138–153 refuse a second drag until the first finishes, then offer the URI, Qtractor payload, and clipboard path.

```200:311:crates/jdrummer/src/drag.rs
    fn run(inner: Arc<Inner>, ready: mpsc::Sender<bool>) {
        ...
        while !inner.exit.load(Ordering::Relaxed) {
```

Lines 200–311 create a hidden X window, intern XDND atoms, and poll until exit. While dragging, the loop runs every 10 ms.

```313:424:crates/jdrummer/src/drag.rs
    enum Phase { Idle, Dragging, Releasing, Waiting }
    fn dispatch(...) { ... XdndFinished ... drag_active = false }
    fn update(...) { ... query_pointer ... XdndDrop }
```

Lines 313–424 track the pointer, send position, drop when the button is released, and clear `drag_active` on `XdndFinished` so the next drag can start.

```427:529:crates/jdrummer/src/drag.rs
    fn retarget(...) { ... XdndAware ... XdndEnter }
    fn serve(...) { ... text/uri-list ... clipboard }
```

Lines 427–529 find the window under the pointer and answer selection requests with the file URI or clipboard path.

```532:549:crates/jdrummer/src/drag.rs
#[cfg(not(target_os = "linux"))]
pub struct FileDrag;
```

On other systems the file is still written; the OS drag is a stub.

### Tests

`tests/host.rs` loads CLAP and VST3, plays a MIDI note, turns Preview on, saves state, and checks the drag export.

`tests/window.rs` opens both editors when `LG_HOST_GUI_TEST` and an X display are set.

## Window crate: `crates/session-ui`

### `src/lib.rs`

```1:9:crates/session-ui/src/lib.rs
//! jdrummer's window: the look, the session, and the panel.

pub mod glyphs;
pub mod grooves;
pub mod look;
pub mod manual;
pub mod panel;
pub mod session;
pub mod theme;
```

This crate is the session model, the panel, grooves, and the look.

### `build.rs`

```7:28:crates/session-ui/build.rs
fn main() {
    let root = manifest.join("../../Grooves");
    ...
    collect(&root, &root, &mut files);
    ...
            "    GrooveFile {{ id: {id:?}, genre: {genre:?}, name: {name:?}, bytes: include_bytes!({path:?}) }},\n",
    ...
    fs::write(dest, out).unwrap();
}
```

Lines 7–28 scan `Grooves`, sort the MIDI files, and write `groove_catalog.rs` with `include_bytes!` for each file.

```30:47:crates/session-ui/build.rs
fn collect(...) {
    ...
        let id = format!("{genre}/{name}");
```

Lines 30–47 walk genre folders. The id is `genre/name`, such as `rockballad/rockballad_01`.

### `src/session.rs`

This is the saved state and the rebuild.

```13:16:crates/session-ui/src/session.rs
pub const BARS_MIN: u32 = 1;
pub const BARS_MAX: u32 = 32;
pub const BARS_DEFAULT: u32 = 8;
```

Lines 13–16 set phrase length limits.

```28:45:crates/session-ui/src/session.rs
pub const KITS: &[KitChoice] = &[
    KitChoice { id: "sample:drums-modern:0", name: "Studio Kit", group: "Sampled", aliases: &["Coast", ...] },
    ...
];
pub fn kit_matches(...)
```

Lines 28–45 list the kits. Search matches name, group, or character kit names such as Coast and Door.

```99:143:crates/session-ui/src/session.rs
pub struct Session {
    pub params: DrummerParams,
    pub manual: DrumManual,
    pub bars: u32,
    ...
    pub kit: Option<String>,
    pub groove: Option<String>,
    pub signature: (u8, u8),
    pub notes: Vec<Note>,
    pub generation: u64,
```

Lines 99–143 hold everything the window edits. Default builds Open Rock, 8 bars, and immediately rebuilds.

```145:188:crates/session-ui/src/session.rs
    pub fn length_ticks(&self) -> u32 {
        self.bars.clamp(BARS_MIN, BARS_MAX) * lg_players::bar_ticks(self.signature).max(1)
    }
    pub fn kit_map(&self) -> KitMap {
        if self.groove.is_some() {
            if self.kit_key().starts_with("dmd:") { KitMap::DrumMachineDesigner } else { KitMap::DrumKitDesigner }
```

Lines 150–188 compute phrase length from the current signature. A groove uses the playing kit’s map. Rebuild either loads and shapes a groove or generates a drummer phrase, then applies the manual grid.

```190:237:crates/session-ui/src/session.rs
    fn generated_notes(&self) -> Vec<Note> {
        let mut spec = RegionSpec::new(0, self.length_ticks(), (4, 4));
        ...
        generate(&self.params, &spec, follow)
    }
    pub fn choose_character(...) {
        ...
        self.groove = None;
        self.signature = (4, 4);
```

Lines 190–237 generate a 4/4 drummer phrase. Choosing a character leaves groove mode and keeps the kit. Choosing a kit rebuilds only in groove mode, so drum-machine remapping can run. Choosing a groove keeps the kit.

```239:284:crates/session-ui/src/session.rs
    pub fn kit_label(&self) -> String { ... }
    pub fn kit_key(&self) -> String {
        if let Some(id) = self.kit.as_deref() { ... return id.to_string(); }
        let c = self.params.character();
        if c.electronic() {
            format!("dmd:{}", c.synth_kit)
        } else if !c.sample.is_empty() {
            format!("sample:{}:{}", c.sample, c.synth_kit)
```

Lines 239–284 name the kit for the title and choose the engine key: override first, then the character’s drum machine, sampled kit, or synth kit.

```286:435:crates/session-ui/src/session.rs
    pub fn write(&self) -> String {
        let mut s = String::from("jdrummer 1\n");
        ...
        line(&mut s, "groove", self.groove.as_deref().unwrap_or(""));
    pub fn read(text: &str) -> Option<Session> {
        ...
        s.preview = false;
        s.rebuild();
```

Lines 286–435 write and read one `key value` line per setting, including kit, groove, and the manual grid. A load always rebuilds and starts with Preview off.

Lines 437–557 are tests: kit override, groove load, control changes, drummer return, drum-machine remap, waltz bar length, old saves, and kit search.

### `src/panel.rs`

This draws the window. It does not own the session; it calls `DrummerHost`.

```14:34:crates/session-ui/src/panel.rs
pub const W: f32 = 1100.0;
pub const H: f32 = 640.0;
pub trait DrummerHost {
    fn session(&mut self) -> &mut Session;
    fn edit(&mut self, f: &mut dyn FnMut(&mut Session));
    fn regenerate(&mut self);
    fn undo(&mut self);
    fn set_preview(&mut self, on: bool);
    fn preview(&self) -> bool;
    fn drag_phrase(&mut self);
}
```

Lines 14–34 set the window size and the host callbacks.

```36:79:crates/session-ui/src/panel.rs
pub fn show(...) {
    ...
    let who = if let Some(groove) = host.session().groove_label() {
        format!("{groove}  ·  {kit}")
    } else {
        format!("{}  ·  {}  ·  {}", ch.personality, ch.name, kit)
    };
```

Lines 36–79 lay out title, control bar, ruler, phrase strip, and body. The title shows the groove and kit, or the drummer and kit. Undo, regenerate, and Preview sit on the right.

```83:93:crates/session-ui/src/panel.rs
    // Phrase length.
    let bars = host.session().bars;
```

Lines 83–93 draw the bars control.

```149:172:crates/session-ui/src/panel.rs
    // Ruler and phrase strip. Dragging the strip writes a MIDI file and starts the OS drag.
    let len = host.session().length_ticks().max(1) as f32;
    ...
    if strip_resp.drag_started() {
        host.drag_phrase();
    }
```

Lines 149–172 draw bar numbers and note ticks using the real phrase length, then start a drag.

```174:199:crates/session-ui/src/panel.rs
    if *picking {
        character_browser(...);
        return;
    }
    ...
        1 => details(...),
        2 => manual(...),
        _ => main_tab(...),
```

Lines 174–199 show the browser or the Main, Details, and Manual tabs.

```206:246:crates/session-ui/src/panel.rs
fn main_tab(...) {
    xy_pad(...);
    knob(..., "Fills", ...);
    ...
    knob(..., "Hi-Hat", ...);
    // Kit sections: Kick & Snare, Hi-Hat / Cymbal, Percussion
```

Lines 206–246 are the XY pad, the six knobs, and the three kit-piece level sliders.

```248:313:crates/session-ui/src/panel.rs
fn details(...) {
    slider(..., "Dynamics", ...);
    ...
    choice(..., "Toms", ...);
```

Lines 248–313 are Dynamics, Fill Complexity, Phrase Variation, tempo, snare, tom/cymbal/percussion choices, and the Toms/Crashes switches. Brush drummers also get Taps/Sweep.

```315:335:crates/session-ui/src/panel.rs
fn manual(...) {
    for (row, (name, _)) in MANUAL_ROWS.iter().enumerate() {
        ...
        for step in 0..16 {
```

Lines 315–335 draw six rows of sixteen steps, plus a mute button per row.

```345:468:crates/session-ui/src/panel.rs
fn character_browser(...) {
    let col_w = (body.width() - gap * 4.0) / 3.0;
    ...
    "Drummer" ... "Kit" ... "Grooves"
```

Lines 345–468 are three searchable columns. Drummer and groove lists group by genre when the search is empty. Picking a drummer, kit, or groove calls the matching session method.

```471:552:crates/session-ui/src/panel.rs
fn xy_pad(...)  // x = complexity, y = intensity
fn knob(...)
fn slider(...)
fn choice(...)
fn button(...)
fn icon_button(...)
```

Lines 471–552 are the drawn controls. Dragging a knob or pad calls `host.edit`, which rebuilds.

### `src/grooves.rs`

This loads embedded MIDI and turns it into phrase notes.

```6:42:crates/session-ui/src/grooves.rs
pub struct GrooveFile { id, genre, name, bytes }
include!(concat!(env!("OUT_DIR"), "/groove_catalog.rs"));
pub fn catalog() -> &'static [GrooveFile]
pub fn find(id: &str) -> Option<Groove>
pub fn matches(...)
```

Lines 6–42 expose the catalog, look up one groove, and match a search.

```44:66:crates/session-ui/src/grooves.rs
fn decode(file: &GrooveFile) -> Option<Groove> {
    ...
        let pos = n.pos * scale_num / scale_den;
        let len = (n.len * scale_num / scale_den).max(1);
```

Lines 44–66 scale file ticks to 960, keep note lengths, and count bars from the file’s time signature.

```68:92:crates/session-ui/src/grooves.rs
pub fn fit_bars(...) {
    ...
        offset += source_len;
```

Lines 68–92 repeat or trim the groove to the Bars control.

```94:140:crates/session-ui/src/grooves.rs
pub fn map_pitch(pitch: u8, kit: KitMap) -> u8 {
    if kit == KitMap::DrumKitDesigner {
        return pitch;
    }
    let piece = gm_piece(pitch);
    kit.note(piece)
}
```

Lines 94–140 leave General MIDI notes alone on acoustic kits and remap them onto drum-machine pads.

```155:249:crates/session-ui/src/grooves.rs
fn parse_midi(bytes: &[u8]) -> Option<Parsed> {
    ...
                if meta == 0x58 && mlen >= 2 && i + 1 < end {
                    signature = (bytes[i].max(1), 1u8 << bytes[i + 1].min(7));
                }
    ...
        if let Some((i, (t, _))) = offs.iter().enumerate().find(...) {
            len = (t - pos).max(1);
```

Lines 155–249 read a format-1 file, keep the time signature, pair note-ons with note-offs, and default a missing length to a sixteenth.

```251:411:crates/session-ui/src/grooves.rs
pub fn shape(...) {
    ...
        if !params.kick_snare.on() && matches!(family, Family::Kick | Family::Snare) {
            continue;
        }
        ...
        vel *= 0.25 + 0.75 * intensity;
        ...
            SwingType::Eighths if in_beat.abs_diff(beat_t / 2) < 12 => pos += swing * beat_t as f32 / 6.0,
        ...
            pitch: map_pitch(pitch, kit),
```

Lines 251–411 start from the MIDI notes and apply the current controls: kit-piece mutes, complexity thinning, ghost and hi-hat levels, fills and Fill Complexity on the last bar, Phrase Variation on later bars, snare/tom/cymbal/percussion choices, intensity, dynamics, half/double time, swing, feel, humanize, then kit mapping. If Percussion is on and no percussion notes remain, a generated percussion part is added. Unplayable percussion pitches such as 28 and 110 map to Shaker.

Lines 413–465 decode VLQ values and test that all 1,005 grooves load, including 4/4, 3/4, and 6/8.

### `src/manual.rs`

```6:27:crates/session-ui/src/manual.rs
pub const MANUAL_ROWS: [(&str, Family); 6] = [
    ("Kick", Family::Kick),
    ...
];
pub struct DrumManual {
    pub steps: [[bool; 16]; 6],
    pub muted: [bool; 6],
}
```

Lines 6–27 define the six rows and the 16-step grid.

```32:77:crates/session-ui/src/manual.rs
pub fn apply_manual(...) {
    ...
        if m.muted[row] {
            notes.retain(|n| !is(n));
            continue;
        }
        if !m.steps[row].iter().any(|s| *s) {
            continue;
        }
        ...
        notes.retain(|n| !is(n));
        let step = bar_t / 16;
```

Lines 32–77 mute a row, or replace that family’s hits with the drawn steps, repeated every bar. Step length uses the current bar length, so a 3/4 groove still gets sixteen steps per bar.

### Look files

`src/look.rs` lines 1–98 load Sfera fonts, apply the theme, and provide pane, header, text, and line colors.

`src/theme.rs` lines 1–128 set egui’s dark or light widget style and fallback fonts.

`src/glyphs.rs` lines 1–77 load the icon font and draw one icon centered in a rectangle. `glyphs_gen.rs` is the generated name-to-character table; the panel uses names such as `glyphs::br::DRUM` and `glyphs::ph::ARROWS_CLOCKWISE`.

## Pattern crate: `crates/lg-players`

### `src/lib.rs`

```51:63:crates/lg-players/src/lib.rs
pub struct Note {
    pub channel: u8,
    pub pitch: u8,
    pub velocity: u8,
    pub pos: u32,
    pub len: u32,
    pub muted: bool,
}
pub const PPQ: u32 = 960;
```

Lines 51–63 define a note and the plugin tick rate.

```65:120:crates/lg-players/src/lib.rs
pub struct RegionSpec { start, length, signature, markers, ending, continues, bpm, follow }
```

Lines 65–120 describe the region the generator writes into, including section lookup from markers.

```130:196:crates/lg-players/src/lib.rs
pub enum SectionKind { Intro, Verse, ... }
pub fn bar_ticks(sig: (u8, u8)) -> u32
pub fn beats_of(sig: (u8, u8)) -> (u32, u32)
```

Lines 130–196 map marker names to sections and compute bar and beat lengths. 4/4 is 3840 ticks; 3/4 and 6/8 are 2880. 6/8 counts two dotted-quarter beats.

```198:281:crates/lg-players/src/lib.rs
pub struct Rng(u64);
pub fn vel(v: f32) -> u8
pub fn finish(mut notes: Vec<Note>, region: &RegionSpec) -> Vec<Note>
```

Lines 198–281 are the deterministic RNG, velocity clamp, and the cleanup that keeps notes inside the region without same-pitch overlaps.

Lines 1–49 and 283–312 are the reference-phrase test and the meter/RNG tests.

### `src/character.rs`

```6:57:crates/lg-players/src/character.rs
pub enum Genre { Rock, Songwriter, ... }
pub enum Groove { Backbeat, Driving, FourOnFloor, HalfTime, BoomBap, Trap, Brush, Percussion }
```

Lines 6–57 name the browser genres and the groove families the generator builds from.

```60:107:crates/lg-players/src/character.rs
pub struct Style {
    pub groove: Groove,
    pub sixteenths: f32,
    pub swing: f32,
    ...
    pub clap: bool,
}
```

Lines 60–107 are one character’s playing habits: hat density, swing, kick syncopation, fills, ride, ghosts, dynamics, looseness, feel.

```109:148:crates/lg-players/src/character.rs
pub struct Character {
    pub id: &'static str,
    pub name: &'static str,
    pub personality: &'static str,
    ...
    pub seed_key: u64,
    pub sample: &'static str,
    pub synth_kit: u8,
}
```

Lines 109–148 are one drummer. `seed_key` keeps the groove stable if the display name changes. Electronic genres use the drum-machine map.

Lines 150–229 list all 33 drummers. Lines 231–249 filter by genre and test lookup.

### `src/kit.rs`

```8:57:crates/lg-players/src/kit.rs
pub enum Piece { Kick, Snare, ... Fx }
impl Piece {
    pub fn family(self) -> Family
```

Lines 8–57 name each kit piece and its family: Kick, Snare, HiHat, Tom, Cymbal, Percussion.

```125:210:crates/lg-players/src/kit.rs
pub enum KitMap { DrumKitDesigner, DrumMachineDesigner }
impl KitMap {
    pub fn note(self, p: Piece) -> u8
    pub fn piece(self, note: u8) -> Option<Piece>
```

Lines 125–210 map pieces to MIDI notes. Acoustic kits follow General MIDI. Drum machines use pads from 36 up, with a different tom and percussion layout.

```220:230:crates/lg-players/src/kit.rs
pub fn family_of_note(note: u8) -> Family
```

Lines 220–230 classify a General MIDI drum note, which groove shaping and the manual grid use.

### `src/drummer.rs`

This generates a drummer phrase.

```23:157:crates/lg-players/src/drummer.rs
pub enum SwingType { Eighths, Sixteenths }
pub enum SnareMode { Automatic, Snare, SideStick, Rimshot }
pub enum TempoFeel { Standard, Half, Double, Automatic }
pub struct DrummerParams { character, complexity, intensity, ... seed, channel }
```

Lines 23–157 are the controls. Automatic tempo compares project tempo with the character’s default.

```195:217:crates/lg-players/src/drummer.rs
impl DrummerParams {
    pub fn for_character(c: &Character) -> Self
    pub fn regenerated(&self) -> Self
```

Lines 195–217 load a character’s swing and feel, and make a new seed for Regenerate.

```261:337:crates/lg-players/src/drummer.rs
pub fn generate(...) -> Vec<Note> {
    ...
    for b in 0..bars {
        ...
        let groove = ... build_groove(...)
```

Lines 261–337 resolve tempo, then walk each bar. Intensity follows the section energy. The groove skeleton is cached per section and does not use the region seed, so Regenerate keeps the pattern and re-rolls details.

```315:337:crates/lg-players/src/drummer.rs
        let ending = last && region.ending;
        let phrase = if fills > 0.8 { 2 } else if fills + (1.0 - c) * 0.25 > 0.55 { 4 } else { 8 };
        let fill_bar = ...
```

Lines 315–337 decide ending bars, fill bars, and crashes.

```349:456:crates/lg-players/src/drummer.rs
        // kick and snare
        // hats / ride / crash
```

Lines 349–456 place kick, snare, hats, ride, and crashes. Follow can move kicks onto incoming onsets. Complexity adds extra snare notes and hat accents.

```459:522:crates/lg-players/src/drummer.rs
        // brushes
        // trap: hi-hat rolls
        // percussion
        // ghost notes
        // the fill
```

Lines 459–522 add brush sweeps or taps, trap hat rolls, percussion, ghost notes, and fills.

```525:553:crates/lg-players/src/drummer.rs
    let hits = kit_choices(...);
    // timing: swing, feel, humanize
        out.push(Note { ..., pitch: kit.note(hit.piece), ... });
    finish(out, region)
```

Lines 525–553 apply kit-piece choices, then swing, feel, humanize, and dynamics, convert pieces to MIDI notes, and clean the phrase.

```558:620:crates/lg-players/src/drummer.rs
fn kit_choices(...)
```

Lines 558–620 mute toms and crashes, remap tom/cymbal/percussion choices, and for electronic drummers thin off-beats and vary later bars.

```622:833:crates/lg-players/src/drummer.rs
fn build_groove(...)
```

Lines 622–833 build the two-bar skeleton: kick pattern from the groove family and complexity, backbeats, hats, ride, open hats, and percussion.

```850:937:crates/lg-players/src/drummer.rs
fn fill(...)
```

Lines 850–937 write the fill, then the tests check that generation makes notes and that kit-piece choices change them.

## Kit engines

### `crates/lg-dsp/src/lib.rs`

The engine talks to kits through `Instrument`.

```69:124:crates/lg-dsp/src/lib.rs
pub trait Plugin: Send {
    fn params(&self) -> &[Param];
    fn set(&mut self, id: u32, value: f32);
    fn reset(&mut self);
}
pub trait Instrument: Plugin {
    fn note_on(&mut self, pitch: u8, velocity: u8);
    fn note_off(&mut self, pitch: u8);
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);
}
```

Lines 69–124 are the shared parameter and note interface. jdrummer uses note-on, note-off, and render. The rest of `lg-dsp` is for the larger studio and is not part of this walkthrough.

### `crates/lg-synth/src/lib.rs`

```1:18:crates/lg-synth/src/lib.rs
//! jdrummer's kits.

pub mod dmd;
pub mod drums;
pub mod multiout;
pub mod drums_dkd;
pub mod sampled;
pub mod sampler;
```

The plugin opens `drums`, `dmd`, and `sampled`. Sampled kits call `sampler`. `multiout` holds the jdrummer bus names and the GM note-to-group map.

### `crates/lg-synth/src/multiout.rs`

`OUTPUT_NAMES` lists the 16 extra stereo buses. `output_group_for_note` maps MIDI notes the same way as main-branch jdrummer: kick 35/36, snare 38/40, closed hat 42/44, open hat 46, and so on, with every unlisted note on Perc 3.

### `crates/lg-synth/src/drums.rs`

This is the synthesized Studio Drum Kit.

Lines 1–11 describe the General MIDI / Drum Kit Designer map and the acoustic and analog models.

```18:40:crates/lg-synth/src/drums.rs
pub const KITS: &[&str] = &[
    "Studio Kit", "Vintage Kit", "Heavy Kit", "Brush Kit",
    "Analog 808", "Analog 909", "Electronic Pop",
];
```

Lines 18–40 list the seven synth kits and the first kit parameters.

```84:180:crates/lg-synth/src/drums.rs
pub fn map_input(...)
pub fn piece_of(note: u8) -> Option<Group>
pub struct Hit { ... }
pub struct Pad { kit, src, tune, gain, pan, decay, choke }
```

These helpers map incoming notes to pieces and describe one drum hit and one drum-machine pad.

```229:1145:crates/lg-synth/src/drums.rs
pub fn build_hit(kit: u8, note: u8, v: f32, rr: [f32; 4]) -> Option<Hit>
```

`build_hit` constructs the synthesized sound for one note: membranes, wires, cymbals, or analog circuits, with velocity layers and round-robin variation.

```1156:1226:crates/lg-synth/src/drums.rs
pub struct StudioDrumKit { ... poly: Poly<DrumVoice>, room: Room, ... }
pub fn new(rate: f32) -> StudioDrumKit
```

The kit owns 48 voices, a room, and Drum Kit Designer extras.

```1228:1245:crates/lg-synth/src/drums.rs
    pub fn set_pads(&mut self, pads: &[Pad; 128])
    pub fn with_kit(rate: f32, kit: u8) -> StudioDrumKit
```

`with_kit` is what the engine calls for `synth:N`. `set_pads` is what Drum Machine Designer uses.

```1454:1540:crates/lg-synth/src/drums.rs
    fn note_on_ch(...)
    fn render(...)
```

A note-on builds a hit and starts a voice. Render mixes voices, room, and kit voicing into stereo. `render_fanout` keeps that Main mix and also writes each dry voice to the jdrummer group for its note. Room and brush circles stay on Main.

### `crates/lg-synth/src/drums_dkd.rs`

Lines 1–26 name the ten Drum Kit Designer pieces and their Tune, Damp, and Gain parameter ids.

```29:50:crates/lg-synth/src/drums_dkd.rs
pub fn mic_piece(note: u8) -> Option<usize>
```

`mic_piece` maps a MIDI note to one of those pieces. Sampled kits use that for per-piece tune and gain.

The rest of the file is piece exchange lists, brush-hand logic, mute articulations, and brush circles. jdrummer’s engine does not open those editors; the synth kit still uses the brush and piece helpers while playing.

### `crates/lg-synth/src/dmd.rs`

```11:22:crates/lg-synth/src/dmd.rs
pub const FIRST_PAD: u8 = 36;
pub const PADS: usize = 48;
pub const STYLES: &[&str] = &[
    "Drum Synth Kit", "Analog 808", "Analog 909", "Acoustic", "Electronic Pop", "Empty Kit",
];
```

Lines 11–22 define 48 pads from C1 and the five styles the plugin offers, plus Empty Kit.

```126:183:crates/lg-synth/src/dmd.rs
pub fn default_layout(style: u8) -> [Pad; 128]
```

`default_layout` fills each pad with a kit, source note, and choke group.

```186:223:crates/lg-synth/src/dmd.rs
pub struct DrumMachineDesigner {
    drums: StudioDrumKit,
    quick: Vec<Option<Box<QuickSampler>>>,
    ...
}
pub fn with_style(rate: f32, style: u8) -> DrumMachineDesigner
```

The engine calls `with_style` for `dmd:N`. The machine owns a `StudioDrumKit` and optional per-pad samplers.

```224:259:crates/lg-synth/src/dmd.rs
    fn apply(&mut self) {
        ...
        self.drums.set_pads(&pads);
```

`apply` copies pad settings onto the drum kit. Notes outside the 48 pads use the style’s General MIDI layout.

The remaining lines implement note-on, mute/solo, and render through that drum kit. `render_fanout` sends each pad, including a user sample on that pad, to the jdrummer group for the note the pad plays.

### `crates/lg-synth/src/sampled.rs` and Sampler path

```12:21:crates/lg-synth/src/sampled.rs
pub struct SampledInstrument {
    inner: Sampler,
    pub sound: &'static Sound,
    kit: Option<Box<[f32; 1 + 3 * dkd::PIECES]>>,
}
```

A sampled kit is a Sampler plus Drum Kit Designer piece trims.

```48:85:crates/lg-synth/src/sampled.rs
    fn kit_trim(&mut self)
    pub fn load(id: &str, rate: f32) -> Option<SampledInstrument> {
        let sound = lg_sounds::find(id)?;
        let root = lg_sounds::root()?;
        let zones = sampler::parse_sfz(sound.sfz, root).ok()?;
        let mut inner = Sampler::new(zones, rate);
```

`load` finds the sound, locates the sample library, parses the SFZ, and builds the Sampler. If the library is missing, the engine falls back to a synth kit.

```124:178:crates/lg-synth/src/sampled.rs
impl Instrument for SampledInstrument {
    fn note_on(...) { self.inner.note_on(pitch, velocity) }
    fn render(...) { self.inner.render(left, right) }
}
```

Notes and audio pass through to the Sampler.

The Sampler path those kits call:

- `sampler::parse_sfz` at line 2115 reads zones and sample paths.
- `Sampler::note_on` at line 1457 starts voices for matching zones.
- `Sampler::render` mixes those voices to stereo.
- `Sampler::render_fanout` keeps that Main mix and also writes each dry voice to the jdrummer group for its note.

`poly.rs`, `dsp.rs`, `quick.rs`, and `wav.rs` are the voice, filter, one-shot, and WAV helpers under that path.

### `crates/lg-sounds`

`src/lib.rs` lines 1–14 say the SFZ maps are compiled in and the audio is found at runtime.

```74:84:crates/lg-sounds/src/lib.rs
pub static SOUNDS: &[Sound] = &[
    sound!("drums-modern", "Studio Kit (sampled)", Drums, ...),
    sound!("drums-vintage", "Vintage Kit (sampled)", Drums, ...),
    sound!("drums-brush", "Brush Kit (sampled)", Drums, ...),
];
```

Lines 74–84 are the three sampled kits jdrummer can open.

```170:173:crates/lg-sounds/src/lib.rs
pub fn root() -> Option<&'static Path> {
```

`root` searches `BRAMBLE_SOUNDS`, the executable folder, the user data folder, and `/usr/share/bramble-studio/sounds`. `BRAMBLE_SOUNDS=off` forces the synth kits.

`src/manifest.rs` parses the sample-archive checksum file used by the library installer. The plugin itself only needs `find` and `root` at playback time.

## What happens when you use it

1. The plugin starts with Open Rock, 8 bars, Preview off.
2. The panel edits the session. `rebuild` writes new notes.
3. Preview makes the engine loop those notes through the current kit.
4. Host MIDI plays the kit immediately, including notes from a DAW region.
5. Dragging the phrase strip writes the current notes as MIDI and starts an XDND drag.
6. Saving the project stores the session text, including kit and groove.

That is the plugin-facing source: window and session on one side, phrase generation or groove loading in the middle, and kit playback on the audio thread.

## How the generative controls work

Every Main, Details, and kit-piece control writes a value on `DrummerParams`, then `Session::rebuild` makes a new phrase. A drummer phrase is generated from those values. A loaded groove starts from the MIDI notes, then the same values reshape them. The Manual grid runs last in both cases.

Default Open Rock values, from [`crates/lg-players/src/drummer.rs`](crates/lg-players/src/drummer.rs):

- XY pad: complexity `0.41`, intensity `0.87`
- Fills `0.35`, Swing `0.0`, Feel `0.06`
- Ghost `0.22`, Humanize `0.22`, Hi-Hat `0.35`
- Dynamics `1.0`, Fill Complexity `0.5`

### Two phrase paths

**Drummer.** [`generate`](crates/lg-players/src/drummer.rs) builds a two-bar skeleton from the character, complexity, and kit-piece variation. The region seed is kept out of that skeleton, so Regenerate keeps the groove and re-rolls ghosts, fills, and small variations. After the hits exist, swing, feel, humanize, and dynamics move their time and velocity.

**Groove.** [`grooves::shape`](crates/session-ui/src/grooves.rs) does not invent a new pattern. It mutes, thins, remaps, and retimes the loaded notes. A control that would add generated fills or ghost notes on a drummer phrase instead scales or drops notes that are already in the MIDI file.

### XY pad

The pad is drawn in [`panel.rs`](crates/session-ui/src/panel.rs). Left to right is complexity, Simple to Complex. Bottom to top is intensity, Soft to Loud. Clicking or dragging writes both values and rebuilds.

**Intensity** is loudness. On a drummer phrase it is converted to a 0–100 value, then each piece gets a velocity from a measured line. Kick is about `68 + 0.565 × intensity`. Snare is about `69 + 0.55 × intensity`. On-beat hats start quieter than off-beat hats at low intensity and catch up as intensity rises. Section choice also nudges intensity: Intro `-0.15`, Verse `-0.05`, Chorus `+0.10`, Breakdown `-0.20`.

On a drummer phrase, Automatic snare switches the backbeat to side-stick when intensity is under 25. Brush drummers do the same under 50. A soft Intro also uses side-stick under 45.

On a groove, intensity scales every velocity by `0.25 + 0.75 × intensity`. Soft is quieter. Loud is close to the file.

**Complexity** changes which notes exist.

On a drummer phrase it:

- Sets how many kicks land in a bar. The kick rate rises through the middle of the pad and stays busy at the top.
- Adds extra snare notes once complexity is above about `0.33`.
- Chooses hat density when the cymbal variation is Automatic: quarters when very simple and soft, eighths in the middle, sixteenths when the character’s sixteenth habit and complexity are high enough. Sixteenth hats drop some of the “e” and “a” sixteenths when complexity is lower.
- Makes fills longer and more sixteenth-based, and more likely to stay on the snare. Simple fills travel around the toms.
- Occasionally adds or removes a kick, more often as complexity rises.

On a groove, complexity thins the file. Notes quieter than `(1 − complexity) × 36` are dropped. Off-beat notes can also be dropped, with chance `(1 − complexity) × 0.55`. At the default `0.41`, most of the groove stays. At Simple, quiet and off-beat hits go first.

### Fills

On a drummer phrase, Fills decides how often a fill bar happens and how long the fill is.

- Below `0.04`, no fill bars.
- Above `0.8`, a fill every 2 bars.
- Otherwise a fill every 4 bars if `fills + (1 − complexity) × 0.25` is above `0.55`, else every 8 bars.
- A fill also happens before a section change, and on the last bar unless the section is Outro.
- Fill length is about `1 + fills × 2.2 + complexity × 0.3` beats, clamped to the bar.
- The bar after a fill gets a crash on the downbeat.
- Fill Complexity, on Details, mixes with pad complexity: `complexity + (fill_complexity − 0.5) × 1.2`. Higher values make busier fills.

On a groove, Fills does not write a new fill. Notes in the last bar are scaled by `0.4 + 0.6 × fills`. Below `0.08`, many of those last-bar notes are dropped. Fill Complexity then thins or keeps that last bar and scales its velocity around the default `0.5`.

### Swing

Swing delays the off-beats. `0` is straight. `1` is full triplet swing.

Most characters swing sixteenths. On a drummer phrase, an odd sixteenth that sits on the grid moves later by `swing × 80` ticks. Characters with eighth-note swing, such as Soft Brush, delay the off-beat eighth by `swing × beat/6`. In 4/4 that is up to 160 ticks.

A groove uses the same idea, with a small window around the off-beat so humanized MIDI notes still count as swung.

### Feel

Feel is a constant timing offset on every note. The knob is stored as `-1` pull to `+1` push. The panel maps the drawn knob through `(feel + 1) / 2`.

Push moves notes earlier: up to 32 ticks early at `+1`. Pull moves them later: up to 42 ticks late at `-1`. If Humanize is above 0, every note also moves 2 ticks earlier. Positions are then clamped inside the phrase.

### Ghost

On a drummer phrase, Ghost adds extra soft strokes, velocity under 40, on odd sixteenths. The expected count grows with the Ghost knob and the character’s ghost habit. Acoustic kits sometimes put a ghost on the half-open hat. Fill bars get fewer ghosts.

On a groove, Ghost does not add notes. Notes that arrived quieter than 40 are scaled by `ghost / 0.22`. Below `0.04` those quiet notes are dropped. After Dynamics and Humanize, a note that started as a ghost is kept at velocity 39 or lower.

### Humanize

Humanize loosens timing and velocity with a seeded normal random value.

On a drummer phrase, timing spread is `(3 + 28 × humanize) × character looseness` ticks, and only when Humanize is above 0. Velocity spread is `1.5 + 6 × humanize`. Brush and roots characters have higher looseness, so the same knob moves them more.

On a groove, timing spread is `3 + 28 × humanize` ticks, with no character looseness. Velocity spread is the same `1.5 + 6 × humanize`. Regenerate changes the seed, so the looseness pattern changes while the loaded groove stays.

### Hi-Hat

On a drummer phrase, Hi-Hat helps decide open hats. Above `0.85`, closed hats become open. Open hats also appear every 2 or 4 bars when the character’s open-hat habit and this knob are high enough. Four-on-the-floor characters open the off-beat hat when Hi-Hat is above `0.2`.

On a groove, Hi-Hat scales hat velocity by `0.45 + 0.55 × hihat`. At `0.7` or above, closed hats become open. At `0.2` or below, open hats become closed.

### Kit-piece levels

Kick & Snare, Hi-Hat / Cymbal, and Percussion are 4-point sliders on Main and Match: Off, Low, Medium, High.

Off mutes that group. Low keeps about a quarter of the hits, Medium about half, and both spread those hits across the whole phrase, preferring louder on-beat strokes. Low and Medium also play quieter. High is the full part, the same as the old On switch.

On a drummer phrase, Kick & Snare Off removes kick, snare, ghosts, fills, and brush strokes. Hi-Hat / Cymbal Off removes hats, ride, and crashes. Percussion is Off by default except on percussion characters.

On a groove, those sliders act by General MIDI family. Hand clap (MIDI 39) follows Percussion. Percussion no longer mutes toms. If the MIDI has no surviving percussion, Low, Medium, and High generate a percussion part and then thin it. Pitches the kits cannot voice, including 28 and 110, play as Shaker.

Details adds Toms and Crashes sliders with the same four points. Off removes tom hits, or crash, china, and splash hits. Ride stays with Hi-Hat / Cymbal.

### Details controls

**Dynamics** stretches velocity around 80. `1` leaves the generated range as written. Below 1 compresses. Above 1 expands. The slider goes to 2.

**Fill Complexity** mixes with pad complexity on generated fills, as described above. On a groove, the last bar is the fill: low values thin last-bar off-beats, high values keep them, and last-bar velocity follows the slider. Default `0.5` leaves last-bar velocity as the Fills control already set it.

**Phrase Variation** is used by electronic drummers. Later bars sometimes move one off-beat hit a sixteenth or drop it. Acoustic drummers do not use it. Grooves use the same later-bar change. `0` leaves the loaded bars as written.

**Tempo** on a drummer phrase can switch the pattern to half-time or double-time. Automatic does that when the project tempo is more than 1.45 times the character’s default, or less than that ratio. On a groove, Half Time stretches note positions and lengths by 2, and Double Time shrinks them by half. Automatic leaves the groove timing as loaded.

**Snare** chooses the backbeat piece on a drummer phrase. Automatic uses snare, or side-stick when played soft. On a groove, Side Stick maps 38 and 40 to 37, Rimshot maps them to 40, and Snare maps them to 38. Automatic leaves the file’s notes.

**Toms, Cymbals, Percussion** remap those pieces. High Toms, Floor Tom, Crash, China, Tambourine, and the other choices replace the generated or loaded piece.

**Brush Taps / Brush Sweep** appears for brush drummers. Sweep writes soft snare strokes on every eighth. Taps writes short side-stick strokes on the beats. The audio engine also treats sampled Brush Kit ghosts differently in Sweep mode, so those long sweep samples stay with a brush drummer.

### Bars, regenerate

**Bars** sets phrase length. A drummer phrase is generated for that many bars. A groove is looped or trimmed to that many bars of its own time signature.

**Regenerate** keeps every control and the current drummer or groove, then picks a new seed. The drummer skeleton stays. Ghosts, fills, kick variations, humanize, and groove thinning change.

### What happens on one knob move

1. The panel calls `host.edit` and writes the new value.
2. `Session::rebuild` generates or reshapes the phrase.
3. The manual grid mutes or replaces rows.
4. `generation` changes.
5. The audio thread copies the new notes and Preview plays them.
