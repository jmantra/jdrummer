//! The plug-in window: the Session Drummer panel, undo, and the phrase drag.

use std::sync::Arc;

use egui::vec2;
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::SizeConstraints;
use nice_plug::prelude::*;
use nice_plug_egui::baseview::dpi::LogicalSize;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, KeyCapture, NiceEguiApp, RepaintNotifier, create_egui_editor};
use session_ui::look;
use session_ui::panel::{self, DrummerHost};
use session_ui::session::Session;

use crate::drag::{self, FileDrag};
use crate::midi;
use crate::shared::Shared;

pub struct Window {
    shared: Arc<Shared>,
    gui: Option<GuiContext>,
    undo: Vec<String>,
    picking: bool,
    drag: FileDrag,
    seen: u64,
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
        let name = self.local.params.character().id.replace(' ', "-");
        if let Ok(path) = drag::write_phrase(&name, &bytes) {
            let _ = self.win.drag.start(&path);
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
            let onsets = std::mem::take(&mut doc.onsets);
            *doc = self.local.clone();
            // The audio thread records follow onsets; don't throw them away on the way back.
            if doc.onsets.is_empty() {
                doc.onsets = onsets;
            }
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
        EguiNiceSettings::new().with_tile("Session Drummer").with_resize_hint(hint),
        Window { shared, gui: None, undo: Vec::new(), picking: false, drag: FileDrag::new(), seen: 0 },
    )
}

impl NiceEguiApp for Window {
    fn build(&mut self, ctx: egui::Context, gui: GuiContext, _: &mut nice_plug_egui::Frame) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        look::apply_style(&ctx, true);
        self.gui = Some(gui);
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut nice_plug_egui::Frame) {
        frame.set_key_capture(KeyCapture::IgnoreAll);
        let loaded = self.shared.loaded.load(std::sync::atomic::Ordering::Relaxed);
        let mut local = self.shared.doc.lock().unwrap().clone();
        if loaded != self.seen {
            self.seen = loaded;
            self.undo.clear();
        }
        let mut picking = self.picking;
        {
            let mut ed = Editor { win: self, local: &mut local };
            // Host automation may have moved a parameter since the last frame.
            ed.win.shared.apply_host(ed.local);
            panel::show(ui, &mut ed, &mut picking);
            ed.commit();
        }
        self.picking = picking;
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        let _ = vec2(0.0, 0.0);
    }

    fn editor_closed(&mut self) {
        self.gui = None;
    }
}
