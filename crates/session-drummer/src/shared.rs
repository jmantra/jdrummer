//! The session the window edits and the audio thread plays, plus the host's parameters.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use nice_plug::prelude::*;
use session_ui::session::Session;

pub struct Shared {
    pub complexity: FloatParam,
    pub intensity: FloatParam,
    pub fills: FloatParam,
    pub swing: FloatParam,
    pub bars: FloatParam,
    pub preview: FloatParam,
    pub doc: Mutex<Session>,
    /// Bumped when the host restores a saved session, so an open window reloads it.
    pub loaded: AtomicU64,
}

impl Shared {
    pub fn new() -> Shared {
        let s = Session::default();
        Shared {
            complexity: FloatParam::new("Complexity", s.params.complexity, FloatRange::Linear { min: 0.0, max: 1.0 }),
            intensity: FloatParam::new("Intensity", s.params.intensity, FloatRange::Linear { min: 0.0, max: 1.0 }),
            fills: FloatParam::new("Fills", s.params.fills, FloatRange::Linear { min: 0.0, max: 1.0 }),
            swing: FloatParam::new("Swing", s.params.swing, FloatRange::Linear { min: 0.0, max: 1.0 }),
            bars: FloatParam::new("Bars", s.bars as f32, FloatRange::Linear { min: 1.0, max: 32.0 }).with_step_size(1.0),
            preview: FloatParam::new("Preview", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 }).with_step_size(1.0),
            doc: Mutex::new(s),
            loaded: AtomicU64::new(0),
        }
    }

    /// If a host parameter moved, copy it into the session and rebuild the notes.
    pub fn apply_host(&self, s: &mut Session) {
        let mut dirty = false;
        let set = |cur: &mut f32, v: f32, dirty: &mut bool| {
            if (*cur - v).abs() > 1e-4 {
                *cur = v;
                *dirty = true;
            }
        };
        set(&mut s.params.complexity, self.complexity.value(), &mut dirty);
        set(&mut s.params.intensity, self.intensity.value(), &mut dirty);
        set(&mut s.params.fills, self.fills.value(), &mut dirty);
        set(&mut s.params.swing, self.swing.value(), &mut dirty);
        let bars = self.bars.value().round().clamp(1.0, 32.0) as u32;
        if s.bars != bars {
            s.bars = bars;
            dirty = true;
        }
        let preview = self.preview.value() > 0.5;
        if s.preview != preview {
            s.preview = preview;
        }
        if dirty {
            s.rebuild();
        }
    }
}

unsafe impl Params for Shared {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        vec![
            ("complexity".into(), self.complexity.as_ptr(), String::new()),
            ("intensity".into(), self.intensity.as_ptr(), String::new()),
            ("fills".into(), self.fills.as_ptr(), String::new()),
            ("swing".into(), self.swing.as_ptr(), String::new()),
            ("bars".into(), self.bars.as_ptr(), String::new()),
            ("preview".into(), self.preview.as_ptr(), String::new()),
        ]
    }

    fn serialize_fields(&self) -> BTreeMap<String, String> {
        let s = self.doc.lock().unwrap();
        BTreeMap::from([("session".into(), s.write())])
    }

    fn deserialize_fields(&self, f: &BTreeMap<String, String>) {
        let Some(text) = f.get("session") else { return };
        if let Some(s) = Session::read(text) {
            *self.doc.lock().unwrap() = s;
            self.loaded.fetch_add(1, Ordering::Relaxed);
        }
    }
}
