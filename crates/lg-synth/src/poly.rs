//! Voice management shared by the instruments: polyphony with voice stealing, sustain pedal,
//! pitch bend, mod wheel and the usual MIDI controllers.

use crate::dsp::semis;

/// Live controller state every voice can read.
#[derive(Clone, Copy, Debug)]
pub struct Ctl {
    pub rate: f32,
    /// Current pitch bend in semitones (already scaled by the instrument's bend range).
    pub bend: f32,
    /// Frequency multiplier for `bend`.
    pub bend_ratio: f32,
    /// Mod wheel 0..1.
    pub mod_wheel: f32,
    /// Channel aftertouch 0..1.
    pub aftertouch: f32,
    /// CC74 brightness 0..1 (0.5 = neutral).
    pub brightness: f32,
    pub sustain: bool,
    /// The note's own MPE pitch bend in semitones (included in `bend`), for voices that take
    /// only per-note bends (drums).
    pub note_bend: f32,
}

impl Ctl {
    pub fn new(rate: f32) -> Ctl {
        Ctl {
            rate,
            bend: 0.0,
            bend_ratio: 1.0,
            mod_wheel: 0.0,
            aftertouch: 0.0,
            brightness: 0.5,
            sustain: false,
            note_bend: 0.0,
        }
    }
}

/// One sounding note. `S` is the instrument's shared (derived) settings.
pub trait Voice<S>: Send {
    fn start(&mut self, note: u8, velocity: u8, shared: &S, ctl: &Ctl);
    /// Key released (after the sustain pedal is taken into account).
    fn release(&mut self, shared: &S, ctl: &Ctl);
    /// Fade out quickly (stolen); the voice must go idle within a few milliseconds.
    fn kill(&mut self, rate: f32);
    /// Adds the voice into `l`/`r`.
    fn render(&mut self, l: &mut [f32], r: &mut [f32], shared: &S, ctl: &Ctl);
    fn active(&self) -> bool;
    /// Rough current loudness, to pick which voice to steal.
    fn level(&self) -> f32;
    /// Called when the sustain pedal state changes while the key is still down (pianos use it).
    fn pedal(&mut self, _down: bool, _shared: &S, _ctl: &Ctl) {}
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    note: u8,
    /// The MIDI channel the note came in on (NO_CH: none given).
    chan: u8,
    /// Lift (release velocity): the extra fade per sample after the key went up (0: none) and
    /// its running gain.
    lift: f32,
    lift_gain: f32,
    /// Slide's tilt state (slide_tilt instruments).
    fx: NoteFx,
    held: bool,
    sustained: bool,
    released: bool,
    killed: bool,
    age: u64,
}

/// Poly::priority: none chosen (the instrument's own stealing).
pub const NO_PRIORITY: u8 = 255;

/// Mpe::cur: no channel given with the note.
pub const NO_CH: u8 = 255;

/// One member channel's expression (MPE): what the note playing on it gets on top of the
/// instrument-wide controllers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChanExpr {
    /// Per-note pitch bend in semitones (glide).
    pub bend: f32,
    raw_bend: i16,
    /// Channel pressure 0..1 (press), once the channel sent one.
    pub pressure: Option<f32>,
    /// CC 74 0..1 (slide), once the channel sent one.
    pub timbre: Option<f32>,
}

/// Per-note expression for the voices (MPE spec): with a zone set up (RPN 6 from the input,
/// `mpe_zones`), each member channel's pitch bend, pressure and CC 74 reach only the voices
/// playing on that channel; the manager channel's messages stay instrument-wide.
#[derive(Clone, Debug)]
pub struct Mpe {
    pub zones: lg_dsp::mpe::Zones,
    /// The channel of the note being started or stopped (set by note_on_ch / note_off_ch).
    pub cur: u8,
    pub chans: [ChanExpr; 16],
    /// The instrument bends its voices itself (Logic's MIDI Mono Mode instruments): the voices
    /// take pressure and CC 74 from here, not the bend.
    pub own_bend: bool,
    /// The instrument has no aftertouch destination: a member channel's pressure raises its
    /// voice's level (up to +6 dB), so press always does something.
    pub press_gain: bool,
    /// The voices don't read `Ctl::brightness`: slide tilts each voice's output (NoteFx).
    pub slide_tilt: bool,
    rpn: lg_dsp::mpe::RpnParser,
    /// The release velocity handed over for the next note-off: (channel or NO_CH, pitch, velocity).
    pub lift: Option<(u8, u8, u8)>,
    sl: Vec<f32>,
    sr: Vec<f32>,
}

