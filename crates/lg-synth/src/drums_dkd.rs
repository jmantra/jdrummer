//! Drum Kit Designer's piece-level features on top of `drums`: the ten kit pieces (kick, snare,
//! three toms, hi-hat, two crashes, ride, percussion) with their own Tune / Damp / Gain, the
//! Leak, Overheads and Room mic switches (miked kits only), the Exchange pane's lists, and the
//! Brush Kit's snare logic: left / right hand by MIDI channel, alternating hands on rapid taps,
//! the Snare Center Mute articulations (C#0 left hand, D#0 right hand) and the brush circles
//! (E0 left, F0 right) that loop in time with the project.

use crate::dsp::{OnePole, Rng};
use lg_dsp::{Param, Unit};

pub const PIECES: usize = 10;
pub const PIECE_NAMES: [&str; PIECES] = ["Kick", "Snare", "Tom 1", "Tom 2", "Floor Tom", "Hi-Hat", "Crash 1", "Crash 2", "Ride", "Percussion"];
/// The note each piece plays when it is auditioned.
pub const PIECE_NOTES: [u8; PIECES] = [36, 38, 48, 45, 41, 42, 49, 57, 51, 54];
/// The mixer group (0 kick … 5 percussion) of each piece.
pub const PIECE_GROUP: [usize; PIECES] = [0, 1, 2, 2, 2, 3, 4, 4, 4, 5];

pub const PIECE_TUNE: u32 = 410;
pub const PIECE_DAMP: u32 = 420;
pub const PIECE_GAIN: u32 = 430;
pub const PIECE_LEAK: u32 = 440;
pub const PIECE_OVER: u32 = 450;
pub const PIECE_ROOM: u32 = 460;
/// The piece's own exchange (an index into `drums::PIECE_KITS`; 0: the group's choice).
pub const PIECE_EXCH: u32 = 470;
pub const ROOM_CHOICES: &[&str] = &["Off", "Room A", "Room B"];

/// The mixer piece a note plays (None: a note without a sound).
pub fn mic_piece(note: u8) -> Option<usize> {
    crate::drums::piece_of(note)?;
    Some(match note {
        35 | 36 => 0,
        37 | 38 | 40 => 1,
        48 | 50 => 2,
        45 | 47 => 3,
        41 | 43 => 4,
        49 | 52 | 55 => 6,
        57 => 7,
        51 | 53 | 59 => 8,
        n if n < 35 || matches!(n, 42 | 44 | 46) => 5,
        _ => match crate::drums::piece_of(note) {
            Some(crate::drums::Group::Kick) => 0,
            Some(crate::drums::Group::Snare) => 1,
            Some(crate::drums::Group::Tom) => 3,
            Some(crate::drums::Group::HiHat) => 5,
            Some(crate::drums::Group::Cymbal) => 6,
            _ => 9,
        },
    })
}

/// Miked (multi-channel) kits have the Leak, Overheads and Room switches: the acoustic ones.
/// The electronic kits are line-level machines with no microphones.
pub fn is_multichannel(kit: u8) -> bool {
    kit < 4
}

/// The share of a piece's sound that its overhead microphones carry (per mixer group).
pub const OVERHEAD_SHARE: [f32; 6] = [0.25, 0.5, 0.6, 0.7, 0.9, 0.5];

/// The pieces' parameters (appended to the Studio Drum Kit's).
pub fn extra_params() -> Vec<Param> {
    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }
    let mut v = Vec::new();
    for p in 0..PIECES as u32 {
        let n = PIECE_NAMES[p as usize];
        v.push(Param::new(PIECE_TUNE + p, leak(format!("{n} Tune")), -12.0, 12.0, 0.0, Unit::Semitones));
        v.push(Param::new(PIECE_DAMP + p, leak(format!("{n} Decay")), 0.2, 3.0, 1.0, Unit::Ratio));
        v.push(Param::new(PIECE_GAIN + p, leak(format!("{n} Gain")), -24.0, 12.0, 0.0, Unit::Db));
        v.push(Param::new(PIECE_LEAK + p, leak(format!("{n} Leak")), 0.0, 1.0, 1.0, Unit::OnOff));
        v.push(Param::new(PIECE_OVER + p, leak(format!("{n} Overheads")), 0.0, 1.0, 1.0, Unit::OnOff));
        v.push(Param::menu(PIECE_ROOM + p, leak(format!("{n} Room")), ROOM_CHOICES, 1.0));
        v.push(Param::menu(PIECE_EXCH + p, leak(format!("{n} Exchange")), crate::drums::PIECE_KITS, 0.0));
    }
    v
}

