//! The plug-in window: the jdrummer panel, undo, and the phrase drag.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

use egui::vec2;
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::SizeConstraints;
use nice_plug::prelude::*;
use nice_plug_egui::baseview::dpi::LogicalSize;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, KeyCapture, NiceEguiApp, RepaintNotifier, create_egui_editor};
use session_ui::look;
use session_ui::matcher::{MatchAnalysis, MatchPlay, MatchView};
use session_ui::panel::{self, DrummerHost};
use session_ui::session::Session;

use crate::drag::{self, FileDrag};
use crate::matcher::{self, LoadedClip};
use crate::midi;
use crate::pads;
use crate::shared::{ClipPlay, Shared};

/// Fold recent hits into one brightness per mixer group.
fn mixer_activity_from_hits(hits: &[(u8, u8, f32)]) -> [f32; 16] {
    let mut activity = [0.0f32; 16];
    for &(pitch, vel, fade) in hits {
        let group = lg_synth::multiout::output_group_for_note(pitch);
        if let Some(slot) = activity.get_mut(group) {
            let brightness = (vel as f32 / 127.0) * fade;
            *slot = slot.max(brightness);
        }
    }
    activity
}

/// Groove Matcher state kept by the editor, not saved with the session.
struct MatcherUi {
    clip: Option<LoadedClip>,
    analysis: Option<MatchAnalysis>,
    selected: Option<usize>,
    custom_bpm: String,
    play: MatchPlay,
    analyzing: bool,
    progress: u8,
    status: String,
    job: Option<Receiver<Result<MatchAnalysis, String>>>,
}

impl Default for MatcherUi {
    fn default() -> Self {
        MatcherUi {
            clip: None,
            analysis: None,
            selected: None,
            custom_bpm: String::new(),
            play: MatchPlay::Stopped,
            analyzing: false,
            progress: 0,
            status: String::new(),
            job: None,
        }
    }
}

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
    matcher: MatcherUi,
    designer_selected: u8,
    designer_hover: Option<u8>,
    designer_job: Option<Receiver<Result<(String, [crate::engine::RenderedPad; session_ui::dmd::PADS]), String>>>,
    designer_status: String,
    designer_loading: Option<String>,
}

impl Window {
    fn sync_params(&self, s: &Session) {
        let Some(gui) = self.gui.as_ref() else { return };
        let set = gui.param_setter();
        let pairs: [(&FloatParam, f32); 6] = [
            (&self.shared.complexity, s.params.complexity),
            (&self.shared.intensity, s.params.intensity),
            (&self.shared.fills, s.params.fills),
            (&self.shared.swing, s.params.swing),
            (&self.shared.bars, s.bars as f32),
            (&self.shared.preview, if s.preview { 1.0 } else { 0.0 }),
        ];
        for (p, v) in pairs {
            if (p.value() - v).abs() > 1e-4 {
                set.begin_set_parameter(p);
                set.set_parameter(p, v);
                set.end_set_parameter(p);
            }
        }
    }

    fn poll_matcher(&mut self) {
        let Some(rx) = self.matcher.job.as_ref() else { return };
        match rx.try_recv() {
            Ok(Ok(analysis)) => {
                self.matcher.custom_bpm = format!("{:.1}", analysis.selected_bpm);
                self.matcher.analysis = Some(analysis);
                self.matcher.selected = None;
                self.matcher.analyzing = false;
                self.matcher.progress = 100;
                self.matcher.status = "Analysis complete".into();
                self.matcher.job = None;
            }
            Ok(Err(err)) => {
                self.matcher.analyzing = false;
                self.matcher.progress = 0;
                self.matcher.status = err;
                self.matcher.job = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.matcher.analyzing = false;
                self.matcher.status = "analysis stopped".into();
                self.matcher.job = None;
            }
        }
    }

    fn stop_matcher_play(&mut self) {
        self.matcher.play = MatchPlay::Stopped;
        self.shared.set_matcher_play(false, false, 0.0);
    }

    fn matcher_bpm(&self) -> f32 {
        self.matcher.analysis.as_ref().map(|a| a.selected_bpm).filter(|b| *b > 0.0).unwrap_or(120.0)
    }

    fn reload_dmd_audio(&self, session: &Session) {
        for (i, pad) in session.dmd.pads.iter().enumerate() {
            let audio = pad.sample.as_deref().and_then(|p| pads::decode(Path::new(p)).ok()).map(Arc::new);
            self.shared.set_dmd_audio(i, audio);
        }
    }