impl Default for Mpe {
    fn default() -> Self {
        Mpe { zones: Default::default(), cur: NO_CH, chans: [ChanExpr::default(); 16], own_bend: false, press_gain: true, slide_tilt: false, rpn: Default::default(), lift: None, sl: Vec::new(), sr: Vec::new() }
    }
}

impl Mpe {
    pub fn active(&self) -> bool {
        self.zones.any()
    }
    pub fn is_member(&self, ch: u8) -> bool {
        ch < 16 && self.zones.is_member(ch)
    }
    /// The zones changed (RPN 6 / RPN 0 from the host, or MIDI Mono Mode).
    pub fn set_zones(&mut self, z: lg_dsp::mpe::Zones) {
        self.zones = z;
        self.rebend();
    }
    fn rebend(&mut self) {
        for c in 0..16u8 {
            let e = &mut self.chans[c as usize];
            e.bend = self.zones.member_zone(c).map_or(0.0, |z| z.bend_semis(c, e.raw_bend));
        }
    }
    /// A pitch bend on `ch`: true when it was a member channel's (taken here).
    pub fn bend(&mut self, ch: u8, value: i16) -> bool {
        let Some(z) = (ch < 16).then(|| self.zones.member_zone(ch)).flatten() else { return false };
        let e = &mut self.chans[ch as usize];
        e.raw_bend = value;
        e.bend = z.bend_semis(ch, value);
        true
    }
    pub fn pressure(&mut self, ch: u8, value: u8) -> bool {
        if !self.is_member(ch) {
            return false;
        }
        self.chans[ch as usize].pressure = Some(value as f32 / 127.0);
        true
    }
    /// A controller on `ch`: RPN 6 / RPN 0 set the zones up (the message still goes on); a member
    /// channel's CC 74 is taken here (true).
    pub fn controller(&mut self, ch: u8, cc: u8, value: u8) -> bool {
        match self.rpn.controller(ch, cc, value) {
            Some(lg_dsp::mpe::Rpn::Mcm(n)) => {
                self.zones.configure(ch, n);
                self.rebend();
            }
            Some(lg_dsp::mpe::Rpn::BendRange(r)) if self.zones.zone_of(ch).is_some() => {
                self.zones.set_range(ch, r);
                self.rebend();
            }
            _ => {}
        }
        if cc == 74 && self.is_member(ch) {
            self.chans[ch as usize].timbre = Some(value as f32 / 127.0);
            return true;
        }
        false
    }
    /// Member channel `ch`'s expression (None: not a member channel of a zone).
    pub fn expr(&self, ch: u8) -> Option<ChanExpr> {
        self.is_member(ch).then(|| self.chans[ch as usize])
    }
    /// A member channel's per-note bend as a frequency ratio (1: none).
    pub fn bend_ratio(&self, ch: u8) -> f32 {
        self.expr(ch).map_or(1.0, |e| semis(e.bend))
    }
    /// A member channel's CC 74 (None: not a member channel, or it never sent one).
    pub fn timbre(&self, ch: u8) -> Option<f32> {
        self.expr(ch).and_then(|e| e.timbre)
    }
    /// A member channel's pressure as a level (press: 1 to 2, 1 without pressure).
    pub fn press_level(&self, ch: u8) -> f32 {
        self.expr(ch).and_then(|e| e.pressure).map_or(1.0, |p| 1.0 + p)
    }
    /// The controllers voice on channel `ch` plays with (None: the instrument-wide ones).
    pub fn voice_ctl(&self, ch: u8, ctl: &Ctl) -> Option<Ctl> {
        if !self.is_member(ch) {
            return None;
        }
        let e = &self.chans[ch as usize];
        let mut c = *ctl;
        if let Some(t) = e.timbre {
            c.brightness = t;
        }
        if e.bend != 0.0 && !self.own_bend {
            c.bend += e.bend;
            c.bend_ratio = semis(c.bend);
            c.note_bend = e.bend;
        }
        if let Some(p) = e.pressure {
            c.aftertouch = c.aftertouch.max(p);
        }
        Some(c)
    }
    /// The level a member channel's pressure gives its voice (press_gain).
    fn gain(&self, ch: u8) -> f32 {
        match self.chans.get(ch as usize).and_then(|e| e.pressure) {
            Some(p) if self.press_gain => 1.0 + p,
            _ => 1.0,
        }
    }
    /// Logic's MIDI Mono Mode as a zone (base channel 0 or 15, None: Off) for an instrument that
    /// bends its voices itself.
    pub fn follow_mono(&mut self, base: Option<u8>, range: f32) {
        self.own_bend = true;
        let mut z = lg_dsp::mpe::Zones::default();
        match base {
            Some(15) => z.upper = Some(lg_dsp::mpe::Zone::mono_mode(15, range)),
            Some(_) => z.lower = Some(lg_dsp::mpe::Zone::mono_mode(0, range)),
            None => {}
        }
        if z != self.zones {
            self.zones = z;
        }
    }
    /// The release velocity handed over for key `pitch`, taken (lift).
    pub fn take_lift(&mut self, pitch: u8) -> Option<u8> {
        match self.lift.take() {
            Some((_, p, v)) if p == pitch => Some(v),
            _ => None,
        }
    }
    /// Forget the channels' expression (reset, all notes off).
    pub fn clear(&mut self) {
        self.chans = [ChanExpr::default(); 16];
    }
}