/// What the Exchange pane lists for a piece of a kit: the kits (indexes into `PIECE_KITS`, 1…)
/// that have a sound for the piece, apart from the kit itself. Empty: no exchange pieces, the
/// pane doesn't open.
pub fn exchange_options(own_kit: u8, piece: usize) -> Vec<u8> {
    let note = PIECE_NOTES[piece.min(PIECES - 1)];
    (0..crate::drums::KITS.len() as u8).filter(|&k| k != own_kit && crate::drums::build_hit(k, note, 0.5, [0.0; 4]).is_some()).map(|k| k + 1).collect()
}

const KIT_INFO: [&str; 7] = [
    "tuned and damped for a modern pop and rock record: tight, close and punchy",
    "an older drum set with taut calfskin character: warm, short and woody",
    "a big, deep set built for hard rock: long low ends and a cracking top",
    "a jazz set played with brushes: soft, wide and quiet",
    "a classic analog drum machine circuit: a bridged-T resonance with a short click",
    "a later analog drum machine: bright, snappy and hard-hitting",
    "an electronic pop palette: clean, compressed and layered",
];

/// The text of an exchange piece's Info button (kit index into `PIECE_KITS`, 1…).
pub fn exchange_info(piece_kit: u8, piece: usize) -> String {
    let kit = piece_kit.saturating_sub(1) as usize;
    format!("{} {}: {}.", crate::drums::KITS.get(kit).copied().unwrap_or(""), PIECE_NAMES[piece.min(PIECES - 1)], KIT_INFO.get(kit).copied().unwrap_or("a Studio piece"))
}

// ---- Brush Kit

pub const MUTE_LEFT: u8 = 25; // C#0
pub const MUTE_RIGHT: u8 = 27; // D#0
pub const CIRCLE_LEFT: u8 = 28; // E0
pub const CIRCLE_RIGHT: u8 = 29; // F0
/// Taps closer together than this alternate the hands (seconds).
pub const RAPID: f64 = 0.3;

/// The hand (0 left, 1 right) a brush snare tap uses. `chan` is the MIDI channel from 0: channel
/// 1 chooses by itself (the right hand, alternating once taps come quickly), channel 2 forces the
/// right hand, channel 3 the left; `last` is the previous tap's (hand, time).
pub fn choose_hand(chan: u8, last: Option<(u8, f64)>, now: f64) -> u8 {
    match chan {
        1 => 1,
        2 => 0,
        _ => match last {
            Some((h, t)) if now - t < RAPID => 1 - h,
            _ => 1,
        },
    }
}

/// How the mutes change a snare hit: (active: this hand's brush is on the head, passive: the
/// other hand's is). Returns the decay multiplier before the hit-to-hit variation.
pub fn mute_decay(active: bool, passive: bool) -> f32 {
    let mut k: f32 = 1.0;
    if active {
        k -= 0.6;
    }
    if passive {
        k -= 0.25;
    }
    k.max(0.15)
}

/// The hand and mute state a brush snare hit carries (read when its voice starts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushHit {
    pub hand: u8,
    pub active: bool,
    pub passive: bool,
}

#[derive(Clone, Copy)]
struct Circle {
    held: bool,
    vel: f32,
    /// The bar fraction at which the current revolution cycle starts (a tap restarts it).
    off: f64,
    bar: i64,
    revs: f32,
    tilt: f32,
    lp: OnePole,
    level: f32,
}

pub struct Circles {
    c: [Circle; 2],
    rng: Rng,
    rate: f32,
}

