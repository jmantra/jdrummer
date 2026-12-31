//! Plays the phrase through the character's kit, following the host, and plays the MIDI input.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

use lg_dsp::{Instrument, Plugin};
use lg_players::character::Groove;
use lg_players::Note;
use lg_synth::dmd::{self, DrumMachineDesigner};
use lg_synth::drums::StudioDrumKit;
use lg_synth::quick::{self, QuickSampler};
use lg_synth::sampled::SampledInstrument;
use lg_synth::sampler::Sampler;
use lg_synth::wav::Audio;
use nice_plug::prelude::NoteEvent;
use session_ui::dmd::{DmdDoc, PADS};
use session_ui::mixer::{Mixer, CHANNEL_COUNT};
use session_ui::soundfonts;

use crate::shared::Shared;

enum Kit {
    Synth(StudioDrumKit),
    Machine(DrumMachineDesigner),
    Sampled(SampledInstrument),
    SoundFont(Sampler),
}

impl Kit {
    fn note_on(&mut self, pitch: u8, vel: u8) {
        match self {
            Kit::Synth(k) => k.note_on(pitch, vel),
            Kit::Machine(k) => k.note_on(pitch, vel),
            Kit::Sampled(k) => k.note_on(pitch, vel),
            Kit::SoundFont(k) => k.note_on(pitch, vel),
        }
    }
    fn note_off(&mut self, pitch: u8) {
        match self {
            Kit::Synth(k) => k.note_off(pitch),
            Kit::Machine(k) => k.note_off(pitch),
            Kit::Sampled(k) => k.note_off(pitch),
            Kit::SoundFont(k) => k.note_off(pitch),
        }
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        match self {
            Kit::Synth(k) => k.render(l, r),
            Kit::Machine(k) => k.render(l, r),
            Kit::Sampled(k) => k.render(l, r),
            Kit::SoundFont(k) => k.render(l, r),
        }
    }
    fn render_fanout(&mut self, l: &mut [f32], r: &mut [f32], groups: &mut [(Vec<f32>, Vec<f32>)]) {
        match self {
            Kit::Synth(k) => k.render_fanout(l, r, groups),
            Kit::Machine(k) => k.render_fanout(l, r, groups),
            Kit::Sampled(k) => k.render_fanout(l, r, groups),
            Kit::SoundFont(k) => k.render_fanout(l, r, groups),
        }
    }
    fn reset(&mut self) {
        match self {
            Kit::Synth(k) => k.reset(),
            Kit::Machine(k) => k.reset(),
            Kit::Sampled(k) => k.reset(),
            Kit::SoundFont(k) => k.reset(),
        }
    }
}

/// One pad one-shot rendered from a kit.
pub struct RenderedPad {
    pub path: String,
    pub audio: Audio,
    pub name: String,
}

/// Names for the 48 Designer pads of `key`, taken from the sound that pad note plays.
pub fn kit_pad_names(key: &str) -> [String; PADS] {
    std::array::from_fn(|k| pad_sound_name(key, session_ui::dmd::FIRST_PAD + k as u8))
}

fn pad_sound_name(key: &str, note: u8) -> String {
    if key.starts_with("sf2:") {
        if let Some((path, bank, program)) = soundfonts::resolve(key) {
            if let Ok(names) = lg_synth::sampler::sf2_note_names(&path, bank, program) {
                let raw = names[note as usize].as_str();
                if raw.is_empty() {
                    return "Empty".into();
                }
                return session_ui::dmd::clean_pad_name(raw);
            }
        }
    }
    if key.starts_with("dmd:") {
        return session_ui::dmd::piece_name(note).to_string();
    }
    session_ui::dmd::gm_drum_name(note).to_string()
}

fn isolate_designer_pad(kit: &mut Kit, note: u8) {
    match kit {
        Kit::SoundFont(s) => s.keep_pad_note(note),
        Kit::Sampled(_) | Kit::Synth(_) | Kit::Machine(_) => {}
    }
}

/// Balance pan that stays at unity in the center, so the default mixer does not change the kit.
fn pan_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    if p >= 0.0 { (1.0 - p, 1.0) } else { (1.0, 1.0 + p) }
}

/// Per-channel compressor memory: peak envelope, slow loudness, and smoothed makeup.
#[derive(Clone, Copy)]
struct CompState {
    env: f32,
    dry_loud: f32,
    wet_loud: f32,
    dry_peak: f32,
    makeup: f32,
}

impl Default for CompState {
    fn default() -> Self {
        CompState { env: 0.0, dry_loud: 0.0, wet_loud: 0.0, dry_peak: 0.0, makeup: 1.0 }
    }
}

/// One-knob stereo compressor. Amount 0 is a bypass. Threshold, ratio, attack, and release are fixed.
/// Makeup slowly matches dry loudness, then caps so the hit does not get louder than it started.
fn compress_stereo(state: &mut CompState, left: f32, right: f32, amount: f32, rate: f32) -> (f32, f32) {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        state.makeup = 1.0;
        return (left, right);
    }
    let peak = left.abs().max(right.abs());
    let attack = (-1.0 / (0.010 * rate)).exp();
    let release = (-1.0 / (0.080 * rate)).exp();
    let coeff = if peak > state.env { attack } else { release };
    state.env = coeff * state.env + (1.0 - coeff) * peak;
    let thresh = lg_dsp::db_to_gain(-8.0 - amount * 22.0);
    let ratio = 1.0 + amount * 7.0;
    let gain = if state.env > thresh && state.env > 1e-9 {
        (state.env / thresh).powf(1.0 / ratio - 1.0)
    } else {
        1.0
    };
    let wet_l = left * gain;
    let wet_r = right * gain;
    let loud = (-1.0 / (0.250 * rate)).exp();
    let dry_ms = 0.5 * (left * left + right * right);
    let wet_ms = 0.5 * (wet_l * wet_l + wet_r * wet_r);
    state.dry_loud = loud * state.dry_loud + (1.0 - loud) * dry_ms;
    state.wet_loud = loud * state.wet_loud + (1.0 - loud) * wet_ms;

    let peak_rel = (-1.0 / (0.080 * rate)).exp();
    state.dry_peak = if peak > state.dry_peak { peak } else { peak_rel * state.dry_peak + (1.0 - peak_rel) * peak };

    let mut target = if state.wet_loud > 1e-12 && state.dry_loud > 1e-12 {
        (state.dry_loud / state.wet_loud).sqrt()
    } else {
        1.0
    };
    // Full compression can pull a drum hit down by more than 12 dB. The peak ceiling
    // below is what prevents clipping; this cap only stops runaway makeup on silence.
    target = target.clamp(1.0, lg_dsp::db_to_gain(24.0));

    let smooth = (-1.0 / (0.080 * rate)).exp();
    state.makeup = smooth * state.makeup + (1.0 - smooth) * target;
    let mut out_l = wet_l * state.makeup;
    let mut out_r = wet_r * state.makeup;
    // Keep the restored hit from rising above the dry peak, including the preserved transient.
    let out_peak = out_l.abs().max(out_r.abs());
    if state.dry_peak > 1e-9 && out_peak > state.dry_peak {
        let scale = state.dry_peak / out_peak;
        out_l *= scale;
        out_r *= scale;
    }
    (out_l, out_r)
}