/// For instruments with Logic's MIDI Mono Mode (they bend each channel's voices themselves):
/// a member channel's pressure and CC 74 shape only its own voices instead of all of them.
#[macro_export]
macro_rules! mpe_native_methods {
    ($poly:ident) => {
        fn pressure_ch(&mut self, ch: u8, value: u8) {
            if !self.$poly.mpe.pressure(ch, value) {
                self.pressure(value)
            }
        }
        fn controller_ch(&mut self, ch: u8, cc: u8, value: u8) {
            if !(cc == 74 && self.$poly.mpe.controller(ch, cc, value)) {
                self.controller(cc, value)
            }
        }
        fn note_off_ch(&mut self, ch: u8, pitch: u8) {
            self.$poly.mpe.cur = ch;
            self.note_off(pitch);
            self.$poly.mpe.cur = $crate::poly::NO_CH;
        }
    };
}

/// MPE for an instrument inside another (Drum Machine Designer's pads, the studio instruments'
/// parts): one that takes zones gets them; one with Logic's MIDI Mono Mode gets it switched to
/// the zone's base channel and bend range.
pub fn inner_mpe(ins: &mut dyn lg_dsp::Instrument, z: lg_dsp::mpe::Zones) {
    if ins.takes_mpe() {
        return ins.mpe_zones(z);
    }
    let ps = ins.params();
    let mode = ps.iter().find(|p| p.name == "MIDI Mono Mode (MPE)").or_else(|| ps.iter().find(|p| p.name == "MIDI Mono Mode")).map(|p| p.id);
    let range = ps.iter().find(|p| p.name.contains("Mono Mode Bend Range")).map(|p| p.id);
    if let Some(id) = mode {
        let (v, r) = match (z.lower, z.upper) {
            (Some(l), _) => (1.0, l.member_range),
            (None, Some(u)) => (2.0, u.member_range),
            _ => (0.0, 48.0),
        };
        ins.set(id, v);
        if let Some(rid) = range {
            ins.set(rid, r);
        }
    }
}

/// The MPE methods of an instrument with its own voices and an `Mpe` table (the field named):
/// each voice takes `mpe.cur` as its channel at note-on and reads its expression from the table.
#[macro_export]
macro_rules! mpe_table_methods {
    ($m:ident) => {
        fn note_on_ch(&mut self, ch: u8, pitch: u8, velocity: u8) {
            self.$m.cur = ch;
            self.note_on(pitch, velocity);
            self.$m.cur = $crate::poly::NO_CH;
        }
        $crate::mpe_expr_methods!($m);
    };
}

/// `mpe_table_methods` without note_on_ch (instruments that already take the channel).
#[macro_export]
macro_rules! mpe_expr_methods {
    ($m:ident) => {
        fn pitch_bend_ch(&mut self, ch: u8, value: i16) {
            if !self.$m.bend(ch, value) {
                self.pitch_bend(value)
            }
        }
        fn pressure_ch(&mut self, ch: u8, value: u8) {
            if !self.$m.pressure(ch, value) {
                self.pressure(value)
            }
        }
        fn controller_ch(&mut self, ch: u8, cc: u8, value: u8) {
            if !self.$m.controller(ch, cc, value) {
                self.controller(cc, value)
            }
        }
        fn mpe_zones(&mut self, zones: lg_dsp::mpe::Zones) {
            self.$m.set_zones(zones)
        }
        fn takes_mpe(&self) -> bool {
            true
        }
        fn release_velocity(&mut self, pitch: u8, velocity: u8) {
            self.$m.lift = Some(($crate::poly::NO_CH, pitch, velocity));
        }
        fn release_velocity_ch(&mut self, ch: u8, pitch: u8, velocity: u8) {
            self.$m.lift = Some((ch, pitch, velocity));
        }
    };
}

