//! Plays the phrase through the character's kit, following the host, and plays the MIDI input.

use std::sync::Arc;

use lg_dsp::Instrument;
use lg_players::Note;
use lg_synth::dmd::DrumMachineDesigner;
use lg_synth::drums::StudioDrumKit;
use lg_synth::sampled::SampledInstrument;
use nice_plug::prelude::NoteEvent;
use session_ui::session::Follow;

use crate::shared::Shared;

enum Kit {
    Synth(StudioDrumKit),
    Machine(DrumMachineDesigner),
    Sampled(SampledInstrument),
}

impl Kit {
    fn note_on(&mut self, pitch: u8, vel: u8) {
        match self {
            Kit::Synth(k) => k.note_on(pitch, vel),
            Kit::Machine(k) => k.note_on(pitch, vel),
            Kit::Sampled(k) => k.note_on(pitch, vel),
        }
    }
    fn note_off(&mut self, pitch: u8) {
        match self {
            Kit::Synth(k) => k.note_off(pitch),
            Kit::Machine(k) => k.note_off(pitch),
            Kit::Sampled(k) => k.note_off(pitch),
        }
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        match self {
            Kit::Synth(k) => k.render(l, r),
            Kit::Machine(k) => k.render(l, r),
            Kit::Sampled(k) => k.render(l, r),
        }
    }
}

fn open_kit(key: &str, rate: f32) -> Kit {
    if let Some(style) = key.strip_prefix("dmd:") {
        return Kit::Machine(DrumMachineDesigner::with_style(rate, style.parse().unwrap_or(0)));
    }
    if let Some(rest) = key.strip_prefix("sample:") {
        let mut parts = rest.split(':');
        let id = parts.next().unwrap_or("");
        let synth = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if let Some(s) = SampledInstrument::load(id, rate) {
            return Kit::Sampled(s);
        }
        return Kit::Synth(StudioDrumKit::with_kit(rate, synth));
    }
    let synth = key.strip_prefix("synth:").and_then(|s| s.parse().ok()).unwrap_or(0);
    Kit::Synth(StudioDrumKit::with_kit(rate, synth))
}

struct Pending {
    pitch: u8,
    off_at: f64,
}

pub struct Engine {
    shared: Arc<Shared>,
    kit: Kit,
    kit_key: String,
    rate: f32,
    notes: Vec<Note>,
    bars: u32,
    seen_gen: u64,
    /// Phrase position in ticks, used while previewing with the host stopped.
    preview_tick: f64,
    last_tick: f64,
    pending: Vec<Pending>,
    onsets: Vec<u32>,
    follow: Follow,
}

impl Engine {
    pub fn new(shared: Arc<Shared>) -> Engine {
        Engine {
            shared,
            kit: Kit::Synth(StudioDrumKit::with_kit(48000.0, 0)),
            kit_key: String::new(),
            rate: 48000.0,
            notes: Vec::new(),
            bars: 8,
            seen_gen: 0,
            preview_tick: 0.0,
            last_tick: 0.0,
            pending: Vec::new(),
            onsets: Vec::new(),
            follow: Follow::Off,
        }
    }

    pub fn start(&mut self, rate: f32) {
        self.rate = rate;
        self.kit_key.clear();
        self.pull();
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.preview_tick = 0.0;
        self.last_tick = 0.0;
    }

    fn pull(&mut self) {
        let Ok(mut s) = self.shared.doc.try_lock() else { return };
        self.shared.apply_host(&mut s);
        if s.generation != self.seen_gen {
            self.notes = s.notes.clone();
            self.bars = s.bars;
            self.seen_gen = s.generation;
            self.follow = s.follow;
            let key = s.kit_key();
            if key != self.kit_key {
                self.kit = open_kit(&key, self.rate);
                self.kit_key = key;
            }
        }
        // Onsets the audio thread collected are handed to the session; the window or the next
        // pull rebuilds when the set changes.
        if self.follow != Follow::Off && s.onsets != self.onsets {
            s.onsets = self.onsets.clone();
            s.rebuild();
            self.notes = s.notes.clone();
            self.seen_gen = s.generation;
        }
    }

    pub fn event<S>(&mut self, e: NoteEvent<S>, tick: u32) {
        let to7 = |v: f32| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
        match e {
            NoteEvent::NoteOn { key, velocity, .. } => {
                let pitch = key.number_or_middle_c() & 127;
                let vel = to7(velocity).max(1);
                self.kit.note_on(pitch, vel);
                if self.follow != Follow::Off {
                    let len = self.bars.max(1) * 3840;
                    let at = tick % len.max(1);
                    if !self.onsets.contains(&at) {
                        self.onsets.push(at);
                        self.onsets.sort_unstable();
                    }
                }
            }
            NoteEvent::NoteOff { key, .. } | NoteEvent::Choke { key, .. } => {
                self.kit.note_off(key.number_or_middle_c() & 127);
            }
            _ => {}
        }
    }

    /// Render one slice. `tick` is the phrase position at the start of the slice, in ticks.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], tick: f64, playing: bool, preview: bool, bpm: f64) {
        self.pull();
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let active = playing || preview;
        let len = (self.bars.max(1) * 3840) as f64;
        let ticks_per_sample = bpm.max(1.0) / 60.0 / self.rate as f64 * 960.0;
        if active {
            let mut t0 = if playing { tick } else { self.preview_tick };
            t0 = t0.rem_euclid(len);
            let t1 = t0 + n as f64 * ticks_per_sample;
            self.trigger(t0, t1, len);
            if !playing {
                self.preview_tick = t1.rem_euclid(len);
            }
            self.last_tick = t1;
        } else {
            // Release notes that were sounding when playback stopped.
            for p in self.pending.drain(..) {
                self.kit.note_off(p.pitch);
            }
        }
        // Note-offs whose time has come.
        let now = if active { self.last_tick } else { f64::MAX };
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].off_at <= now || !active {
                self.kit.note_off(self.pending[i].pitch);
                self.pending.swap_remove(i);
            } else {
                i += 1;
            }
        }
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        self.kit.render(&mut l[..n], &mut r[..n]);
    }

    fn trigger(&mut self, t0: f64, t1: f64, len: f64) {
        // A wrap: the phrase looped inside this slice.
        if t1 - t0 >= len {
            return;
        }
        let wrapped = t1 > len;
        let end = if wrapped { len } else { t1 };
        self.hits(t0, end, 0.0);
        if wrapped {
            // Note-offs scheduled past the loop point still fire; starts in the new loop.
            for p in &mut self.pending {
                if p.off_at > len {
                    p.off_at -= len;
                }
            }
            self.hits(0.0, t1 - len, 0.0);
        }
    }

    fn hits(&mut self, from: f64, to: f64, _base: f64) {
        for n in &self.notes {
            if n.muted {
                continue;
            }
            let at = n.pos as f64;
            if at >= from && at < to {
                self.kit.note_on(n.pitch, n.velocity.max(1));
                self.pending.push(Pending { pitch: n.pitch, off_at: at + n.len.max(1) as f64 });
            }
        }
    }

    pub fn previewing(&self) -> bool {
        self.shared.doc.try_lock().map(|s| s.preview).unwrap_or(false) || self.shared.preview.value() > 0.5
    }
}
