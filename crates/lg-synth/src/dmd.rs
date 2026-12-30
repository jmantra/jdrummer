//! Drum Machine Designer stand-in: 48 pads (C1–B4), each with its own sound — a synthesized drum
//! (any kit, any source note, its own tune/level/pan/decay/choke) or a sample the user drops on it
//! (Quick-Sampler style one-shot) — summed into one stereo out with a shared room.
//! The default layout follows Logic's "Drum Synth Kit" pad page (session-players/KIT-NOTES).

use std::sync::OnceLock;

use crate::drums::{Pad, StudioDrumKit};
use crate::dsp::{CHUNK, Room};
use crate::quick::QuickSampler;
use lg_dsp::{Instrument, Param, Plugin, Unit};

pub const FIRST_PAD: u8 = 36;
pub const PADS: usize = 48;
pub const STYLES: &[&str] = &[
    "Drum Synth Kit",
    "Analog 808",
    "Analog 909",
    "Acoustic",
    "Electronic Pop",
    "Empty Kit",
];
/// The style with no sounds on any pad (Logic's "Empty Kit").
pub const EMPTY_STYLE: u8 = 5;
/// A pad's kit choices: the drum kits, then None (an empty pad: silent until a sample is put on it).
pub const PAD_KITS: &[&str] = &[
    "Studio Kit",
    "Vintage Kit",
    "Heavy Kit",
    "Brush Kit",
    "Analog 808",
    "Analog 909",
    "Electronic Pop",
    "None",
];
/// The pad kit value of an empty pad.
pub const NO_KIT: u8 = 7;
/// The kit-wide voicing knobs (the drum kit's Punch, Hi-Hat Tone, Snare Wires, Stereo Width).
pub const PUNCH: u32 = 3;
pub const HAT_TONE: u32 = 4;
pub const WIRES: u32 = 5;
pub const WIDTH: u32 = 6;
/// DMD knob → the drum kit's parameter id.
const FORWARD: [(u32, u32); 4] = [(PUNCH, 23), (HAT_TONE, 13), (WIRES, 8), (WIDTH, 21)];
const FIELDS: [&str; 8] = [
    "Kit",
    "Source Note",
    "Tune",
    "Level",
    "Pan",
    "Decay",
    "Choke Group",
    "Input Note",
];
/// The pad field holding the pad's input note (the note that plays it; its own by default).
/// Several pads can share one input note: they sound together (a layered kit piece).
pub const INPUT_FIELD: usize = 7;

/// Pad parameter id: 100 + pad × 10 + field.
pub fn pad_param(pad: usize, field: usize) -> u32 {
    (100 + pad * 10 + field) as u32
}

fn params() -> &'static [Param] {
    static P: OnceLock<Vec<Param>> = OnceLock::new();
    P.get_or_init(|| {
        let mut v = vec![
            Param::new(0, "Volume", -40.0, 12.0, 0.0, Unit::Db),
            Param::new(1, "Room", 0.0, 1.0, 0.15, Unit::Ratio),
            Param::menu(2, "Kit Style", STYLES, 0.0),
            Param::new(PUNCH, "Punch", 0.0, 1.0, 0.3, Unit::Ratio),
            Param::new(HAT_TONE, "Hi-Hat Tone", -1.0, 1.0, 0.0, Unit::Ratio),
            Param::new(WIRES, "Snare Wires", 0.0, 2.0, 1.0, Unit::Ratio),
            Param::new(WIDTH, "Stereo Width", 0.0, 1.0, 0.6, Unit::Ratio),
        ];
        let layout = default_layout(0);
        for k in 0..PADS {
            let note = FIRST_PAD as usize + k;
            let p = layout[note];
            for (f, name) in FIELDS.iter().enumerate() {
                let label: &'static str =
                    Box::leak(format!("Pad {} {}", note_name(note as u8), name).into_boxed_str());
                let id = pad_param(k, f);
                v.push(match f {
                    0 => Param::menu(id, label, PAD_KITS, p.kit as f32),
                    1 => Param::new(
                        id,
                        label,
                        0.0,
                        127.0,
                        if p.src == 0 {
                            note as f32
                        } else {
                            p.src as f32
                        },
                        Unit::None,
                    ),
                    2 => Param::new(id, label, -24.0, 24.0, p.tune, Unit::Semitones),
                    3 => Param::new(
                        id,
                        label,
                        -40.0,
                        12.0,
                        lg_dsp::gain_to_db(p.gain).max(-40.0),
                        Unit::Db,
                    ),
                    4 => Param::new(id, label, -1.0, 1.0, p.pan, Unit::Pan),
                    5 => Param::new(id, label, 0.1, 4.0, p.decay, Unit::Ratio),
                    6 => Param::new(id, label, 0.0, 8.0, p.choke as f32, Unit::None),
                    _ => Param::new(id, label, 0.0, 127.0, note as f32, Unit::None),
                });
            }
        }
        v
    })
}