/// A note's own slide and lift, after its voice (instruments with no per-voice brightness or
/// release of their own to reach): slide (CC 74) tilts the voice's tone, darker below 64 (a
/// low-pass down to about 140 Hz at 0) and brighter above (a high shelf over 2 kHz, up to about
/// +8 dB at 127), untouched at 64 and when the channel never sent CC 74; lift fades the voice
/// out sooner after its key-up (`lift_coef`).
#[derive(Clone, Copy, Debug)]
pub struct NoteFx {
    z: [f32; 2],
    /// Lift: the extra fade per sample (0: none) and its running gain.
    pub lift: f32,
    pub lift_gain: f32,
}

impl Default for NoteFx {
    fn default() -> Self {
        NoteFx { z: [0.0; 2], lift: 0.0, lift_gain: 1.0 }
    }
}

impl NoteFx {
    /// A fresh note.
    pub fn start(&mut self) {
        *self = NoteFx::default();
    }
    /// The key went up with release velocity `vel` (None: none sent).
    pub fn release(&mut self, vel: Option<u8>, rate: f32) {
        self.lift = vel.map_or(0.0, |v| lift_coef(v, rate));
    }
    /// The faded-out voice is done.
    pub fn gone(&self) -> bool {
        self.lift > 0.0 && self.lift_gain < 1e-5
    }
    /// Nothing to do this block (bit-identical output).
    pub fn idle(&self, timbre: Option<f32>) -> bool {
        timbre.is_none() && self.lift == 0.0
    }
    /// One sample of one side (`k` 0 left, 1 right; call `step` once per frame after both).
    #[inline]
    pub fn run(&mut self, x: f32, k: usize, timbre: Option<f32>, rate: f32) -> f32 {
        let y = match timbre {
            Some(t) if (t - 0.5).abs() > 1e-3 => {
                let d = t - 0.5;
                let fc = if d < 0.0 { 18_000.0 * 2f32.powf(d * 14.0) } else { 2_000.0 };
                let a = 1.0 - (-std::f32::consts::TAU * fc / rate.max(1.0)).exp();
                self.z[k] += a * (x - self.z[k]);
                if d < 0.0 { self.z[k] } else { x + d * 3.0 * (x - self.z[k]) }
            }
            _ => x,
        };
        y * self.lift_gain
    }
    /// After both sides of a frame: the lift fade moves on.
    #[inline]
    pub fn step(&mut self) {
        if self.lift > 0.0 {
            self.lift_gain *= self.lift;
        }
    }
    /// A whole block of the voice's own output, in place.
    pub fn block(&mut self, l: &mut [f32], r: &mut [f32], timbre: Option<f32>, rate: f32) {
        if self.idle(timbre) {
            return;
        }
        for i in 0..l.len().min(r.len()) {
            l[i] = self.run(l[i], 0, timbre, rate);
            r[i] = self.run(r[i], 1, timbre, rate);
            self.step();
        }
    }
}

/// Lift: a key released with a release velocity above 64 (a fast lift) fades out sooner, the
/// release cut to about 3 s at 65 down to 50 ms at 127, on top of the instrument's own release
/// (64 and below, or no release velocity: the release as it is).
pub fn lift_coef(vel: u8, rate: f32) -> f32 {
    if vel <= 64 {
        return 0.0;
    }
    let x = (127 - vel.min(127)) as f32 / 63.0;
    let t60 = 0.05 + 3.0 * x * x;
    (-6.9 / (t60 * rate.max(1.0))).exp()
}

/// Release velocity (lift) for instruments whose voices are a `Poly`: it shortens the voice's
/// release (`lift_coef`).
#[macro_export]
macro_rules! lift_methods {
    ($poly:ident) => {
        fn release_velocity(&mut self, pitch: u8, velocity: u8) {
            self.$poly.mpe.lift = Some(($crate::poly::NO_CH, pitch, velocity));
        }
        fn release_velocity_ch(&mut self, ch: u8, pitch: u8, velocity: u8) {
            self.$poly.mpe.lift = Some((ch, pitch, velocity));
        }
    };
}