    fn start_designer_load(&mut self, key: String) {
        if self.designer_loading.as_deref() == Some(key.as_str()) {
            return;
        }
        self.designer_status = "Loading kit…".into();
        self.designer_loading = Some(key.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = crate::engine::render_kit_pads(&key, 48000.0).map(|pads| (key, pads));
            let _ = tx.send(result);
        });
        self.designer_job = Some(rx);
    }

    fn poll_designer(&mut self) {
        let Some(rx) = self.designer_job.as_ref() else { return };
        match rx.try_recv() {
            Ok(Ok((source, pads))) => {
                let paths = std::array::from_fn(|i| pads[i].path.clone());
                let names = std::array::from_fn(|i| pads[i].name.clone());
                for (i, pad) in pads.iter().enumerate() {
                    self.shared.set_dmd_audio(i, Some(Arc::new(pad.audio.clone())));
                }
                {
                    let mut doc = self.shared.doc.lock().unwrap();
                    doc.finish_designer_load(&source, &paths, &names);
                }
                self.designer_status.clear();
                self.designer_loading = None;
                self.designer_job = None;
            }
            Ok(Err(err)) => {
                self.designer_status = err;
                self.designer_loading = None;
                self.designer_job = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.designer_status = "kit load stopped".into();
                self.designer_loading = None;
                self.designer_job = None;
            }
        }
    }
}

impl DrummerHost for Window {
    fn session(&mut self) -> &mut Session {
        // The lock is taken for each call. The panel only holds the borrow briefly.
        // Returning a reference from a mutex is not possible, so the window keeps a local copy
        // and writes it back. See `local`.
        unreachable!("session is served from the local copy")
    }
    fn edit(&mut self, _f: &mut dyn FnMut(&mut Session)) {
        unreachable!()
    }
    fn regenerate(&mut self) {}
    fn undo(&mut self) {}
    fn set_preview(&mut self, _on: bool) {}
    fn preview(&self) -> bool {
        false
    }
    fn drag_phrase(&mut self) {}
    fn open_soundfont(&mut self) -> Option<String> {
        None
    }
    fn open_groove(&mut self) -> Option<String> {
        None
    }
    fn recent_hits(&mut self) -> Vec<(u8, u8, f32)> {
        Vec::new()
    }
    fn play_note(&mut self, _pitch: u8, _vel: u8) {}
}

/// The panel talks to this, which owns the local session and writes it back to the plug-in.
struct Editor<'a> {
    win: &'a mut Window,
    local: &'a mut Session,
}