fn note_name(n: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    // Logic naming: middle C (60) = C3
    format!("{}{}", N[n as usize % 12], n as i32 / 12 - 2)
}

/// The pads of a style. Style 0 = Logic's default "Drum Synth Kit" page layout.
pub fn default_layout(style: u8) -> [Pad; 128] {
    let mut p = [Pad::default(); 128];
    let kit = match style {
        1 => 4,
        2 => 5,
        3 => 0,
        EMPTY_STYLE => NO_KIT,
        _ => 6,
    };
    for (n, pad) in p.iter_mut().enumerate() {
        pad.kit = kit;
        pad.src = n as u8;
        if (42..=46).contains(&n) && n % 2 == 0 {
            pad.choke = 1;
        }
    }
    if style == 0 {
        // (note, kit, source note, tune) — sound names from the Drum Synth Kit page
        let map: &[(u8, u8, u8, f32)] = &[
            (36, 6, 36, 0.0),  // Kick 2
            (37, 6, 37, 0.0),  // Rim 1
            (38, 5, 38, 0.0),  // Snare 1
            (39, 6, 39, 0.0),  // Clap 1
            (40, 6, 38, 2.0),  // Snare 2
            (41, 6, 41, 0.0),  // Tom Low
            (42, 6, 42, 0.0),  // Hi-Hat 1
            (43, 6, 45, 0.0),  // Tom Mid
            (44, 6, 44, 0.0),  // Hi-Hat 2
            (45, 6, 48, 0.0),  // Tom High
            (46, 6, 46, 0.0),  // Hi-Hat 3
            (47, 4, 36, -3.0), // Kick Sub 1
            (48, 5, 36, 0.0),  // Kick 1
            (49, 6, 49, 0.0),  // Crash
            (50, 4, 37, 2.0),  // Rim 2
            (51, 6, 51, 0.0),  // Ride
            (52, 4, 40, 0.0),  // Snare 3
            (53, 4, 75, 0.0),  // Clave
            (54, 4, 42, 1.0),  // Hi-Hat 4
            (55, 5, 53, 5.0),  // Metal Hit
            (56, 5, 39, -2.0), // Clap 2
            (57, 4, 56, 0.0),  // Cowbell
            (58, 5, 56, -5.0), // Warped Cowbell
            (59, 4, 36, -6.0), // Kick Sub 2
            (60, 0, 36, 0.0),  // Kick 3
            (61, 6, 64, -5.0), // Deep Perc
            (62, 6, 82, 0.0),  // Shaker
        ];
        for &(n, k, src, t) in map {
            p[n as usize] = Pad {
                kit: k,
                src,
                tune: t,
                ..p[n as usize]
            };
        }
        p[54].choke = 1;
    }
    p
}