/// The MPE methods of an instrument whose voices are a `Poly` (the field named): each note
/// keeps the channel it came in on; member channels' bend, pressure and CC 74 shape only their
/// own voice (lg_dsp::mpe), every other message goes to the instrument as before.
#[macro_export]
macro_rules! mpe_methods {
    ($poly:ident) => {
        fn note_on_ch(&mut self, ch: u8, pitch: u8, velocity: u8) {
            self.$poly.mpe.cur = ch;
            self.note_on(pitch, velocity);
            self.$poly.mpe.cur = $crate::poly::NO_CH;
        }
        fn note_off_ch(&mut self, ch: u8, pitch: u8) {
            self.$poly.mpe.cur = ch;
            self.note_off(pitch);
            self.$poly.mpe.cur = $crate::poly::NO_CH;
        }
        fn pitch_bend_ch(&mut self, ch: u8, value: i16) {
            if !self.$poly.mpe.bend(ch, value) {
                self.pitch_bend(value)
            }
        }
        fn pressure_ch(&mut self, ch: u8, value: u8) {
            if !self.$poly.mpe.pressure(ch, value) {
                self.pressure(value)
            }
        }
        fn controller_ch(&mut self, ch: u8, cc: u8, value: u8) {
            if !self.$poly.mpe.controller(ch, cc, value) {
                self.controller(cc, value)
            }
        }
        fn mpe_zones(&mut self, zones: lg_dsp::mpe::Zones) {
            self.$poly.mpe.set_zones(zones)
        }
        fn takes_mpe(&self) -> bool {
            true
        }
    };
}

/// A fixed pool of voices (allocated once). `max` voices may sound; the pool holds extra slots
/// so a stolen voice can fade out while its replacement starts.
pub struct Poly<V> {
    pub voices: Vec<V>,
    slots: Vec<Slot>,
    pub max: usize,
    counter: u64,
    /// When true a new note on a key that is still sounding fades the old voice out.
    pub retrigger_kills: bool,
    /// The next note-ons add voices to the key (layers, unison) instead of replacing it.
    pub stacking: bool,
    /// Which notes to keep when the polyphony is exceeded: 0 Newest (steal the oldest),
    /// 1 Oldest (drop the new note), 2 Lowest, 3 Highest (0 is the default); NO_PRIORITY steals
    /// the quietest of the oldest.
    pub priority: u8,
    /// Per-note expression (MPE).
    pub mpe: Mpe,
}

impl<V> Poly<V> {
    pub fn new(max: usize, mut make: impl FnMut() -> V) -> Poly<V> {
        let n = max + max / 2 + 4;
        Poly {
            voices: (0..n).map(|_| make()).collect(),
            slots: vec![Slot::default(); n],
            max,
            counter: 0,
            retrigger_kills: true,
            stacking: false,
            // last note priority (Logic's default): when the voices run out, the earliest
            // held note ends
            priority: 0,
            mpe: Mpe::default(),
        }
    }

    /// Voices that don't read `Ctl::brightness`: slide tilts their output instead (NoteFx).
    pub fn tilted(mut self) -> Self {
        self.mpe.slide_tilt = true;
        self
    }

    pub fn set_max(&mut self, max: usize) {
        let cap = self.voices.len().saturating_sub(4).max(1);
        self.max = max.clamp(1, cap);
    }