impl DrummerHost for Editor<'_> {
    fn session(&mut self) -> &mut Session {
        self.local
    }
    fn edit(&mut self, f: &mut dyn FnMut(&mut Session)) {
        let before = self.local.write();
        f(self.local);
        self.local.rebuild();
        if self.undo_last() != before {
            self.win.undo.push(before);
            if self.win.undo.len() > 80 {
                self.win.undo.remove(0);
            }
        }
        self.commit();
    }
    fn edit_mix(&mut self, f: &mut dyn FnMut(&mut Session)) {
        let before = self.local.write();
        f(self.local);
        self.local.mixer = self.local.mixer.clamped();
        if self.undo_last() != before {
            self.win.undo.push(before);
            if self.win.undo.len() > 80 {
                self.win.undo.remove(0);
            }
        }
        self.commit();
    }
    fn regenerate(&mut self) {
        let before = self.local.write();
        self.local.params = self.local.params.regenerated();
        self.local.rebuild();
        self.win.undo.push(before);
        self.commit();
    }
    fn undo(&mut self) {
        if let Some(text) = self.win.undo.pop() {
            if let Some(s) = Session::read(&text) {
                *self.local = s;
                self.commit();
            }
        }
    }
    fn set_preview(&mut self, on: bool) {
        self.local.preview = on;
        self.commit();
    }
    fn preview(&self) -> bool {
        self.local.preview
    }
    fn drag_phrase(&mut self) {
        let bytes = midi::write(&self.local.notes, self.local.bpm);
        let name = self.local.groove.clone().unwrap_or_else(|| self.local.params.character().id.to_string()).replace([' ', '/'], "-");
        if let Ok(path) = drag::write_phrase(&name, &bytes) {
            let _ = self.win.drag.start(&path);
        }
    }
    fn open_soundfont(&mut self) -> Option<String> {
        let path = rfd::FileDialog::new().add_filter("SoundFont", &["sf2"]).pick_file()?;
        session_ui::soundfonts::install(&path)
    }
    fn open_groove(&mut self) -> Option<String> {
        let path = rfd::FileDialog::new().add_filter("MIDI", &["mid"]).pick_file()?;
        session_ui::grooves::install(&path)
    }
    fn recent_hits(&mut self) -> Vec<(u8, u8, f32)> {
        self.win.shared.recent_hits()
    }
    fn mixer_activity(&mut self) -> [f32; 16] {
        mixer_activity_from_hits(&self.win.shared.recent_hits())
    }
    fn play_note(&mut self, pitch: u8, vel: u8) {
        self.win.shared.play_note(pitch, vel);
    }
    fn match_view(&mut self) -> MatchView {
        let m = &self.win.matcher;
        MatchView {
            file_name: m.clip.as_ref().map(|c| c.file_name.clone()).unwrap_or_default(),
            seconds: m.clip.as_ref().map(|c| c.seconds()).unwrap_or(0.0),
            analyzing: m.analyzing,
            progress: m.progress,
            status: m.status.clone(),
            bpm: m.analysis.as_ref().map(|a| a.bpm).unwrap_or(0.0),
            candidates: m.analysis.as_ref().map(|a| a.candidates.clone()).unwrap_or_default(),
            selected_bpm: m.analysis.as_ref().map(|a| a.selected_bpm).unwrap_or(0.0),
            custom_bpm: m.custom_bpm.clone(),
            matches: m.analysis.as_ref().map(|a| a.matches.clone()).unwrap_or_default(),
            selected: m.selected,
            play: m.play,
            has_audio: m.clip.is_some(),
        }
    }
    fn open_match_audio(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Audio", matcher::audio_extensions())
            .pick_file()
        else {
            return;
        };
        self.load_match_audio(&path);
    }
    fn load_match_audio(&mut self, path: &Path) {
        if !matcher::is_audio_path(path) {
            self.win.matcher.status = "unsupported audio file".into();
            return;
        }
        match matcher::load_audio(path) {
            Ok(clip) => {
                self.win.shared.set_matcher_clip(Some(ClipPlay { samples: clip.left.clone(), rate: clip.sample_rate }));
                self.win.matcher.clip = Some(clip);
                self.win.matcher.analysis = None;
                self.win.matcher.selected = None;
                self.win.matcher.play = MatchPlay::Stopped;
                self.win.matcher.analyzing = false;
                self.win.matcher.progress = 0;
                self.win.matcher.job = None;
                self.win.matcher.status = "Ready to analyze".into();
            }
            Err(err) => {
                self.win.matcher.status = err;
            }
        }
    }
    fn clear_match_audio(&mut self) {
        self.win.stop_matcher_play();
        self.win.shared.set_matcher_clip(None);
        self.win.matcher = MatcherUi::default();
    }
    fn analyze_match(&mut self) {
        let Some(clip) = self.win.matcher.clip.clone() else {
            self.win.matcher.status = "Load an audio file first".into();
            return;
        };
        if self.win.matcher.analyzing {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.win.matcher.job = Some(rx);
        self.win.matcher.analyzing = true;
        self.win.matcher.progress = 0;
        self.win.matcher.status = "Analyzing".into();
        std::thread::spawn(move || {
            let _ = tx.send(matcher::analyze(&clip, None));
        });
    }
    fn set_match_bpm(&mut self, bpm: f32) {
        if !(30.0..=300.0).contains(&bpm) {
            self.win.matcher.status = "BPM must be between 30 and 300".into();
            return;
        }
        let keep = self.win.matcher.selected.and_then(|i| {
            self.win.matcher.analysis.as_ref().and_then(|a| a.matches.get(i).map(|m| m.id.clone()))
        });
        let Some(onsets) = self.win.matcher.analysis.as_ref().map(|a| a.onset_seconds.clone()) else { return };
        let matches = matcher::rematch(&onsets, bpm);
        let selected = keep.and_then(|id| matches.iter().position(|m| m.id == id));
        if let Some(analysis) = self.win.matcher.analysis.as_mut() {
            analysis.selected_bpm = bpm;
            analysis.matches = matches;
        }
        self.win.matcher.selected = selected;
        self.win.matcher.custom_bpm = format!("{bpm:.1}");
        if matches!(self.win.matcher.play, MatchPlay::Groove | MatchPlay::Both) {
            let clip = self.win.matcher.play == MatchPlay::Both;
            self.win.shared.set_matcher_play(clip, true, bpm);
        }
    }
    fn set_match_custom_bpm(&mut self, text: String) {
        self.win.matcher.custom_bpm = text;
    }
    fn choose_match(&mut self, index: usize) {
        let Some(id) = self.win.matcher.analysis.as_ref().and_then(|a| a.matches.get(index).map(|m| m.id.clone())) else { return };
        self.edit(&mut |s| s.choose_groove(&id));
        self.win.matcher.selected = Some(index);
    }
    fn ensure_designer_kit(&mut self) {
        let mut need = None;
        self.edit(&mut |s| need = s.ensure_designer_kit());
        if let Some(key) = need {
            self.win.start_designer_load(key);
        }
    }
    fn load_designer_kit(&mut self, id: &str) {
        if id.starts_with("dmd:") {
            self.edit(&mut |s| s.choose_kit(id));
            self.win.reload_dmd_audio(self.local);
            self.win.designer_status.clear();
            self.win.designer_loading = None;
            self.win.designer_job = None;
            return;
        }
        self.win.start_designer_load(id.to_string());
    }
    fn designer_status(&mut self) -> String {
        self.win.designer_status.clone()
    }
    fn open_pad_audio(&mut self, note: u8) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Audio", matcher::audio_extensions())
            .pick_file()
        else {
            return;
        };
        self.load_pad_audio(note, &path);
    }
    fn load_pad_audio(&mut self, note: u8, path: &Path) {
        let Ok(installed) = pads::install(path) else { return };
        let Ok(audio) = pads::decode(&installed) else { return };
        let Some(index) = session_ui::dmd::DmdDoc::index(note) else { return };
        self.win.shared.set_dmd_audio(index, Some(Arc::new(audio)));
        let name = installed.file_stem().and_then(|s| s.to_str()).unwrap_or("Sample").to_string();
        let path = installed.display().to_string();
        let mut need = None;
        self.edit(&mut |s| {
            need = s.ensure_designer_kit();
            if let Some(pad) = s.dmd.pad_mut(note) {
                pad.sample = Some(path.clone());
                pad.name = name.clone();
            }
            s.dmd.touch();
        });
        if let Some(key) = need {
            self.win.start_designer_load(key);
        }
    }
    fn clear_pad_audio(&mut self, note: u8) {
        let Some(index) = session_ui::dmd::DmdDoc::index(note) else { return };
        let restore = self.local.dmd.pad(note).and_then(|p| p.kit_sample.clone());
        self.edit(&mut |s| s.dmd.clear_pad(note));
        if let Some(path) = restore {
            let audio = pads::decode(Path::new(&path)).ok().map(Arc::new);
            self.win.shared.set_dmd_audio(index, audio);
        } else {
            self.win.shared.set_dmd_audio(index, None);
        }
    }
    fn set_designer_target(&mut self, selected: u8, hover: Option<u8>) {
        self.win.designer_selected = selected;
        self.win.designer_hover = hover;
    }
    fn set_match_play(&mut self, play: MatchPlay) {
        let bpm = self.win.matcher_bpm();
        match play {
            MatchPlay::Stopped => self.win.stop_matcher_play(),
            MatchPlay::Audio => {
                if self.win.matcher.clip.is_none() {
                    self.win.matcher.status = "Load an audio file first".into();
                    return;
                }
                self.win.matcher.play = MatchPlay::Audio;
                self.win.shared.set_matcher_play(true, false, bpm);
            }
            MatchPlay::Groove => {
                self.win.matcher.play = MatchPlay::Groove;
                self.win.shared.set_matcher_play(false, true, bpm);
            }
            MatchPlay::Both => {
                if self.win.matcher.clip.is_none() {
                    self.win.matcher.status = "Load an audio file first".into();
                    return;
                }
                self.win.matcher.play = MatchPlay::Both;
                self.win.shared.set_matcher_play(true, true, bpm);
            }
        }
    }
}

