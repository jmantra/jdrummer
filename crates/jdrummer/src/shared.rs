//! The session the window edits and the audio thread plays, plus the host's parameters.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use lg_synth::wav::Audio;
use nice_plug::prelude::*;
use session_ui::dmd::PADS;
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
    /// Recent played pitches and velocities, so the kit pads can light the matching piece.
    pub hits: Mutex<Vec<(u8, u8, Instant)>>,
    /// Notes clicked on the kit pads, waiting for the audio thread.
    pub audition: Mutex<Vec<(u8, u8)>>,
    /// Matcher clip playback, read by the audio thread.
    pub matcher: MatcherAudio,
    /// Decoded Designer pad samples, indexed from C1.
    pub dmd_audio: Mutex<[Option<Arc<Audio>>; PADS]>,
}

/// Clip and groove transport for the Match tab.
pub struct MatcherAudio {
    pub clip: Mutex<Option<ClipPlay>>,
    pub play_clip: AtomicBool,
    pub play_groove: AtomicBool,
    /// Analysis BPM in hundredths. 0 means use the host tempo.
    pub bpm_hundredths: AtomicU32,
    pub restart: AtomicBool,
}

/// A decoded matcher clip: left channel at its native rate.
#[derive(Clone)]
pub struct ClipPlay {
    pub samples: Arc<Vec<f32>>,
    pub rate: f32,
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
            hits: Mutex::new(Vec::new()),
            audition: Mutex::new(Vec::new()),
            matcher: MatcherAudio {
                clip: Mutex::new(None),
                play_clip: AtomicBool::new(false),
                play_groove: AtomicBool::new(false),
                bpm_hundredths: AtomicU32::new(0),
                restart: AtomicBool::new(false),
            },
            dmd_audio: Mutex::new(std::array::from_fn(|_| None)),
        }
    }

    pub fn set_dmd_audio(&self, index: usize, audio: Option<Arc<Audio>>) {
        if let Ok(mut slot) = self.dmd_audio.lock() {
            if let Some(cell) = slot.get_mut(index) {
                *cell = audio;
            }
        }
    }

    pub fn set_matcher_clip(&self, clip: Option<ClipPlay>) {
        if let Ok(mut slot) = self.matcher.clip.lock() {
            *slot = clip;
        }
        self.matcher.play_clip.store(false, Ordering::Relaxed);
        self.matcher.play_groove.store(false, Ordering::Relaxed);
        self.matcher.restart.store(true, Ordering::Relaxed);
    }

    pub fn set_matcher_play(&self, clip: bool, groove: bool, bpm: f32) {
        self.matcher.play_clip.store(clip, Ordering::Relaxed);
        self.matcher.play_groove.store(groove, Ordering::Relaxed);
        let hundredths = if bpm > 0.0 { (bpm * 100.0).round() as u32 } else { 0 };
        self.matcher.bpm_hundredths.store(hundredths, Ordering::Relaxed);
        self.matcher.restart.store(true, Ordering::Relaxed);
    }

    pub fn matcher_clip(&self) -> Option<ClipPlay> {
        self.matcher.clip.lock().ok().and_then(|c| c.clone())
    }

    /// Queue a pad click for the audio thread. Velocity 0 is note-off.
    pub fn play_note(&self, pitch: u8, vel: u8) {
        if let Ok(mut q) = self.audition.lock() {
            q.push((pitch, vel));
            if q.len() > 32 {
                let drop = q.len() - 32;
                q.drain(0..drop);
            }
        }
    }

    /// Take the queued pad clicks. The audio thread skips the read if the window holds the lock.
    pub fn take_audition(&self) -> Vec<(u8, u8)> {
        self.audition.try_lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }

    /// Remember a pitch and velocity the kit just played. The audio thread skips the write if the window holds the lock.
    pub fn note_hit(&self, pitch: u8, vel: u8) {
        if let Ok(mut hits) = self.hits.try_lock() {
            hits.push((pitch, vel, Instant::now()));
            if hits.len() > 64 {
                let drop = hits.len() - 64;
                hits.drain(0..drop);
            }
        }
    }

    /// Hits still inside the flash window: pitch, velocity, and 1 at the hit down to 0 when the flash ends.
    pub fn recent_hits(&self) -> Vec<(u8, u8, f32)> {
        const FLASH: f32 = 0.45;
        let Ok(mut hits) = self.hits.lock() else { return Vec::new() };
        let now = Instant::now();
        hits.retain(|(_, _, at)| now.duration_since(*at).as_secs_f32() < FLASH);
        hits.iter().map(|(pitch, vel, at)| {
            let age = now.duration_since(*at).as_secs_f32();
            (*pitch, *vel, (1.0 - age / FLASH).clamp(0.0, 1.0))
        }).collect()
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