    pub fn note_on<S>(&mut self, note: u8, vel: u8, shared: &S, ctl: &Ctl)
    where
        V: Voice<S>,
    {
        self.counter += 1;
        // A key still sounding: let the old voice go.
        for i in 0..self.voices.len() {
            if self.stacking {
                break;
            }
            // (MPE: the same key on another member channel is another note)
            let other_ch = self.mpe.active() && self.mpe.is_member(self.mpe.cur) && self.slots[i].chan != self.mpe.cur;
            if self.voices[i].active() && self.slots[i].note == note && !self.slots[i].killed && !other_ch {
                if self.retrigger_kills {
                    self.voices[i].kill(ctl.rate);
                    self.slots[i].killed = true;
                } else {
                    self.voices[i].release(shared, ctl);
                    self.slots[i].released = true;
                }
                self.slots[i].held = false;
                self.slots[i].sustained = false;
            }
        }
        // Over the polyphony: steal (oldest released first, then quietest/oldest held).
        let live = (0..self.voices.len())
            .filter(|&i| self.voices[i].active() && !self.slots[i].killed)
            .count();
        if live >= self.max && self.priority != NO_PRIORITY && !(0..self.voices.len()).any(|i| self.voices[i].active() && !self.slots[i].killed && self.slots[i].released) {
            // all voices held: keep the oldest / lowest / highest notes
            let held = (0..self.voices.len()).filter(|&i| self.voices[i].active() && !self.slots[i].killed);
            let victim = match self.priority {
                0 => held.min_by_key(|&i| self.slots[i].age),
                2 => held.max_by_key(|&i| self.slots[i].note).filter(|&i| self.slots[i].note > note),
                3 => held.min_by_key(|&i| self.slots[i].note).filter(|&i| self.slots[i].note < note),
                _ => None,
            };
            match victim {
                Some(i) => {
                    self.voices[i].kill(ctl.rate);
                    self.slots[i].killed = true;
                }
                None => return,
            }
        } else if live >= self.max {
            let mut best: Option<usize> = None;
            let mut best_score = f32::MAX;
            for i in 0..self.voices.len() {
                if !self.voices[i].active() || self.slots[i].killed {
                    continue;
                }
                let s = &self.slots[i];
                // released voices are cheaper to steal; within a class, older and quieter first
                let class = if s.released {
                    0.0
                } else if s.sustained {
                    1.0
                } else {
                    2.0
                };
                let score = class * 1e6 + (s.age as f32) * 1e-3 + self.voices[i].level() * 10.0;
                if score < best_score {
                    best_score = score;
                    best = Some(i);
                }
            }
            if let Some(i) = best {
                self.voices[i].kill(ctl.rate);
                self.slots[i].killed = true;
            }
        }
        // A free slot, or the quietest dying one.
        let idx = (0..self.voices.len())
            .find(|&i| !self.voices[i].active())
            .unwrap_or_else(|| {
                let mut b = 0;
                let mut lv = f32::MAX;
                for i in 0..self.voices.len() {
                    let l = self.voices[i].level() + if self.slots[i].killed { 0.0 } else { 100.0 };
                    if l < lv {
                        lv = l;
                        b = i;
                    }
                }
                b
            });
        let c = self.mpe.voice_ctl(self.mpe.cur, ctl).unwrap_or(*ctl);
        self.voices[idx].start(note, vel, shared, &c);
        self.slots[idx] = Slot {
            note,
            chan: self.mpe.cur,
            lift: 0.0,
            lift_gain: 1.0,
            fx: NoteFx::default(),
            held: true,
            sustained: false,
            released: false,
            killed: false,
            age: self.counter,
        };
    }

    /// Mono / legato: moves the sounding voice of `from` to `note` without a new voice (the
    /// voice decides from `shared` whether to retrigger). False when nothing is sounding.
    pub fn legato<S>(&mut self, from: u8, note: u8, vel: u8, shared: &S, ctl: &Ctl) -> bool
    where
        V: Voice<S>,
    {
        let Some(i) = (0..self.voices.len()).find(|&i| self.voices[i].active() && !self.slots[i].killed && !self.slots[i].released && self.slots[i].note == from) else {
            return false;
        };
        self.counter += 1;
        if self.mpe.cur != NO_CH {
            self.slots[i].chan = self.mpe.cur;
        }
        self.voices[i].start(note, vel, shared, ctl);
        self.slots[i].note = note;
        self.slots[i].held = true;
        self.slots[i].sustained = false;
        true
    }

    pub fn note_off<S>(&mut self, note: u8, shared: &S, ctl: &Ctl)
    where
        V: Voice<S>,
    {
        let only = (self.mpe.active() && self.mpe.is_member(self.mpe.cur)).then_some(self.mpe.cur);
        // (the key's release velocity, handed over just before: lift)
        let lift = match self.mpe.lift.take() {
            Some((c, p, v)) if p == note && (c == NO_CH || only.is_none_or(|o| o == c)) => lift_coef(v, ctl.rate),
            _ => 0.0,
        };
        for i in 0..self.voices.len() {
            let s = &mut self.slots[i];
            if s.held && s.note == note && !s.killed && only.is_none_or(|c| s.chan == c) {
                s.lift = lift;
                s.lift_gain = 1.0;
                s.held = false;
                if ctl.sustain {
                    s.sustained = true;
                } else {
                    s.released = true;
                    self.voices[i].release(shared, ctl);
                }
            }
        }
    }

    pub fn sustain<S>(&mut self, down: bool, shared: &S, ctl: &Ctl)
    where
        V: Voice<S>,
    {
        for i in 0..self.voices.len() {
            if !self.voices[i].active() || self.slots[i].killed {
                continue;
            }
            self.voices[i].pedal(down, shared, ctl);
            if !down && self.slots[i].sustained {
                self.slots[i].sustained = false;
                self.slots[i].released = true;
                self.voices[i].release(shared, ctl);
            }
        }
    }

    pub fn all_notes_off<S>(&mut self, shared: &S, ctl: &Ctl)
    where
        V: Voice<S>,
    {
        for i in 0..self.voices.len() {
            if self.voices[i].active() && !self.slots[i].released {
                self.voices[i].release(shared, ctl);
                self.slots[i].released = true;
                self.slots[i].held = false;
                self.slots[i].sustained = false;
            }
        }
    }