impl Editor<'_> {
    fn undo_last(&self) -> String {
        self.win.undo.last().cloned().unwrap_or_default()
    }
    fn commit(&mut self) {
        {
            let mut doc = self.win.shared.doc.lock().unwrap();
            *doc = self.local.clone();
        }
        self.win.sync_params(self.local);
    }
}

pub fn editor(shared: Arc<Shared>) -> Option<EguiEditor<Window>> {
    let state = EguiEditorState::from_size(LogicalSize::new(panel::W as f64, panel::H as f64), 1.0);
    let hint = ResizeHint {
        preserve_aspect_ratio: true,
        aspect_ratio_width: panel::W as u32,
        aspect_ratio_height: panel::H as u32,
        size_constraints: SizeConstraints::Logical {
            min_size: Some(LogicalSize::new(panel::W, panel::H)),
            max_size: Some(LogicalSize::new(panel::W * 2.0, panel::H * 2.0)),
        },
        ..ResizeHint::RESIZABLE
    };
    create_egui_editor(
        state,
        RepaintNotifier::new(),
        EguiNiceSettings::new().with_tile("jdrummer").with_resize_hint(hint),
        Window { shared, gui: None, undo: Vec::new(), picking: false, drummer_query: String::new(), kit_query: String::new(), groove_query: String::new(), drag: FileDrag::new(), seen: 0, matcher: MatcherUi::default(), designer_selected: 36, designer_hover: None, designer_job: None, designer_status: String::new(), designer_loading: None },
    )
}