/// Play each Designer pad note on `key` and write a one-shot WAV for it.
pub fn render_kit_pads(key: &str, rate: f32) -> Result<[RenderedPad; PADS], String> {
    let dir = crate::pads::pads_dir().ok_or_else(|| "no Pads folder".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let names = kit_pad_names(key);
    let mut pads: [Option<RenderedPad>; PADS] = std::array::from_fn(|_| None);
    for k in 0..PADS {
        let note = session_ui::dmd::FIRST_PAD + k as u8;
        let mut kit = open_kit(key, rate);
        isolate_designer_pad(&mut kit, note);
        kit.reset();
        let (left, right) = render_hit(&mut kit, note, rate);
        let path = dir.join(crate::pads::kit_hit_name(key, note));
        lg_synth::wav::write_wav_24(&path, rate.round() as u32, &left, &right).map_err(|e| e.to_string())?;
        let audio = crate::pads::decode(&path)?;
        pads[k] = Some(RenderedPad { path: path.display().to_string(), audio, name: names[k].clone() });
    }
    Ok(pads.map(|p| p.expect("rendered pad")))
}

fn render_hit(kit: &mut Kit, note: u8, rate: f32) -> (Vec<f32>, Vec<f32>) {
    const BLOCK: usize = 256;
    let max = (rate * 2.0).round() as usize;
    let min = (rate * 0.04).round() as usize;
    let quiet_need = (rate * 0.08).round() as usize;
    let mut left = Vec::with_capacity(max);
    let mut right = Vec::with_capacity(max);
    let mut bl = vec![0.0f32; BLOCK];
    let mut br = vec![0.0f32; BLOCK];
    kit.note_on(note, 110);
    let mut quiet = 0usize;
    while left.len() < max {
        bl.fill(0.0);
        br.fill(0.0);
        kit.render(&mut bl, &mut br);
        left.extend_from_slice(&bl);
        right.extend_from_slice(&br);
        let peak = bl.iter().chain(&br).fold(0.0f32, |a, x| a.max(x.abs()));
        if left.len() > min && peak < 0.0008 {
            quiet += BLOCK;
            if quiet >= quiet_need {
                break;
            }
        } else {
            quiet = 0;
        }
    }
    kit.note_off(note);
    let mut end = left.len();
    while end > min && left[end - 1].abs() < 0.0005 && right[end - 1].abs() < 0.0005 {
        end -= 1;
    }
    end = end.max(BLOCK.min(left.len()).max(1));
    left.truncate(end);
    right.truncate(end);
    (left, right)
}

fn shape_sample(q: &mut QuickSampler, tune: f32, level: f32, pan: f32, decay: f32) {
    q.set(quick::COARSE, tune);
    q.set(quick::TUNE, 0.0);
    q.set(quick::VOLUME, level);
    q.set(lg_synth::sampler_synth::PAN, pan);
    q.set(quick::END, decay.clamp(0.1, 1.0));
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
    if key.starts_with("sf2:") {
        if let Some((path, bank, program)) = soundfonts::resolve(key) {
            if let Ok(s) = Sampler::from_sf2(&path, bank, program, rate) {
                return Kit::SoundFont(s);
            }
        }
        return Kit::Synth(StudioDrumKit::with_kit(rate, 0));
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
    phrase_len: u32,
    seen_gen: u64,
    /// Phrase position in ticks, used while previewing with the host stopped.
    preview_tick: f64,
    pending: Vec<Pending>,
    /// Brush drummers in Sweep mode use the sampled brush sweeps. Other grooves do not.
    brush_sweep: bool,
    kit_rx: Option<Receiver<(String, Kit)>>,
    loading_key: Option<String>,
    sync_load: bool,
    /// Stereo-linked peak limiter gain, so overlapping drums cannot exceed full scale.
    limit_gain: f32,
    /// Matcher clip read position, in file samples.
    clip_pos: f64,
    /// Last clip copied from the UI thread, used if the clip lock is busy.
    clip_cache: Option<crate::shared::ClipPlay>,
    dmd_rev: u64,
    dmd_audio: [Option<Arc<Audio>>; PADS],
    dmd_paths: [Option<String>; PADS],
    dmd_decode: Option<Receiver<[Option<Arc<Audio>>; PADS]>>,
    /// Dry fan-out for the 16 jdrummer multi-out buses. Main still carries the full mix.
    groups: Vec<(Vec<f32>, Vec<f32>)>,
    /// Scratch for one play_span slice, so fan-out does not allocate while rendering.
    span_groups: Vec<(Vec<f32>, Vec<f32>)>,
    /// Last mixer copied from the session.
    mixer: Mixer,
    /// Per-channel compressor state, so gain reduction and makeup carry across buffers.
    comp: [CompState; CHANNEL_COUNT],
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
            phrase_len: 8 * 3840,
            seen_gen: 0,
            preview_tick: 0.0,
            pending: Vec::new(),
            brush_sweep: false,
            kit_rx: None,
            loading_key: None,
            sync_load: false,
            limit_gain: 1.0,
            clip_pos: 0.0,
            clip_cache: None,
            dmd_rev: 0,
            dmd_audio: std::array::from_fn(|_| None),
            dmd_paths: std::array::from_fn(|_| None),
            dmd_decode: None,
            groups: (0..lg_synth::multiout::OUTPUT_COUNT).map(|_| (Vec::new(), Vec::new())).collect(),
            span_groups: (0..lg_synth::multiout::OUTPUT_COUNT).map(|_| (Vec::new(), Vec::new())).collect(),
            mixer: Mixer::default(),
            comp: [CompState::default(); CHANNEL_COUNT],
        }
    }

    pub fn groups(&self) -> &[(Vec<f32>, Vec<f32>)] {
        &self.groups
    }

    pub fn start(&mut self, rate: f32) {
        self.rate = rate;
        self.limit_gain = 1.0;
        self.comp = [CompState::default(); CHANNEL_COUNT];
        self.kit_key.clear();
        self.sync_load = true;
        self.pull();
        self.sync_load = false;
    }

    fn take_loaded_kit(&mut self) {
        let Some(rx) = self.kit_rx.as_ref() else { return };
        match rx.try_recv() {
            Ok((key, kit)) => {
                if self.loading_key.as_deref() == Some(key.as_str()) {
                    let old = std::mem::replace(&mut self.kit, kit);
                    self.kit_key = key;
                    self.dmd_rev = 0;
                    std::thread::spawn(move || drop(old));
                } else {
                    std::thread::spawn(move || drop(kit));
                }
                self.kit_rx = None;
                self.loading_key = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.kit_rx = None;
                self.loading_key = None;
            }
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.preview_tick = 0.0;
        self.limit_gain = 1.0;
        self.comp = [CompState::default(); CHANNEL_COUNT];
        self.clip_pos = 0.0;
    }

    /// Restart matcher clip and phrase playback from the top.
    pub fn restart_matcher(&mut self) {
        self.restart_phrase();
        self.clip_pos = 0.0;
    }

    /// Restart the matcher phrase without moving the looping clip.
    fn restart_phrase(&mut self) {
        for p in self.pending.drain(..) {
            self.kit.note_off(p.pitch);
        }
        self.preview_tick = 0.0;
    }

    fn pull(&mut self) {
        self.take_loaded_kit();
        let Ok(mut s) = self.shared.doc.try_lock() else { return };
        self.shared.apply_host(&mut s);
        let c = s.params.character();
        self.brush_sweep = c.style.groove == Groove::Brush && !s.params.brush_taps;
        if s.generation != self.seen_gen {
            self.notes = s.notes.clone();
            self.bars = s.bars;
            self.phrase_len = s.length_ticks();
            self.seen_gen = s.generation;
        }
        let key = s.kit_key();
        let dmd = if key.starts_with("dmd:") { Some(s.dmd.clone()) } else { None };
        self.mixer = s.mixer.clamped();
        drop(s);
        self.take_loaded_kit();
        if key != self.kit_key {
            if self.sync_load {
                let old = std::mem::replace(&mut self.kit, open_kit(&key, self.rate));
                self.kit_key = key;
                self.dmd_rev = 0;
                std::thread::spawn(move || drop(old));
            } else if self.loading_key.as_deref() != Some(key.as_str()) {
                let (tx, rx) = mpsc::channel();
                let load_key = key.clone();
                let rate = self.rate;
                std::thread::spawn(move || {
                    let kit = open_kit(&load_key, rate);
                    let _ = tx.send((load_key, kit));
                });
                self.kit_rx = Some(rx);
                self.loading_key = Some(key);
            }
        }
        if let Some(doc) = dmd {
            self.sync_dmd(&doc);
        }
    }

    fn sync_dmd(&mut self, doc: &DmdDoc) {
        let paths = std::array::from_fn(|i| doc.pads[i].sample.clone());
        if let Some(rx) = &self.dmd_decode {
            if let Ok(decoded) = rx.try_recv() {
                self.dmd_audio = decoded.clone();
                if let Ok(mut slot) = self.shared.dmd_audio.try_lock() {
                    *slot = decoded;
                }
                self.dmd_decode = None;
                self.dmd_rev = 0;
            }
        }
        if let Ok(slot) = self.shared.dmd_audio.try_lock() {
            for (i, audio) in slot.iter().enumerate() {
                self.dmd_audio[i] = audio.clone();
            }
        }
        if paths != self.dmd_paths && self.dmd_decode.is_none() {
            let missing = paths.iter().enumerate().any(|(i, path)| path.is_some() && self.dmd_audio[i].is_none());
            if missing {
                let want = paths.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let decoded = std::array::from_fn(|i| want[i].as_ref().and_then(|p| crate::pads::decode(std::path::Path::new(p)).ok().map(Arc::new)));
                    let _ = tx.send(decoded);
                });
                self.dmd_decode = Some(rx);
            }
            self.dmd_paths = paths;
            self.dmd_rev = 0;
        }
        if self.dmd_rev == doc.rev || !matches!(self.kit, Kit::Machine(_)) {
            return;
        }
        self.apply_dmd(doc);
        self.dmd_rev = doc.rev;
    }

    fn apply_dmd(&mut self, doc: &DmdDoc) {
        let Kit::Machine(kit) = &mut self.kit else { return };
        if (kit.get(2).round() as u8) != doc.style {
            kit.set(2, doc.style as f32);
        }
        kit.set(0, doc.volume);
        kit.set(1, doc.room);
        kit.set(dmd::PUNCH, doc.punch);
        kit.set(dmd::HAT_TONE, doc.hat_tone);
        kit.set(dmd::WIRES, doc.wires);
        kit.set(dmd::WIDTH, doc.width);
        for k in 0..PADS {
            let note = dmd::FIRST_PAD + k as u8;
            let pad = &doc.pads[k];
            kit.set(dmd::pad_param(k, 0), pad.kit as f32);
            kit.set(dmd::pad_param(k, 1), pad.src as f32);
            kit.set(dmd::pad_param(k, 2), pad.tune);
            kit.set(dmd::pad_param(k, 3), pad.level);
            kit.set(dmd::pad_param(k, 4), pad.pan);
            kit.set(dmd::pad_param(k, 5), pad.decay);
            kit.set(dmd::pad_param(k, 6), pad.choke as f32);
            kit.muted[note as usize] = doc.muted[k];
            kit.soloed[note as usize] = doc.soloed[k];
            match self.dmd_audio[k].as_ref() {
                Some(audio) => {
                    kit.set_pad_sample(note, audio);
                    if let Some(q) = kit.pad_quick_mut(note) {
                        shape_sample(q, pad.tune, pad.level, pad.pan, pad.decay);
                    }
                }
                None => kit.clear_pad_sample(note),
            }
        }
        kit.doc_rev = doc.rev;
    }

    /// Play notes clicked on the kit pads.
    pub fn play_audition(&mut self) {
        self.pull();
        for (pitch, vel) in self.shared.take_audition() {
            if vel == 0 {
                self.kit.note_off(pitch);
            } else {
                self.kit.note_on(pitch, vel.max(1));
                self.shared.note_hit(pitch, vel.max(1));
            }
        }
    }

    pub fn event<S>(&mut self, e: NoteEvent<S>, _tick: u32) {
        let to7 = |v: f32| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
        match e {
            NoteEvent::NoteOn { key, velocity, .. } => {
                let pitch = key.number_or_middle_c() & 127;
                let vel = to7(velocity).max(1);
                self.kit.note_on(pitch, vel);
                self.shared.note_hit(pitch, vel);
            }
            NoteEvent::NoteOff { key, .. } | NoteEvent::Choke { key, .. } => {
                self.kit.note_off(key.number_or_middle_c() & 127);
            }
            _ => {}
        }
    }

    /// Render one slice. `tick` is the phrase position at the start of the slice, in ticks.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], tick: f64, playing: bool, preview: bool, bpm: f64) {
        self.render_inner(l, r, tick, playing, preview, bpm, false);
    }

    /// Same as [`Self::render`], and also fill the 16 dry multi-out group buffers.
    pub fn render_multi(&mut self, l: &mut [f32], r: &mut [f32], tick: f64, playing: bool, preview: bool, bpm: f64) {
        self.render_inner(l, r, tick, playing, preview, bpm, true);
    }

    fn render_inner(&mut self, l: &mut [f32], r: &mut [f32], tick: f64, playing: bool, preview: bool, bpm: f64, fanout: bool) {
        self.pull();
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let active = playing || preview;
        let len = self.phrase_len.max(1) as f64;
        let ticks_per_sample = bpm.max(1.0) / 60.0 / self.rate as f64 * 960.0;
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        if fanout {
            for (a, b) in &mut self.groups {
                a.resize(n, 0.0);
                b.resize(n, 0.0);
                a[..n].fill(0.0);
                b[..n].fill(0.0);
            }
        }
        if active {
            let mut t0 = if playing { tick } else { self.preview_tick };
            t0 = t0.rem_euclid(len);
            let t1 = t0 + n as f64 * ticks_per_sample;
            // Play note-ons and note-offs at their tick, rendering the samples between them.
            // Groove notes are often only a few ticks long; releasing them before any samples
            // are rendered silences kits that honor note-off, including SoundFonts.
            if t1 - t0 >= len {
                self.play_span(&mut l[..n], &mut r[..n], 0.0, len, ticks_per_sample, fanout);
            } else if t1 > len {
                let n0 = (((len - t0) / ticks_per_sample.max(1e-12)).round() as usize).clamp(1, n.saturating_sub(1).max(1)).min(n);
                self.play_span(&mut l[..n0], &mut r[..n0], t0, len, ticks_per_sample, fanout);
                for p in &mut self.pending {
                    if p.off_at > len {
                        p.off_at -= len;
                    }
                }
                if n0 < n {
                    self.play_span(&mut l[n0..n], &mut r[n0..n], 0.0, t1 - len, ticks_per_sample, fanout);
                }
            } else {
                self.play_span(&mut l[..n], &mut r[..n], t0, t1, ticks_per_sample, fanout);
            }
            if !playing {
                self.preview_tick = t1.rem_euclid(len);
            }
        } else {
            // Release notes that were sounding when playback stopped.
            for p in self.pending.drain(..) {
                self.kit.note_off(p.pitch);
            }
            self.render_kit(&mut l[..n], &mut r[..n], fanout);
        }
        if fanout {
            self.apply_mixer(&mut l[..n], &mut r[..n]);
        }
        if self.shared.matcher.play_clip.load(std::sync::atomic::Ordering::Relaxed) {
            let wrapped = self.mix_clip(&mut l[..n], &mut r[..n]);
            if wrapped && preview {
                self.restart_phrase();
            }
        } else {
            self.clip_pos = 0.0;
        }
        self.limit_peaks(&mut l[..n], &mut r[..n]);
    }

    /// Mix the 16 fan-out groups, then rebuild Main from those groups plus the kit room residual.
    fn apply_mixer(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        // Leave the room (and any other Main-only signal) in l/r by subtracting the dry groups.
        let mut dry_energy = 0.0f32;
        for (gl, gr) in &self.groups {
            let m = n.min(gl.len()).min(gr.len());
            for i in 0..m {
                dry_energy += gl[i] * gl[i] + gr[i] * gr[i];
                l[i] -= gl[i];
                r[i] -= gr[i];
            }
        }
        let mixer = self.mixer;
        let rate = self.rate.max(1.0);
        let mut proc_energy = 0.0f32;
        for (idx, ch) in mixer.channels.iter().enumerate() {
            let Some((gl, gr)) = self.groups.get_mut(idx) else { break };
            let m = n.min(gl.len()).min(gr.len());
            let (pan_l, pan_r) = pan_gains(ch.pan);
            let gain = if ch.mute { 0.0 } else { ch.volume };
            let state = &mut self.comp[idx];
            for i in 0..m {
                let (cl, cr) = compress_stereo(state, gl[i], gr[i], ch.compress, rate);
                gl[i] = cl * gain * pan_l;
                gr[i] = cr * gain * pan_r;
                proc_energy += gl[i] * gl[i] + gr[i] * gr[i];
            }
        }
        // Room follows the dry mix, so muting every channel also silences the room on Main.
        let room = if dry_energy > 1e-12 { (proc_energy / dry_energy).sqrt() } else { 1.0 };
        for i in 0..n {
            l[i] *= room;
            r[i] *= room;
        }
        for (gl, gr) in &self.groups {
            let m = n.min(gl.len()).min(gr.len());
            for i in 0..m {
                l[i] += gl[i];
                r[i] += gr[i];
            }
        }
        let master = mixer.master;
        for i in 0..n {
            l[i] *= master;
            r[i] *= master;
        }
    }

    fn render_kit(&mut self, l: &mut [f32], r: &mut [f32], fanout: bool) {
        if fanout {
            let mut groups = std::mem::take(&mut self.groups);
            self.kit.render_fanout(l, r, &mut groups);
            self.groups = groups;
        } else {
            self.kit.render(l, r);
        }
    }

    /// Mix the matcher clip into the slice. Returns true when the clip looped.
    fn mix_clip(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        if let Ok(slot) = self.shared.matcher.clip.try_lock() {
            self.clip_cache = slot.clone();
        }
        let Some(clip) = self.clip_cache.clone() else { return false };
        if clip.samples.is_empty() {
            return false;
        }
        let ratio = clip.rate.max(1.0) as f64 / self.rate.max(1.0) as f64;
        let len = clip.samples.len();
        let mut wrapped = false;
        for i in 0..l.len().min(r.len()) {
            if self.clip_pos >= len as f64 {
                self.clip_pos = 0.0;
                wrapped = true;
            }
            let pos0 = self.clip_pos.floor() as usize % len;
            let pos1 = (pos0 + 1) % len;
            let frac = (self.clip_pos - pos0 as f64) as f32;
            let sample = clip.samples[pos0] + (clip.samples[pos1] - clip.samples[pos0]) * frac;
            l[i] += sample * 0.7;
            r[i] += sample * 0.7;
            self.clip_pos += ratio;
        }
        wrapped
    }

    /// Keep the louder speaker at or below -1 dBFS. Attack is immediate; release is about 80 ms.
    fn limit_peaks(&mut self, l: &mut [f32], r: &mut [f32]) {
        const CEILING: f32 = 0.8912509; // -1 dBFS
        let release = (-1.0 / (0.080 * self.rate.max(1.0))).exp();
        let n = l.len().min(r.len());
        for i in 0..n {
            let peak = l[i].abs().max(r[i].abs());
            let needed = if peak > CEILING { CEILING / peak } else { 1.0 };
            if needed < self.limit_gain {
                self.limit_gain = needed;
            } else {
                self.limit_gain = needed + (self.limit_gain - needed) * release;
            }
            l[i] *= self.limit_gain;
            r[i] *= self.limit_gain;
        }
    }

    /// Render `[from, to)` while firing note-ons and note-offs at their ticks.
    fn play_span(&mut self, l: &mut [f32], r: &mut [f32], from: f64, to: f64, ticks_per_sample: f64, fanout: bool) {
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let tps = ticks_per_sample.max(1e-12);
        let mut sample = 0usize;
        let mut tick = from;
        self.release_offs(from);
        loop {
            let next_on = self.notes.iter().filter(|n| !n.muted).map(|n| n.pos as f64).filter(|&p| p >= tick && p < to).min_by(|a, b| a.partial_cmp(b).unwrap());
            let next_off = self.pending.iter().map(|p| p.off_at).filter(|&p| p >= tick && p < to).min_by(|a, b| a.partial_cmp(b).unwrap());
            let next = next_on.into_iter().chain(next_off).fold(to, f64::min);
            let target = if next >= to - 1e-9 {
                n
            } else {
                (((next - from) / tps).round() as isize).max(0) as usize
            }
            .clamp(sample, n);
            if target > sample {
                self.render_kit_span(l, r, sample, target, fanout);
                sample = target;
            }
            if next >= to - 1e-9 {
                break;
            }
            // Offs before ons so a retrigger on the same pitch is not cut by the previous note.
            self.release_offs(next);
            self.hits(next, next + 0.5, 0.0);
            tick = next + 1e-9;
            if sample >= n {
                break;
            }
        }
        if sample < n {
            self.render_kit_span(l, r, sample, n, fanout);
        }
        self.release_offs(to);
    }

    fn render_kit_span(&mut self, l: &mut [f32], r: &mut [f32], from: usize, to: usize, fanout: bool) {
        if !fanout {
            self.kit.render(&mut l[from..to], &mut r[from..to]);
            return;
        }
        let n = to - from;
        for (a, b) in &mut self.span_groups {
            a.resize(n, 0.0);
            b.resize(n, 0.0);
            a[..n].fill(0.0);
            b[..n].fill(0.0);
        }
        let mut spans = std::mem::take(&mut self.span_groups);
        self.kit.render_fanout(&mut l[from..to], &mut r[from..to], &mut spans);
        for (dst, src) in self.groups.iter_mut().zip(spans.iter()) {
            let m = n.min(dst.0.len().saturating_sub(from)).min(src.0.len());
            dst.0[from..from + m].copy_from_slice(&src.0[..m]);
            dst.1[from..from + m].copy_from_slice(&src.1[..m]);
        }
        self.span_groups = spans;
    }

    fn release_offs(&mut self, now: f64) {
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].off_at <= now + 1e-9 {
                self.kit.note_off(self.pending[i].pitch);
                self.pending.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn hits(&mut self, from: f64, to: f64, _base: f64) {
        for n in &self.notes {
            if n.muted {
                continue;
            }
            let at = n.pos as f64;
            if at >= from && at < to {
                let mut pitch = n.pitch;
                let mut vel = n.velocity.max(1);
                // Sampled Brush Kit maps soft snare (and clap) to 3-second sweep samples.
                // Those sweeps belong to a brush drummer's sweep, not to ghost notes on other grooves.
                if self.kit_key.starts_with("sample:drums-brush") && !self.brush_sweep {
                    if pitch == 39 {
                        pitch = 38;
                        vel = vel.max(50);
                    } else if pitch == 38 && vel <= 44 {
                        vel = 50;
                    }
                }
                self.kit.note_on(pitch, vel);
                self.shared.note_hit(pitch, vel);
                self.pending.push(Pending { pitch, off_at: at + n.len.max(1) as f64 });
            }
        }
    }

    pub fn previewing(&self) -> bool {
        self.shared.doc.try_lock().map(|s| s.preview).unwrap_or(false) || self.shared.preview.value() > 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(kit: &mut Kit) -> f32 {
        kit.note_on(36, 110);
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        kit.render(&mut l, &mut r);
        l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()))
    }

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }

    fn empty_groups(n: usize) -> Vec<(Vec<f32>, Vec<f32>)> {
        (0..lg_synth::multiout::OUTPUT_COUNT).map(|_| (vec![0.0; n], vec![0.0; n])).collect()
    }

    fn assert_fanout(kit: &mut Kit, note: u8, group: usize, other: usize) {
        kit.reset();
        kit.note_on(note, 120);
        let n = 2048;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        let mut groups = empty_groups(n);
        kit.render_fanout(&mut l, &mut r, &mut groups);
        assert!(energy(&l) + energy(&r) > 1e-4, "note {note} stays on Main");
        assert!(energy(&groups[group].0) + energy(&groups[group].1) > 1e-4, "note {note} on group {group}");
        assert!(energy(&groups[other].0) + energy(&groups[other].1) < 1e-8, "note {note} silent on group {other}");
    }

    fn mixer_engine(kit: &str) -> (Arc<Shared>, Engine) {
        let shared = Arc::new(Shared::new());
        {
            let mut session = shared.doc.lock().unwrap();
            session.choose_kit(kit);
        }
        let mut engine = Engine::new(shared.clone());
        engine.start(48000.0);
        (shared, engine)
    }

    fn set_mixer(shared: &Shared, edit: impl FnOnce(&mut session_ui::mixer::Mixer)) {
        let mut session = shared.doc.lock().unwrap();
        edit(&mut session.mixer);
        session.mixer = session.mixer.clamped();
    }

    fn render_notes(engine: &mut Engine, notes: &[u8], n: usize) -> (Vec<f32>, Vec<f32>) {
        engine.reset();
        engine.kit.reset();
        for &note in notes {
            engine.kit.note_on(note, 120);
        }
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        engine.render_multi(&mut l, &mut r, 0.0, false, false, 120.0);
        (l, r)
    }

    #[test]
    fn default_mixer_leaves_main_unchanged() {
        let (_shared, mut engine) = mixer_engine("synth:0");
        engine.kit.note_on(36, 120);
        engine.kit.note_on(38, 110);
        let n = 2048;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        for (a, b) in &mut engine.groups {
            a.resize(n, 0.0);
            b.resize(n, 0.0);
            a.fill(0.0);
            b.fill(0.0);
        }
        let mut groups = std::mem::take(&mut engine.groups);
        engine.kit.render_fanout(&mut l, &mut r, &mut groups);
        engine.groups = groups;
        let before_l = l.clone();
        let before_r = r.clone();
        engine.apply_mixer(&mut l, &mut r);
        let err = before_l.iter().zip(&l).chain(before_r.iter().zip(&r)).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(err < 1e-5, "default mixer changed Main by {err}");
    }

    #[test]
    fn mute_kick_silences_kick_and_leaves_snare() {
        let (shared, mut engine) = mixer_engine("synth:0");
        set_mixer(&shared, |m| m.channels[0].mute = true);
        let (_l, _r) = render_notes(&mut engine, &[36, 38], 2048);
        let kick = energy(&engine.groups()[0].0) + energy(&engine.groups()[0].1);
        let snare = energy(&engine.groups()[1].0) + energy(&engine.groups()[1].1);
        assert!(kick < 1e-8, "muted kick aux {kick}");
        assert!(snare > 1e-4, "snare aux {snare}");

        let (shared, mut engine) = mixer_engine("synth:0");
        let (open_l, open_r) = render_notes(&mut engine, &[36], 2048);
        set_mixer(&shared, |m| m.channels[0].volume = 0.0);
        let (mute_l, mute_r) = render_notes(&mut engine, &[36], 2048);
        assert!(energy(&open_l) + energy(&open_r) > 1e-4);
        assert!(energy(&mute_l) + energy(&mute_r) < 1e-6, "zero kick volume still on Main");
    }

    #[test]
    fn hard_pan_moves_a_channel_to_one_side() {
        let (shared, mut engine) = mixer_engine("synth:0");
        set_mixer(&shared, |m| m.channels[0].pan = -1.0);
        let _ = render_notes(&mut engine, &[36], 2048);
        let left = energy(&engine.groups()[0].0);
        let right = energy(&engine.groups()[0].1);
        assert!(left > 1e-4, "hard left kick {left}");
        assert!(right < 1e-8, "hard left still on the right {right}");
    }

    fn peak_pair(l: &[f32], r: &[f32]) -> f32 {
        l.iter().chain(r).fold(0.0f32, |a, x| a.max(x.abs()))
    }

    fn rms_pair(l: &[f32], r: &[f32]) -> f32 {
        let n = (l.len() + r.len()).max(1) as f32;
        ((energy(l) + energy(r)) / n).sqrt()
    }

    fn render_kicks(engine: &mut Engine, hits: usize, gap: usize) -> (Vec<f32>, Vec<f32>) {
        engine.reset();
        engine.kit.reset();
        let n = hits * gap;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        for h in 0..hits {
            engine.kit.note_on(36, 120);
            let at = h * gap;
            engine.render_multi(&mut l[at..at + gap], &mut r[at..at + gap], 0.0, false, false, 120.0);
        }
        (l, r)
    }

    #[test]
    fn compression_controls_peaks_without_dropping_loudness() {
        let (_shared, mut open) = mixer_engine("synth:0");
        let _ = render_kicks(&mut open, 6, 8000);
        let open_l = open.groups()[0].0.clone();
        let open_r = open.groups()[0].1.clone();
        let open_peak = peak_pair(&open_l, &open_r);
        let open_rms = rms_pair(&open_l, &open_r);
        let open_energy = energy(&open_l) + energy(&open_r);

        let (shared, mut crushed) = mixer_engine("synth:0");
        set_mixer(&shared, |m| m.channels[0].compress = 1.0);
        let _ = render_kicks(&mut crushed, 6, 8000);
        let comp_l = &crushed.groups()[0].0;
        let comp_r = &crushed.groups()[0].1;
        let comp_peak = peak_pair(comp_l, comp_r);
        let comp_rms = rms_pair(comp_l, comp_r);
        let comp_energy = energy(comp_l) + energy(comp_r);

        assert!(open_peak > 0.05, "open kick peak {open_peak}");
        assert!(open_rms > 1e-4, "open kick rms {open_rms}");
        let open_crest = open_peak / open_rms;
        let comp_crest = comp_peak / comp_rms.max(1e-9);
        // The 10 ms attack keeps the kick click, so the peak stays near the dry hit.
        // Makeup brings the body back, which is what restores loudness.
        let energy_ratio = comp_energy / open_energy.max(1e-9);
        assert!(energy_ratio > 0.7 && energy_ratio < 1.15, "compressed energy ratio {energy_ratio}");
        assert!(comp_rms > open_rms * 0.85, "compressed rms {comp_rms} vs open {open_rms}");
        assert!(comp_peak <= open_peak * 1.02, "compressed peak {comp_peak} vs open {open_peak}");
        assert!(comp_crest < open_crest * 1.15, "crest {comp_crest} vs open {open_crest}");
    }

    #[test]
    fn master_scales_main() {
        let (shared, mut engine) = mixer_engine("synth:0");
        let (full_l, full_r) = render_notes(&mut engine, &[36], 2048);
        set_mixer(&shared, |m| m.master = 0.5);
        let (half_l, half_r) = render_notes(&mut engine, &[36], 2048);
        let full = energy(&full_l) + energy(&full_r);
        let half = energy(&half_l) + energy(&half_r);
        assert!(full > 1e-4, "full master {full}");
        let ratio = half / full;
        assert!((ratio - 0.25).abs() < 0.05, "master half energy ratio {ratio}");
    }

    #[test]
    fn fanout_puts_kick_and_snare_on_their_own_buses() {
        let mut synth = open_kit("synth:0", 48000.0);
        assert_fanout(&mut synth, 36, 0, 1);
        assert_fanout(&mut synth, 38, 1, 0);

        let mut dmd = open_kit("dmd:0", 48000.0);
        assert_fanout(&mut dmd, 36, 0, 1);
        assert_fanout(&mut dmd, 38, 1, 0);

        let mut sf2 = open_kit("sf2:Travis_Barker.sf2:128:0", 48000.0);
        if matches!(sf2, Kit::SoundFont(_)) {
            assert_fanout(&mut sf2, 36, 0, 1);
            assert_fanout(&mut sf2, 38, 1, 0);
        }

        let sampled = open_kit("sample:drums-modern:0", 48000.0);
        if matches!(sampled, Kit::Sampled(_)) {
            let mut sampled = sampled;
            assert_fanout(&mut sampled, 36, 0, 1);
            assert_fanout(&mut sampled, 38, 1, 0);
        }
    }

    #[test]
    fn soundfont_kit_loads_and_missing_file_falls_back_to_synth() {
        let mut kit = open_kit("sf2:Travis_Barker.sf2:128:0", 48000.0);
        assert!(matches!(kit, Kit::SoundFont(_)));
        assert!(peak(&mut kit) > 0.0);

        let mut missing = open_kit("sf2:Missing-Kit.sf2:0:0", 48000.0);
        assert!(matches!(missing, Kit::Synth(_)));
        assert!(peak(&mut missing) > 0.0);
    }

    #[test]
    fn overlapping_dance_drums_stay_under_the_limiter_ceiling() {
        let shared = Arc::new(Shared::new());
        let mut engine = Engine::new(shared);
        engine.start(48000.0);
        engine.kit = open_kit("sf2:Dance Drums.sf2:120:26", 48000.0);
        engine.kit.note_on(36, 127);
        engine.kit.note_on(38, 127);
        engine.kit.note_on(42, 127);
        let mut l = vec![0.0f32; 24000];
        let mut r = vec![0.0f32; 24000];
        engine.kit.render(&mut l, &mut r);
        let raw = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        engine.limit_peaks(&mut l, &mut r);
        let limited = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(raw > 1.0, "overlap should still be hot before limiting, peak {raw}");
        assert!(limited <= 0.892, "limited peak {limited}");
    }

    #[test]
    fn short_soundfont_preview_notes_are_audible() {
        let shared = Arc::new(Shared::new());
        let mut engine = Engine::new(shared);
        engine.start(48000.0);
        engine.kit = open_kit("sf2:AVL Black Pearl.sf2:0:0", 48000.0);
        engine.kit_key = "sf2:AVL Black Pearl.sf2:0:0".into();
        engine.notes = vec![Note { channel: 9, pitch: 36, velocity: 110, pos: 0, len: 5, muted: false }];
        engine.phrase_len = 30720;
        engine.preview_tick = 0.0;
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        engine.render(&mut l, &mut r, 0.0, false, true, 120.0);
        let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.01, "5-tick SoundFont preview peak {peak}");
    }

    #[test]
    fn matcher_clip_playback_is_audible() {
        let shared = Arc::new(Shared::new());
        shared.set_matcher_clip(Some(crate::shared::ClipPlay { samples: Arc::new(vec![0.5; 2048]), rate: 48000.0 }));
        shared.set_matcher_play(true, false, 0.0);
        let mut engine = Engine::new(shared);
        engine.start(48000.0);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        engine.render(&mut l, &mut r, 0.0, false, false, 120.0);
        let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.2, "clip peak {peak}");
    }

    #[test]
    fn play_both_mixes_clip_and_groove() {
        let shared = Arc::new(Shared::new());
        shared.set_matcher_clip(Some(crate::shared::ClipPlay { samples: Arc::new(vec![0.4; 4096]), rate: 48000.0 }));
        shared.set_matcher_play(true, true, 120.0);
        let mut engine = Engine::new(shared);
        engine.start(48000.0);
        engine.notes = vec![Note { channel: 9, pitch: 36, velocity: 110, pos: 0, len: 240, muted: false }];
        engine.phrase_len = 30720;
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        engine.render(&mut l, &mut r, 0.0, false, true, 120.0);
        let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.2, "mixed peak {peak}");
    }

    #[test]
    fn designer_pad_sample_is_audible_and_clear_restores_the_kit() {
        let dir = std::env::temp_dir().join("jdrummer-dmd-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("click.wav");
        lg_synth::wav::write_wav_24_mono(&path, 48000, &[0.8; 2048]).unwrap();
        let shared = Arc::new(Shared::new());
        {
            let mut doc = shared.doc.lock().unwrap();
            doc.choose_kit("dmd:0");
            doc.dmd.pads[0].sample = Some(path.display().to_string());
            doc.dmd.touch();
        }
        let audio = crate::pads::decode(&path).unwrap();
        shared.set_dmd_audio(0, Some(Arc::new(audio)));
        let mut engine = Engine::new(shared.clone());
        engine.start(48000.0);
        engine.kit.note_on(36, 110);
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        engine.kit.render(&mut l, &mut r);
        let sample_peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(sample_peak > 0.2, "sample peak {sample_peak}");

        {
            let mut doc = shared.doc.lock().unwrap();
            doc.dmd.pads[0].sample = None;
            doc.dmd.touch();
        }
        shared.set_dmd_audio(0, None);
        engine.pull();
        let Kit::Machine(kit) = &engine.kit else { panic!("dmd kit") };
        assert!(kit.pad_quick(36).is_none());
        engine.kit.note_on(36, 110);
        l.fill(0.0);
        r.fill(0.0);
        engine.kit.render(&mut l, &mut r);
        let kit_peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(kit_peak > 0.01, "kit peak {kit_peak}");
    }

    #[test]
    fn rendered_kit_pad_is_audible_and_a_user_sample_can_replace_it() {
        let pads = render_kit_pads("synth:0", 48000.0).expect("render synth kit");
        let kick = &pads[0];
        let rendered_peak = kick.audio.channels.iter().flatten().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(rendered_peak > 0.01, "rendered peak {rendered_peak}");

        let shared = Arc::new(Shared::new());
        {
            let mut doc = shared.doc.lock().unwrap();
            let paths = std::array::from_fn(|i| pads[i].path.clone());
            let names = std::array::from_fn(|i| pads[i].name.clone());
            doc.finish_designer_load("synth:0", &paths, &names);
        }
        shared.set_dmd_audio(0, Some(Arc::new(kick.audio.clone())));
        let mut engine = Engine::new(shared.clone());
        engine.start(48000.0);
        engine.kit.note_on(36, 110);
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        engine.kit.render(&mut l, &mut r);
        let pad_peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(pad_peak > 0.01, "pad peak {pad_peak}");

        let dir = std::env::temp_dir().join("jdrummer-dmd-replace");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("user.wav");
        lg_synth::wav::write_wav_24_mono(&path, 48000, &[0.8; 2048]).unwrap();
        {
            let mut doc = shared.doc.lock().unwrap();
            doc.dmd.pads[0].sample = Some(path.display().to_string());
            doc.dmd.touch();
        }
        let audio = crate::pads::decode(&path).unwrap();
        shared.set_dmd_audio(0, Some(Arc::new(audio)));
        engine.pull();
        engine.kit.note_on(36, 110);
        l.fill(0.0);
        r.fill(0.0);
        engine.kit.render(&mut l, &mut r);
        let user_peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(user_peak > 0.2, "user peak {user_peak}");
    }

    fn tone_wav(name: &str, secs: f32) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("jdrummer-dmd-sliders");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(name);
        let n = (48000.0 * secs) as usize;
        let samples: Vec<f32> = (0..n).map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / 48000.0).sin() * 0.6).collect();
        lg_synth::wav::write_wav_24_mono(&path, 48000, &samples).unwrap();
        path
    }

    fn play_designer(sample: Option<&std::path::Path>, note: u8, frames: usize, edit: impl FnOnce(&mut session_ui::dmd::DmdDoc)) -> (Vec<f32>, Vec<f32>) {
        let shared = Arc::new(Shared::new());
        {
            let mut doc = shared.doc.lock().unwrap();
            doc.choose_kit("dmd:0");
            edit(&mut doc.dmd);
            if let Some(path) = sample {
                for pad in &mut doc.dmd.pads {
                    pad.sample = Some(path.display().to_string());
                }
            }
            doc.dmd.touch();
        }
        if let Some(path) = sample {
            let audio = crate::pads::decode(path).unwrap();
            for i in 0..PADS {
                shared.set_dmd_audio(i, Some(Arc::new(audio.clone())));
            }
        }
        let mut engine = Engine::new(shared);
        engine.start(48000.0);
        engine.kit.note_on(note, 110);
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        engine.kit.render(&mut l, &mut r);
        (l, r)
    }

    fn wave_diff(a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) -> f32 {
        a.0.iter().chain(&a.1).zip(b.0.iter().chain(&b.1)).map(|(x, y)| (x - y).abs()).sum::<f32>()
            / (a.0.len() + a.1.len()).max(1) as f32
    }

    fn peak_of(hit: &(Vec<f32>, Vec<f32>)) -> f32 {
        hit.0.iter().chain(&hit.1).fold(0.0f32, |a, x| a.max(x.abs()))
    }

    fn assert_changes(name: &str, a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) {
        let d = wave_diff(a, b);
        assert!(d > 0.002, "{name} did not change the sound ({d})");
        assert!(peak_of(a) > 0.005 && peak_of(b) > 0.001, "{name} went silent");
    }

    fn exclusive_pair(sample: Option<&std::path::Path>, choke: u8) -> (Vec<f32>, Vec<f32>) {
        let shared = Arc::new(Shared::new());
        {
            let mut doc = shared.doc.lock().unwrap();
            doc.choose_kit("dmd:0");
            if let Some(path) = sample {
                for pad in &mut doc.dmd.pads {
                    pad.sample = Some(path.display().to_string());
                }
            }
            doc.dmd.pads[0].choke = choke;
            doc.dmd.pads[2].choke = choke;
            doc.dmd.pads[0].decay = 4.0;
            doc.dmd.pads[2].decay = 4.0;
            doc.dmd.touch();
        }
        if let Some(path) = sample {
            let audio = crate::pads::decode(path).unwrap();
            for i in 0..PADS {
                shared.set_dmd_audio(i, Some(Arc::new(audio.clone())));
            }
        }
        let mut engine = Engine::new(shared);
        engine.start(48000.0);
        engine.kit.note_on(36, 110);
        let mut l = vec![0.0f32; 2000];
        let mut r = vec![0.0f32; 2000];
        engine.kit.render(&mut l, &mut r);
        engine.kit.note_on(38, 110);
        let mut l2 = vec![0.0f32; 8000];
        let mut r2 = vec![0.0f32; 8000];
        engine.kit.render(&mut l2, &mut r2);
        (l2, r2)
    }

    #[test]
    fn designer_kit_sliders_change_native_drums() {
        let n = 12000;
        let base = play_designer(None, 36, n, |_| {});
        assert_changes("Volume", &base, &play_designer(None, 36, n, |d| d.volume = -18.0));
        assert_changes("Room", &base, &play_designer(None, 36, n, |d| d.room = 1.0));
        assert_changes("Punch", &base, &play_designer(None, 36, n, |d| d.punch = 1.0));
        let hat = play_designer(None, 42, n, |_| {});
        let hat_tone = play_designer(None, 42, n, |d| d.hat_tone = 1.0);
        let hat_diff = wave_diff(&hat, &hat_tone);
        assert!(hat_diff > 0.0004, "Hi-Hat Tone did not change the sound ({hat_diff})");
        let snare = play_designer(None, 38, n, |_| {});
        assert_changes("Snare Wires", &snare, &play_designer(None, 38, n, |d| d.wires = 0.0));
        let hat_width = play_designer(None, 42, n, |_| {});
        let hat_narrow = play_designer(None, 42, n, |d| d.width = 0.0);
        let spread = |hit: &(Vec<f32>, Vec<f32>)| hit.0.iter().zip(&hit.1).map(|(l, r)| (l - r).abs()).sum::<f32>() / hit.0.len().max(1) as f32;
        let wide = spread(&hat_width);
        let narrow = spread(&hat_narrow);
        assert!(wide > narrow + 0.0001, "Stereo Width did not change the sound ({wide} vs {narrow})");
        assert!(peak_of(&hat_width) > 0.005 && peak_of(&hat_narrow) > 0.001, "Stereo Width went silent");
    }

    #[test]
    fn designer_pad_sliders_change_native_drums() {
        let n = 12000;
        let base = play_designer(None, 36, n, |_| {});
        assert_changes("Tune", &base, &play_designer(None, 36, n, |d| d.pads[0].tune = 7.0));
        assert_changes("Level", &base, &play_designer(None, 36, n, |d| d.pads[0].level = -18.0));
        assert_changes("Pan", &base, &play_designer(None, 36, n, |d| d.pads[0].pan = 1.0));
        assert_changes("Decay", &base, &play_designer(None, 36, n, |d| d.pads[0].decay = 0.2));
        let choked = exclusive_pair(None, 1);
        let free = exclusive_pair(None, 0);
        assert_changes("Exclusive", &free, &choked);
    }

    #[test]
    fn designer_drum_synth_sliders_change_native_drums() {
        let n = 12000;
        let base = play_designer(None, 36, n, |_| {});
        assert_changes("Sound", &base, &play_designer(None, 36, n, |d| d.pads[0].src = 38));
        assert_changes("Drum Synth Tune", &base, &play_designer(None, 36, n, |d| d.pads[0].tune = -8.0));
        assert_changes("Drum Synth Decay", &base, &play_designer(None, 36, n, |d| d.pads[0].decay = 0.25));
    }

    #[test]
    fn designer_sliders_change_sample_pads() {
        let path = tone_wav("tone.wav", 0.45);
        let n = 16000;
        let base = play_designer(Some(&path), 36, n, |_| {});
        assert!(peak_of(&base) > 0.05, "sample pad silent");
        assert_changes("Sample Volume", &base, &play_designer(Some(&path), 36, n, |d| d.volume = -18.0));
        assert_changes("Sample Room", &base, &play_designer(Some(&path), 36, n, |d| d.room = 1.0));
        assert_changes("Sample Tune", &base, &play_designer(Some(&path), 36, n, |d| d.pads[0].tune = 12.0));
        assert_changes("Sample Level", &base, &play_designer(Some(&path), 36, n, |d| d.pads[0].level = -18.0));
        assert_changes("Sample Pan", &base, &play_designer(Some(&path), 36, n, |d| d.pads[0].pan = 1.0));
        assert_changes("Sample Decay", &base, &play_designer(Some(&path), 36, n, |d| d.pads[0].decay = 0.2));
        assert_changes("Sample Exclusive", &exclusive_pair(Some(&path), 0), &exclusive_pair(Some(&path), 1));
    }

    fn assert_pad_labels_match_kit(key: &str) {
        let names = kit_pad_names(key);
        let paths = std::array::from_fn(|i| format!("/tmp/{key}-{i}.wav"));
        let mut doc = session_ui::dmd::DmdDoc::default();
        doc.load_kit_named(key, &paths, &names);
        for k in 0..PADS {
            let note = session_ui::dmd::FIRST_PAD + k as u8;
            let label = doc.pad_name(note);
            let sound = if key.starts_with("sf2:") {
                let (path, bank, program) = soundfonts::resolve(key).unwrap_or_else(|| panic!("missing {key}"));
                let raw = lg_synth::sampler::sf2_note_names(&path, bank, program).expect("sf2 names");
                if raw[note as usize].is_empty() {
                    "Empty".into()
                } else {
                    session_ui::dmd::clean_pad_name(&raw[note as usize])
                }
            } else {
                session_ui::dmd::gm_drum_name(note).to_string()
            };
            assert_eq!(
                session_ui::dmd::sound_family(&label),
                session_ui::dmd::sound_family(&sound),
                "{key} pad {note} labeled {label:?} but plays {sound:?}"
            );
        }
    }

    #[test]
    fn designer_pad_labels_match_every_kit_sound() {
        for kit in session_ui::session::KITS {
            if kit.id.starts_with("dmd:") {
                continue;
            }
            assert_pad_labels_match_kit(kit.id);
        }
        let fonts = soundfonts::kits();
        assert!(!fonts.is_empty(), "Soundfonts folder should be found");
        for kit in fonts {
            assert_pad_labels_match_kit(&kit.id);
        }
    }

    #[test]
    fn avl_tom_pads_are_not_labeled_as_the_wrong_drums() {
        for key in [
            "sf2:AVL Black Pearl.sf2:0:0",
            "sf2:AVL_Blonde_Bop.sf2:0:0",
            "sf2:AVL_Red_Zeppelin.sf2:0:0",
        ] {
            let names = kit_pad_names(key);
            for note in [41u8, 43, 45, 47] {
                let name = &names[(note - 36) as usize];
                assert_eq!(session_ui::dmd::sound_family(name), "tom", "{key} pad {note} {name}");
            }
            for note in [48u8, 50] {
                let name = &names[(note - 36) as usize];
                let family = session_ui::dmd::sound_family(name);
                assert_ne!(family, "tom", "{key} pad {note} still labeled as a tom ({name})");
                assert!(family == "hat" || family == "cymbal", "{key} pad {note} {name} family {family}");
            }
        }
        let holiday = kit_pad_names("sf2:AVL Buskmans_Holiday.sf2:0:0");
        assert_eq!(session_ui::dmd::sound_family(&holiday[5]), "conga", "{}", holiday[5]);
        let standard = kit_pad_names("sf2:Standard.sf2:120:0");
        assert_eq!(session_ui::dmd::sound_family(&standard[12]), "tom", "{}", standard[12]);
        let muldjord = soundfonts::kits().into_iter().find(|k| k.file == "muljord.sf2").expect("muljord");
        let names = kit_pad_names(&muldjord.id);
        assert_eq!(session_ui::dmd::sound_family(&names[12]), "tom", "{}", names[12]);
    }

    #[test]
    fn avl_designer_tom_and_hat_pads_are_audible() {
        let pads = render_kit_pads("sf2:AVL Black Pearl.sf2:0:0", 48000.0).expect("avl pads");
        assert_eq!(session_ui::dmd::sound_family(&pads[5].name), "tom", "{}", pads[5].name);
        assert_eq!(session_ui::dmd::sound_family(&pads[12].name), "hat", "{}", pads[12].name);
        for i in [5usize, 12, 14] {
            let peak = pads[i].audio.channels.iter().flatten().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(peak > 0.01, "AVL pad {} peak {peak} name {}", 36 + i, pads[i].name);
        }
    }
}