    pub fn render<S>(&mut self, l: &mut [f32], r: &mut [f32], shared: &S, ctl: &Ctl)
    where
        V: Voice<S>,
    {
        let lifting = self.slots.iter().any(|s| s.lift > 0.0);
        if !self.mpe.active() && !lifting {
            for v in &mut self.voices {
                if v.active() {
                    v.render(l, r, shared, ctl);
                }
            }
            return;
        }
        // (MPE: each member channel's voice with its own bend, pressure and CC 74; lift: a
        // released voice fading out sooner)
        for i in 0..self.voices.len() {
            if !self.voices[i].active() {
                continue;
            }
            let ch = self.slots[i].chan;
            let c = self.mpe.voice_ctl(ch, ctl);
            let g = if c.is_some() { self.mpe.gain(ch) } else { 1.0 };
            let lift = if self.slots[i].released { self.slots[i].lift } else { 0.0 };
            let tilt = if self.mpe.slide_tilt && c.is_some() { self.mpe.timbre(ch) } else { None };
            if g == 1.0 && lift == 0.0 && tilt.is_none() {
                self.voices[i].render(l, r, shared, c.as_ref().unwrap_or(ctl));
                continue;
            }
            let n = l.len();
            let (mut sl, mut sr) = (std::mem::take(&mut self.mpe.sl), std::mem::take(&mut self.mpe.sr));
            sl.clear();
            sl.resize(n, 0.0);
            sr.clear();
            sr.resize(n, 0.0);
            self.voices[i].render(&mut sl, &mut sr, shared, c.as_ref().unwrap_or(ctl));
            if tilt.is_some() {
                self.slots[i].fx.block(&mut sl, &mut sr, tilt, ctl.rate);
            }
            let mut lg = self.slots[i].lift_gain;
            for k in 0..n {
                if lift > 0.0 {
                    lg *= lift;
                }
                l[k] += sl[k] * g * lg;
                r[k] += sr[k] * g * lg;
            }
            self.slots[i].lift_gain = lg;
            if lift > 0.0 && lg < 1e-5 {
                self.voices[i].kill(ctl.rate);
                self.slots[i].killed = true;
            }
            self.mpe.sl = sl;
            self.mpe.sr = sr;
        }
    }

    /// Render each active voice into a scratch pair, then hand that dry voice to `each`.
    /// Used to fan a hit out to Main and to a multi-out bus without rendering the voice twice.
    pub fn render_each<S, F>(&mut self, n: usize, shared: &S, ctl: &Ctl, mut each: F)
    where
        V: Voice<S>,
        F: FnMut(&V, &[f32], &[f32]),
    {
        let lifting = self.slots.iter().any(|s| s.lift > 0.0);
        for i in 0..self.voices.len() {
            if !self.voices[i].active() {
                continue;
            }
            let (c, g, lift, tilt) = if !self.mpe.active() && !lifting {
                (None, 1.0, 0.0, None)
            } else {
                let ch = self.slots[i].chan;
                let c = self.mpe.voice_ctl(ch, ctl);
                let g = if c.is_some() { self.mpe.gain(ch) } else { 1.0 };
                let lift = if self.slots[i].released { self.slots[i].lift } else { 0.0 };
                let tilt = if self.mpe.slide_tilt && c.is_some() { self.mpe.timbre(ch) } else { None };
                (c, g, lift, tilt)
            };
            let (mut sl, mut sr) = (std::mem::take(&mut self.mpe.sl), std::mem::take(&mut self.mpe.sr));
            sl.clear();
            sl.resize(n, 0.0);
            sr.clear();
            sr.resize(n, 0.0);
            self.voices[i].render(&mut sl, &mut sr, shared, c.as_ref().unwrap_or(ctl));
            if tilt.is_some() {
                self.slots[i].fx.block(&mut sl, &mut sr, tilt, ctl.rate);
            }
            if g != 1.0 || lift > 0.0 {
                let mut lg = self.slots[i].lift_gain;
                for k in 0..n {
                    if lift > 0.0 {
                        lg *= lift;
                    }
                    sl[k] *= g * lg;
                    sr[k] *= g * lg;
                }
                self.slots[i].lift_gain = lg;
                if lift > 0.0 && lg < 1e-5 {
                    self.voices[i].kill(ctl.rate);
                    self.slots[i].killed = true;
                }
            }
            each(&self.voices[i], &sl, &sr);
            self.mpe.sl = sl;
            self.mpe.sr = sr;
        }
    }