impl Circles {
    pub fn new(rate: f32) -> Circles {
        let mut lp = OnePole::default();
        lp.lowpass_hz(1800.0, rate);
        let c = Circle { held: false, vel: 0.0, off: 0.0, bar: i64::MIN, revs: 3.0, tilt: 0.5, lp, level: 0.0 };
        Circles { c: [c, c], rng: Rng::new(777), rate }
    }
    pub fn start(&mut self, hand: u8, vel: u8, bar_frac: f64) {
        let c = &mut self.c[hand as usize & 1];
        c.held = true;
        c.vel = vel as f32 / 127.0;
        c.off = bar_frac;
    }
    pub fn stop(&mut self, hand: u8) {
        self.c[hand as usize & 1].held = false;
    }
    /// A tap by the same hand restarts a held circle.
    pub fn restart(&mut self, hand: u8, bar_frac: f64) {
        let c = &mut self.c[hand as usize & 1];
        if c.held {
            c.off = bar_frac;
        }
    }
    pub fn held(&self, hand: u8) -> bool {
        self.c[hand as usize & 1].held
    }
    pub fn level(&self, hand: u8) -> f32 {
        self.c[hand as usize & 1].level
    }
    pub fn reset(&mut self) {
        for c in &mut self.c {
            c.held = false;
            c.level = 0.0;
        }
    }
    /// Adds the circles into l/r. `muted`: the hand's centre mute is held (its circle waits).
    /// `bar_at(i)`: the position in bars (whole part: the bar, fraction: where in it).
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], muted: [bool; 2], bar_at: impl Fn(usize) -> f64) {
        for h in 0..2 {
            let c = &mut self.c[h];
            let active = c.held && !muted[h];
            let mut peak = 0.0f32;
            for i in 0..l.len() {
                let bar = bar_at(i);
                let idx = bar.floor() as i64;
                if idx != c.bar {
                    // each bar a new random circle: how many turns, how bright
                    c.bar = idx;
                    c.revs = 2.0 + (self.rng.unit() * 4.0).floor();
                    c.tilt = 0.3 + 0.7 * self.rng.unit();
                }
                if !active {
                    c.level = 0.0;
                    continue;
                }
                let frac = bar - bar.floor();
                let ph = (frac - c.off).rem_euclid(1.0) as f32 * c.revs;
                let turn = 0.5 + 0.5 * (std::f32::consts::TAU * ph).cos();
                let env = 0.35 + 0.65 * turn.powf(1.4);
                let n = self.rng.bipolar();
                let lo = c.lp.lp(n);
                let hi = n - lo;
                let b = c.tilt * turn;
                let y = (lo * (1.0 - b) * 1.6 + hi * b * 0.9) * env * c.vel * 0.22;
                peak = peak.max(y.abs());
                let pan = if h == 0 { 0.8 } else { 1.2 };
                l[i] += y * (2.0 - pan);
                r[i] += y * pan;
            }
            c.level = peak;
        }
        let _ = self.rate;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_one_prefers_the_right_hand_then_alternates_on_rapid_taps() {
        assert_eq!(choose_hand(0, None, 0.0), 1);
        assert_eq!(choose_hand(0, Some((1, 0.0)), 1.0), 1, "slow taps stay right");
        assert_eq!(choose_hand(0, Some((1, 0.0)), 0.2), 0, "a rapid tap switches");
        assert_eq!(choose_hand(0, Some((0, 0.2)), 0.4), 1, "and alternates back");
    }

    #[test]
    fn channels_two_and_three_force_a_hand() {
        assert_eq!(choose_hand(1, Some((1, 0.0)), 0.1), 1);
        assert_eq!(choose_hand(2, Some((0, 0.0)), 0.1), 0);
        assert_eq!(choose_hand(2, None, 5.0), 0);
    }

    #[test]
    fn mutes_shorten_the_hit() {
        assert!(mute_decay(true, false) < mute_decay(false, true));
        assert!(mute_decay(false, true) < mute_decay(false, false));
        assert!(mute_decay(true, true) < mute_decay(true, false));
    }

    #[test]
    fn pieces_map_to_their_mixer_pieces() {
        assert_eq!(mic_piece(36), Some(0));
        assert_eq!(mic_piece(48), Some(2));
        assert_eq!(mic_piece(41), Some(4));
        assert_eq!(mic_piece(57), Some(7));
        assert_eq!(mic_piece(51), Some(8));
        assert_eq!(mic_piece(24), Some(5));
        for (p, n) in PIECE_NOTES.iter().enumerate() {
            assert_eq!(mic_piece(*n), Some(p), "{}", PIECE_NAMES[p]);
        }
    }

    #[test]
    fn exchange_lists_other_kits_with_the_piece() {
        let o = exchange_options(0, 1);
        assert!(!o.is_empty() && !o.contains(&1));
        assert!(exchange_info(2, 1).starts_with("Vintage Kit Snare"));
    }

    #[test]
    fn a_held_circle_sounds_and_the_mute_interrupts_it() {
        let mut c = Circles::new(48000.0);
        c.start(1, 100, 0.0);
        let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
        c.render(&mut l, &mut r, [false, false], |i| i as f64 / 96000.0);
        assert!(l.iter().any(|x| x.abs() > 1e-3));
        let (mut l2, mut r2) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
        c.render(&mut l2, &mut r2, [false, true], |i| 0.05 + i as f64 / 96000.0);
        assert!(l2.iter().all(|x| *x == 0.0), "the same-hand mute holds the circle off");
        let (mut l3, mut r3) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
        c.render(&mut l3, &mut r3, [false, false], |i| 0.1 + i as f64 / 96000.0);
        assert!(l3.iter().any(|x| x.abs() > 1e-3), "it resumes on release");
    }
}