pub struct DrumMachineDesigner {
    params: crate::poly::Params,
    drums: StudioDrumKit,
    /// A pad with a sample plays it through its own Quick Sampler (One Shot by default).
    quick: Vec<Option<Box<QuickSampler>>>,
    /// Pad Mute / Solo (by note).
    pub muted: [bool; 128],
    pub soloed: [bool; 128],
    rate: f32,
    /// The editor's revision the pads came from.
    pub doc_rev: u64,
    /// Each note's kit (NO_KIT: an empty pad).
    pad_kits: [u8; 128],
    /// Each pad's input note (by the pad's own note).
    inputs: [u8; 128],
    /// Room for the sample pads, matching the drum kit's Room knob.
    room: Room,
    /// Scratch multi-out buffers for pad samples, so fan-out does not allocate while rendering.
    fan_groups: Vec<(Vec<f32>, Vec<f32>)>,
}

impl DrumMachineDesigner {
    pub fn new(rate: f32) -> DrumMachineDesigner {
        let mut d = DrumMachineDesigner {
            params: crate::poly::Params::new(params()),
            drums: StudioDrumKit::new(rate),
            quick: (0..128).map(|_| None).collect(),
            muted: [false; 128],
            soloed: [false; 128],
            rate,
            doc_rev: 0,
            pad_kits: [0; 128],
            inputs: std::array::from_fn(|n| n as u8),
            room: Room::new(rate, 0.45),
            fan_groups: (0..crate::multiout::OUTPUT_COUNT).map(|_| (Vec::new(), Vec::new())).collect(),
        };
        d.apply();
        d
    }
    pub fn with_style(rate: f32, style: u8) -> DrumMachineDesigner {
        let mut d = DrumMachineDesigner::new(rate);
        d.set(2, style as f32);
        d
    }
    fn apply(&mut self) {
        let mut pads = [Pad::default(); 128];
        for k in 0..PADS {
            let note = FIRST_PAD as usize + k;
            let g = |f| self.params.get(pad_param(k, f));
            pads[note] = Pad {
                kit: g(0).round() as u8,
                src: g(1).round() as u8,
                tune: g(2),
                gain: lg_dsp::db_to_gain(g(3)),
                pan: g(4),
                decay: g(5),
                choke: g(6).round() as u8,
            };
        }
        // notes outside the 48 pads play the style's GM sound
        let style = default_layout(self.params.get(2).round() as u8);
        for n in 0..128 {
            if !(FIRST_PAD as usize..FIRST_PAD as usize + PADS).contains(&n) {
                pads[n] = style[n];
            }
        }
        for k in 0..PADS {
            self.inputs[FIRST_PAD as usize + k] = self.params.get(pad_param(k, INPUT_FIELD)).round().clamp(0.0, 127.0) as u8;
        }
        for n in 0..128 {
            self.pad_kits[n] = pads[n].kit;
            if pads[n].kit >= NO_KIT {
                // (an empty pad: nothing to build; the drum kit never sees it)
                pads[n].kit = 0;
                pads[n].gain = 0.0;
            }
        }
        self.drums.set_pads(&pads);
        self.drums.set(1, self.params.get(0));
        self.drums.set(18, self.params.get(1));
        self.drums.set(20, 0.4);
        for (k, d) in FORWARD {
            self.drums.set(d, self.params.get(k));
        }
    }
    /// Puts a sample on a pad: its own Quick Sampler, One Shot, at the pad's key.
    pub fn set_pad_sample(&mut self, note: u8, audio: &crate::wav::Audio) {
        let mut q = QuickSampler::new(self.rate);
        q.set_audio(audio.clone());
        q.set(0, 1.0);
        q.set(1, note as f32);
        q.set(15, 0.0);
        self.quick[note as usize & 127] = Some(Box::new(q));
    }
    /// A pad's Quick Sampler as it is set up (the pad editor).
    pub fn set_pad_quick(&mut self, note: u8, q: QuickSampler) {
        self.quick[note as usize & 127] = Some(Box::new(q));
    }
    pub fn pad_quick(&self, note: u8) -> Option<&QuickSampler> {
        self.quick.get(note as usize)?.as_deref()
    }
    pub fn pad_quick_mut(&mut self, note: u8) -> Option<&mut QuickSampler> {
        self.quick.get_mut(note as usize)?.as_deref_mut()
    }
    pub fn clear_pad_sample(&mut self, note: u8) {
        self.quick[note as usize & 127] = None;
    }
    /// Is the pad empty (no sound and no sample: Logic's empty pad)?
    pub fn pad_empty(&self, note: u8) -> bool {
        self.pad_kits[note as usize & 127] >= NO_KIT && self.pad_quick(note).is_none()
    }
    /// The pad's choke (exclusive) group.
    pub fn pad_choke(&self, note: u8) -> u8 {
        let k = note as usize;
        if (FIRST_PAD as usize..FIRST_PAD as usize + PADS).contains(&k) { self.params.get(pad_param(k - FIRST_PAD as usize, 6)).round() as u8 } else { 0 }
    }
    /// Resample Pad: the pad's sound now (its drum or sample with its tuning), rendered into a
    /// sample that the pad then plays.
    pub fn resample_pad(&mut self, note: u8) -> crate::wav::Audio {
        let a = self.render_pad(note);
        self.set_pad_sample(note, &a);
        a
    }
    /// The pad's input note (the note that plays it).
    pub fn input_note(&self, note: u8) -> u8 {
        self.inputs[note as usize & 127]
    }
    /// The pads a played note sounds: every pad whose input note it is; a note outside the pads
    /// plays the style's sound for it.
    pub fn pads_for(&self, p: u8) -> Vec<u8> {
        if !(FIRST_PAD..FIRST_PAD + PADS as u8).contains(&p) && !self.inputs[FIRST_PAD as usize..FIRST_PAD as usize + PADS].contains(&p) {
            return vec![p];
        }
        (FIRST_PAD..FIRST_PAD + PADS as u8).filter(|&n| self.inputs[n as usize] == p).collect()
    }
    /// The pad's sound rendered (its input note played, so pads sharing that input note are
    /// mixed into it, as Logic's Resample Pad does).
    pub fn render_pad(&mut self, note: u8) -> crate::wav::Audio {
        let rate = self.rate;
        let mut tmp = DrumMachineDesigner::new(rate);
        for p in params() {
            tmp.params.set(p.id, self.params.get(p.id));
        }
        tmp.apply();
        let input = self.input_note(note);
        for n in self.pads_for(input) {
            if let Some(q) = self.pad_quick(n) {
                tmp.quick[n as usize] = Some(Box::new(q.duplicate()));
            }
        }
        tmp.note_on(input, 127);
        let mut l = Vec::new();
        let mut r = Vec::new();
        let block = 256;
        let (mut bl, mut br) = (vec![0.0f32; block], vec![0.0f32; block]);
        let mut quiet = 0;
        for i in 0..(rate as usize * 8 / block) {
            bl.fill(0.0);
            br.fill(0.0);
            tmp.render(&mut bl, &mut br);
            if i == (rate as usize / 10) / block {
                tmp.note_off(input);
            }
            let pk = bl.iter().chain(br.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
            l.extend_from_slice(&bl);
            r.extend_from_slice(&br);
            quiet = if pk < 1e-4 { quiet + 1 } else { 0 };
            if quiet * block > rate as usize / 10 && i > 4 {
                break;
            }
        }
        crate::wav::Audio { rate: rate as u32, channels: vec![l, r], ..Default::default() }
    }
    fn audible(&self, p: u8) -> bool {
        let k = p as usize & 127;
        !self.muted[k] && (!self.soloed.iter().any(|s| *s) || self.soloed[k])
    }
}

impl Plugin for DrumMachineDesigner {
    fn params(&self) -> &[Param] {
        params()
    }
    fn get(&self, id: u32) -> f32 {
        self.params.get(id)
    }
    fn set(&mut self, id: u32, v: f32) {
        if self.params.set(id, v) {
            if id == 2 {
                // a style re-lays every pad
                let layout = default_layout(v.round() as u8);
                for k in 0..PADS {
                    let note = FIRST_PAD as usize + k;
                    let p = layout[note];
                    self.params.set(pad_param(k, 0), p.kit as f32);
                    self.params.set(
                        pad_param(k, 1),
                        if p.src == 0 {
                            note as f32
                        } else {
                            p.src as f32
                        },
                    );
                    self.params.set(pad_param(k, 2), p.tune);
                    self.params.set(pad_param(k, 3), 0.0);
                    self.params.set(pad_param(k, 4), 0.0);
                    self.params.set(pad_param(k, 5), 1.0);
                    self.params.set(pad_param(k, 6), p.choke as f32);
                }
            }
            self.apply();
        }
    }
    fn reset(&mut self) {
        self.drums.reset();
        for q in self.quick.iter_mut().flatten() {
            q.reset();
        }
        self.room.reset();
        self.apply();
    }
    fn tail(&self) -> f32 {
        3.0
    }
}

impl Instrument for DrumMachineDesigner {
    fn note_on(&mut self, p: u8, v: u8) {
        if v == 0 {
            return self.note_off(p);
        }
        for n in self.pads_for(p) {
            self.pad_on(n, v);
        }
    }
    fn note_off(&mut self, p: u8) {
        for n in self.pads_for(p) {
            if let Some(q) = self.quick[n as usize & 127].as_mut() {
                q.note_off(n)
            }
        }
    }
    fn controller(&mut self, cc: u8, v: u8) {
        self.drums.controller(cc, v);
        for q in self.quick.iter_mut().flatten() {
            q.controller(cc, v);
        }
    }
    // (MPE: each pad's voice on its member channel, in the kit and the Quick Sampler pads)
    fn note_on_ch(&mut self, ch: u8, p: u8, v: u8) {
        if v == 0 {
            return self.note_off_ch(ch, p);
        }
        for n in self.pads_for(p) {
            self.pad_on_ch(n, v, Some(ch));
        }
    }
    fn note_off_ch(&mut self, ch: u8, p: u8) {
        for n in self.pads_for(p) {
            // (the kit's pads ring on, as without MPE)
            if let Some(q) = self.quick[n as usize & 127].as_mut() {
                q.note_off_ch(ch, n);
            }
        }
    }
    fn pitch_bend_ch(&mut self, ch: u8, value: i16) {
        self.drums.pitch_bend_ch(ch, value);
        for q in self.quick.iter_mut().flatten() {
            q.pitch_bend_ch(ch, value);
        }
    }
    fn pressure_ch(&mut self, ch: u8, value: u8) {
        self.drums.pressure_ch(ch, value);
        for q in self.quick.iter_mut().flatten() {
            q.pressure_ch(ch, value);
        }
    }
    fn controller_ch(&mut self, ch: u8, cc: u8, value: u8) {
        self.drums.controller_ch(ch, cc, value);
        for q in self.quick.iter_mut().flatten() {
            q.controller_ch(ch, cc, value);
        }
    }
    fn release_velocity_ch(&mut self, ch: u8, p: u8, value: u8) {
        for n in self.pads_for(p) {
            if let Some(q) = self.quick[n as usize & 127].as_mut() {
                q.release_velocity_ch(ch, n, value);
            }
        }
    }
    fn mpe_zones(&mut self, z: lg_dsp::mpe::Zones) {
        self.drums.mpe_zones(z);
        for q in self.quick.iter_mut().flatten() {
            crate::poly::inner_mpe(&mut **q, z);
        }
    }
    fn takes_mpe(&self) -> bool {
        true
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let _ = self.rate;
        self.drums.render(l, r);
        let n = l.len().min(r.len());
        let vol = lg_dsp::db_to_gain(self.params.get(0));
        let room = self.params.get(1);
        let mut pos = 0;
        while pos < n {
            let m = (n - pos).min(CHUNK);
            let mut sl = [0.0f32; CHUNK];
            let mut sr = [0.0f32; CHUNK];
            for q in self.quick.iter_mut().flatten() {
                q.render(&mut sl[..m], &mut sr[..m]);
            }
            if room > 0.0 {
                self.room.process(&mut sl[..m], &mut sr[..m], room);
            }
            for i in 0..m {
                l[pos + i] += sl[i] * vol;
                r[pos + i] += sr[i] * vol;
            }
            pos += m;
        }
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

impl DrumMachineDesigner {
    /// Main keeps the full mix. Each pad fans out by the note that pad plays.
    pub fn render_fanout(&mut self, l: &mut [f32], r: &mut [f32], groups: &mut [(Vec<f32>, Vec<f32>)]) {
        self.drums.render_fanout(l, r, groups);
        let n = l.len().min(r.len());
        let vol = lg_dsp::db_to_gain(self.params.get(0));
        let room = self.params.get(1);
        if self.fan_groups.len() != groups.len() {
            self.fan_groups = (0..groups.len()).map(|_| (Vec::new(), Vec::new())).collect();
        }
        for (a, b) in &mut self.fan_groups {
            a.resize(n, 0.0);
            b.resize(n, 0.0);
            a[..n].fill(0.0);
            b[..n].fill(0.0);
        }
        let mut fan_groups = std::mem::take(&mut self.fan_groups);
        let mut pos = 0;
        while pos < n {
            let m = (n - pos).min(CHUNK);
            let mut sl = [0.0f32; CHUNK];
            let mut sr = [0.0f32; CHUNK];
            for q in self.quick.iter_mut().flatten() {
                let mut ql = [0.0f32; CHUNK];
                let mut qr = [0.0f32; CHUNK];
                q.render_fanout(&mut ql[..m], &mut qr[..m], &mut fan_groups);
                for i in 0..m {
                    sl[i] += ql[i];
                    sr[i] += qr[i];
                }
            }
            if room > 0.0 {
                self.room.process(&mut sl[..m], &mut sr[..m], room);
            }
            for i in 0..m {
                l[pos + i] += sl[i] * vol;
                r[pos + i] += sr[i] * vol;
            }
            pos += m;
        }
        for (dst, src) in groups.iter_mut().zip(fan_groups.iter()) {
            for i in 0..n.min(dst.0.len()).min(src.0.len()) {
                dst.0[i] += src.0[i] * vol;
            }
            for i in 0..n.min(dst.1.len()).min(src.1.len()) {
                dst.1[i] += src.1[i] * vol;
            }
        }
        self.fan_groups = fan_groups;
    }

    /// One pad sounds (by its own note).
    fn pad_on(&mut self, p: u8, v: u8) {
        self.pad_on_ch(p, v, None)
    }
    /// A pad on MIDI channel `ch` (MPE: its member channel; None: none given).
    fn pad_on_ch(&mut self, p: u8, v: u8, ch: Option<u8>) {
        if !self.audible(p) || self.pad_empty(p) {
            return;
        }
        // an exclusive group: this pad stops the others in it (samples and drums alike)
        let g = self.pad_choke(p);
        if g != 0 {
            for n in 0..128u8 {
                if n != p && self.pad_choke(n) == g {
                    if let Some(q) = self.quick[n as usize].as_mut() {
                        q.choke();
                    }
                }
            }
            self.drums.choke_group(g, p);
        }
        match (self.quick[p as usize & 127].as_mut(), ch) {
            (Some(q), Some(c)) => q.note_on_ch(c, p, v),
            (Some(q), None) => q.note_on(p, v),
            (None, _) if self.pad_kits[p as usize & 127] >= NO_KIT => {}
            (None, Some(c)) => self.drums.note_on_ch(c, p, v),
            (None, None) => self.drums.note_on(p, v),
        }
    }
}