    pub fn active_count<S>(&self) -> usize
    where
        V: Voice<S>,
    {
        self.voices.iter().filter(|v| v.active()).count()
    }

    /// Notes currently held (key down) — for mono/legato instruments and the organ.
    pub fn is_held(&self, note: u8) -> bool {
        self.slots.iter().any(|s| s.held && s.note == note)
    }
}

/// Controller handling common to all instruments (volume, pan, expression, bend, wheel).
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    pub ctl: Ctl,
    pub bend_up: f32,
    pub bend_down: f32,
    pub volume: f32,
    pub expression: f32,
    pub pan: f32,
    bend_raw: i16,
}

impl Channel {
    pub fn new(rate: f32) -> Channel {
        Channel {
            ctl: Ctl::new(rate),
            bend_up: 2.0,
            bend_down: 2.0,
            volume: 1.0,
            expression: 1.0,
            pan: 0.0,
            bend_raw: 0,
        }
    }
    pub fn set_bend(&mut self, v: i16) {
        self.bend_raw = v;
        self.update_bend();
    }
    pub fn update_bend(&mut self) {
        let x = self.bend_raw as f32 / 8192.0;
        let st = if x >= 0.0 {
            x * self.bend_up
        } else {
            x * self.bend_down
        };
        self.ctl.bend = st;
        self.ctl.bend_ratio = semis(st);
    }
    /// Returns Some(sustain state) when CC64 changed the pedal.
    pub fn cc(&mut self, cc: u8, value: u8) -> Option<bool> {
        let v = value as f32 / 127.0;
        match cc {
            1 => self.ctl.mod_wheel = v,
            7 => self.volume = v * v,
            10 => self.pan = v * 2.0 - 1.0,
            11 => self.expression = v,
            74 => self.ctl.brightness = v,
            64 => {
                let down = value >= 64;
                if down != self.ctl.sustain {
                    self.ctl.sustain = down;
                    return Some(down);
                }
            }
            _ => {}
        }
        None
    }
    /// Output gains (left, right) from volume/expression/pan (constant-power pan).
    pub fn out_gains(&self) -> (f32, f32) {
        let g = self.volume * self.expression;
        let p = (self.pan + 1.0) * 0.25 * std::f32::consts::PI;
        (
            g * p.cos() * std::f32::consts::SQRT_2,
            g * p.sin() * std::f32::consts::SQRT_2,
        )
    }
    pub fn reset(&mut self) {
        let r = self.ctl.rate;
        let (u, d) = (self.bend_up, self.bend_down);
        *self = Channel::new(r);
        self.bend_up = u;
        self.bend_down = d;
    }
}

/// Parameter storage over a static table of `Param`s (ids may be sparse).
pub struct Params {
    pub defs: &'static [lg_dsp::Param],
    values: Vec<f32>,
    index: Vec<i32>,
}

impl Params {
    pub fn new(defs: &'static [lg_dsp::Param]) -> Params {
        let max_id = defs.iter().map(|p| p.id).max().unwrap_or(0) as usize;
        let mut index = vec![-1; max_id + 1];
        for (i, p) in defs.iter().enumerate() {
            index[p.id as usize] = i as i32;
        }
        Params {
            defs,
            values: defs.iter().map(|p| p.default).collect(),
            index,
        }
    }
    pub fn get(&self, id: u32) -> f32 {
        match self.index.get(id as usize) {
            Some(&i) if i >= 0 => self.values[i as usize],
            _ => 0.0,
        }
    }
    /// Every value, in the definitions' order.
    pub fn values(&self) -> &[f32] {
        &self.values
    }
    /// A parameter's definition by id.
    pub fn def(&self, id: u32) -> Option<&lg_dsp::Param> {
        match self.index.get(id as usize) {
            Some(&i) if i >= 0 => Some(&self.defs[i as usize]),
            _ => None,
        }
    }
    /// Sets (clamped); returns false for an unknown id.
    pub fn set(&mut self, id: u32, v: f32) -> bool {
        match self.index.get(id as usize) {
            Some(&i) if i >= 0 => {
                let p = &self.defs[i as usize];
                let v = if v.is_finite() {
                    v.clamp(p.min, p.max)
                } else {
                    p.default
                };
                self.values[i as usize] = v;
                true
            }
            _ => false,
        }
    }
    pub fn reset_defaults(&mut self) {
        for (i, p) in self.defs.iter().enumerate() {
            self.values[i] = p.default;
        }
    }
}