impl NiceEguiApp for Window {
    fn build(&mut self, ctx: egui::Context, gui: GuiContext, _: &mut nice_plug_egui::Frame) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        look::apply_style(&ctx, true);
        self.gui = Some(gui);
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut nice_plug_egui::Frame) {
        frame.set_key_capture(if self.picking { KeyCapture::CaptureAll } else { KeyCapture::IgnoreAll });
        self.poll_matcher();
        self.poll_designer();
        let tab = ui.data(|d| d.get_temp::<usize>(ui.id().with("tab")).unwrap_or(0));
        for file in ui.ctx().input(|i| i.raw.dropped_files.clone()) {
            let path = file.path();
            if matcher::is_audio_path(path) {
                let mut local = self.shared.doc.lock().unwrap().clone();
                let mut ed = Editor { win: self, local: &mut local };
                if tab == 4 {
                    let note = ed.win.designer_hover.unwrap_or(ed.win.designer_selected);
                    ed.load_pad_audio(note, path);
                } else {
                    ed.load_match_audio(path);
                }
                break;
            }
        }
        let loaded = self.shared.loaded.load(std::sync::atomic::Ordering::Relaxed);
        let mut local = self.shared.doc.lock().unwrap().clone();
        if loaded != self.seen {
            self.seen = loaded;
            self.undo.clear();
            self.reload_dmd_audio(&local);
        }
        let mut picking = self.picking;
        let mut drummer_query = std::mem::take(&mut self.drummer_query);
        let mut kit_query = std::mem::take(&mut self.kit_query);
        let mut groove_query = std::mem::take(&mut self.groove_query);
        {
            let mut ed = Editor { win: self, local: &mut local };
            // Host automation may have moved a parameter since the last frame.
            ed.win.shared.apply_host(ed.local);
            panel::show(ui, &mut ed, &mut picking, &mut drummer_query, &mut kit_query, &mut groove_query);
            ed.commit();
        }
        self.picking = picking;
        self.drummer_query = drummer_query;
        self.kit_query = kit_query;
        self.groove_query = groove_query;
        if self.picking {
            frame.set_key_capture(KeyCapture::CaptureAll);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        let _ = vec2(0.0, 0.0);
    }

    fn editor_closed(&mut self) {
        self.stop_matcher_play();
        self.gui = None;
    }
}

#[cfg(test)]
mod tests {
    use super::mixer_activity_from_hits;

    #[test]
    fn kick_and_snare_hits_light_their_mixer_channels() {
        let activity = mixer_activity_from_hits(&[(36, 127, 1.0), (38, 127, 1.0)]);
        assert!((activity[0] - 1.0).abs() < 1e-5, "kick channel {}", activity[0]);
        assert!((activity[1] - 1.0).abs() < 1e-5, "snare channel {}", activity[1]);
        assert!(activity[2] < 1e-5, "closed hat stayed dark {}", activity[2]);
    }
}
