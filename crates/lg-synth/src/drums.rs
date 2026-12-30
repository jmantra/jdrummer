//! "Studio Drum Kit": synthesized drum kits on the General MIDI / Drum Kit Designer note map
//! (the Drummer plays through this). Acoustic kits are modelled (membrane modes with pitch glide,
//! beater/stick transients, snare wires, inharmonic cymbal partials and wash); electronic kits
//! follow the classic analog drum-machine circuits (bridged-T kick, two-tone snare, six square
//! oscillators for the metal sounds). Every hit has velocity layers (timbre changes, not only
//! level) and round-robin variation so repeated notes never sound machine-identical.
//!
//! Note map (MIDI): 35/36 kick, 37 side stick, 38 snare, 39 clap, 40 rimshot/snare 2,
//! 41/43/45/47/48/50 toms, 42 closed hat, 44 pedal hat, 46 open hat, 49/57 crash, 51/59 ride,
//! 52 china, 53 ride bell, 54 tambourine, 55 splash, 56 cowbell, 60-86 GM percussion; below 35
//! the Drum Kit Designer hi-hat articulations (33/34 semi-open, others closed/edge).

use crate::dsp::{self, CHUNK, Fade, Mode, Rng, Room, Svf, SvfMode};
use crate::multiout::{add_group, output_group_for_note};
use crate::poly::{Channel, Ctl, Params, Poly, Voice};
use crate::drums_dkd as dkd;
use lg_dsp::{Instrument, Param, Plugin, Transport, Unit};

pub const KITS: &[&str] = &[
    "Studio Kit",
    "Vintage Kit",
    "Heavy Kit",
    "Brush Kit",
    "Analog 808",
    "Analog 909",
    "Electronic Pop",
];

pub static PARAMS: &[Param] = &[
    Param::menu(0, "Kit", KITS, 0.0),
    Param::new(1, "Volume", -40.0, 12.0, 0.0, Unit::Db),
    Param::new(2, "Kick Level", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(3, "Kick Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(4, "Kick Decay", 0.2, 3.0, 1.0, Unit::Ratio),
    Param::new(5, "Snare Level", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(6, "Snare Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(7, "Snare Decay", 0.2, 3.0, 1.0, Unit::Ratio),
    Param::new(8, "Snare Wires", 0.0, 2.0, 1.0, Unit::Ratio),
    Param::new(9, "Toms Level", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(10, "Toms Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(11, "Toms Decay", 0.2, 3.0, 1.0, Unit::Ratio),
    Param::new(12, "Hi-Hat Level", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(13, "Hi-Hat Tone", -1.0, 1.0, 0.0, Unit::Ratio),
    Param::new(14, "Hi-Hat Decay", 0.2, 3.0, 1.0, Unit::Ratio),
    Param::new(15, "Cymbals Level", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(16, "Cymbals Decay", 0.2, 3.0, 1.0, Unit::Ratio),
    Param::new(17, "Percussion Level", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(18, "Room", 0.0, 1.0, 0.25, Unit::Ratio),
    Param::new(19, "Velocity Sensitivity", 0.0, 1.0, 0.85, Unit::Ratio),
    Param::new(20, "Variation", 0.0, 1.0, 0.5, Unit::Ratio),
    Param::new(21, "Stereo Width", 0.0, 1.0, 0.6, Unit::Ratio),
    Param::new(22, "Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(23, "Punch", 0.0, 1.0, 0.3, Unit::Ratio),
    // Drum Kit Designer: each kit piece from another kit ("Kit": the kit's own), the tune and
    // damp of the pieces the knobs above don't have
    Param::menu(24, "Kick Piece", PIECE_KITS, 0.0),
    Param::menu(25, "Snare Piece", PIECE_KITS, 0.0),
    Param::menu(26, "Toms Piece", PIECE_KITS, 0.0),
    Param::menu(27, "Hi-Hat Piece", PIECE_KITS, 0.0),
    Param::menu(28, "Cymbals Piece", PIECE_KITS, 0.0),
    Param::menu(29, "Percussion Piece", PIECE_KITS, 0.0),
    Param::new(30, "Hi-Hat Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(31, "Cymbals Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(32, "Percussion Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    Param::new(33, "Percussion Decay", 0.2, 3.0, 1.0, Unit::Ratio),
    // Drum Kit Designer's extended parameters: Input Mapping and the extra pieces' gains
    Param::menu(INPUT_MAPPING, "Input Mapping", INPUT_MAPPINGS, 0.0),
    Param::new(EXTRA_GAIN, "Shaker Gain", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(EXTRA_GAIN + 1, "Tambourine Gain", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(EXTRA_GAIN + 2, "Claps Gain", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(EXTRA_GAIN + 3, "Cowbell Gain", -24.0, 12.0, 0.0, Unit::Db),
    Param::new(EXTRA_GAIN + 4, "Sticks Gain", -24.0, 12.0, 0.0, Unit::Db),
];

/// Drum Kit Designer's Input Mapping (extended parameters).
pub const INPUT_MAPPING: u32 = 400;
pub const INPUT_MAPPINGS: &[&str] = &["GM", "GM + ModWheel controls HiHat opening level", "V-Drum"];
/// The first of the extra gain sliders (Shaker, Tambourine, Claps, Cowbell, Sticks).
pub const EXTRA_GAIN: u32 = 401;
/// The notes each extra gain slider applies to (GM: Cabasa / Maracas / Shaker, Tambourine,
/// Hand Clap, Cowbell, Sticks).
pub const EXTRA_NOTES: [&[u8]; 5] = [&[69, 70, 82], &[54], &[39], &[56], &[31]];

/// The extra gain slider (0..5) a note belongs to.
pub fn extra_of(note: u8) -> Option<usize> {
    EXTRA_NOTES.iter().position(|ns| ns.contains(&note))
}

/// Whether a kit has its own sound for an extra gain slider (a slider without one has no effect).
pub fn kit_has_extra(kit: u8, slot: usize) -> bool {
    EXTRA_NOTES.get(slot).is_some_and(|ns| ns.iter().any(|&n| build_hit(kit, n, 0.5, [0.0; 4]).is_some()))
}

/// The note Drum Kit Designer plays for an incoming one under an Input Mapping: GM as it comes;
/// GM + ModWheel: hi-hat strikes open as far as the mod wheel says (closed, semi-open, open);
/// V-Drum: a V-Drum kit's edge / rim triggers to their pieces, the hi-hat pedal controller (CC4,
/// 127 = closed) setting how open the hi-hat strikes are.
pub fn map_input(mode: u8, note: u8, modwheel: u8, pedal: u8) -> u8 {
    let by_open = |open: u8| if open < 43 { 42 } else if open < 86 { 33 } else { 46 };
    match mode {
        1 => match note {
            42 | 46 | 26 | 30 | 33 | 34 => by_open(modwheel),
            n => n,
        },
        2 => {
            let n = match note {
                22 => 42,
                26 => 46,
                55 => 49,
                52 => 57,
                59 => 51,
                58 => 43,
                n => n,
            };
            match n {
                42 | 46 => by_open(127 - pedal),
                n => n,
            }
        }
        _ => note,
    }
}

/// A kit piece's source (Drum Kit Designer's piece choices): the kit's own, or another kit's.
pub const PIECE_KITS: &[&str] = &["Kit", "Studio Kit", "Vintage Kit", "Heavy Kit", "Brush Kit", "Analog 808", "Analog 909", "Electronic Pop"];

/// The kit piece (mixer group) a note plays in the Drum Kit Designer map.
pub fn piece_of(note: u8) -> Option<Group> {
    build_hit(0, note, 0.5, [0.0; 4]).map(|h| h.group)
}

/// Which mixer group a piece belongs to (for the level/tune/decay knobs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    Kick,
    Snare,
    Tom,
    HiHat,
    Cymbal,
    Perc,
}

const MAXT: usize = 4;
/// Modal partials per hit, at most: cymbals need many (a real one has hundreds; fewer than about
/// 60 rings like a gong or a bell instead of washing).
const MAXM: usize = 96;

/// A hit, fully described: built at note-on, rendered by a generic drum voice.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hit {
    pub group: Group,
    pub choke: u8,
    pub pan: f32,
    pub gain: f32,
    /// Tonal components: (start Hz, end Hz, glide time constant s, amplitude, T60 s).
    pub tones: [(f32, f32, f32, f32, f32); MAXT],
    pub ntones: usize,
    /// Noise: amplitude, T60, filter mode, centre/cutoff Hz, Q, attack s.
    pub noise: (f32, f32, u8, f32, f32, f32),
    /// Second noise layer (e.g. wash / tail) with the same layout.
    pub noise2: (f32, f32, u8, f32, f32, f32),
    /// Transient click: amplitude, T60, band-pass centre Hz.
    pub click: (f32, f32, f32),
    /// Metal (six square oscillators): amplitude, T60, base multiplier, band-pass centre Hz, high-pass Hz.
    pub metal: (f32, f32, f32, f32, f32),
    /// Modal partials (cymbals, bells, wood): count, lowest Hz, highest Hz, amplitude, T60, spread seed.
    pub modes: (usize, f32, f32, f32, f32, u32),
    /// Repeats of the noise burst (claps): count, spacing s.
    pub bursts: (u8, f32),
    pub drive: f32,
    /// Extra tuning in semitones and decay multiplier (Drum Machine Designer pads; 0 = 1).
    pub tune: f32,
    pub decay: f32,
    /// Extra low-pass on the noise layer, Hz (0 = none): darkens snare wires.
    pub noise_lp: f32,
    /// The kit the hit came from (output trim).
    pub kit: u8,
}

/// A Drum Machine Designer pad: which kit and source note it plays, and its own tuning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad {
    pub kit: u8,
    pub src: u8,
    pub tune: f32,
    pub gain: f32,
    pub pan: f32,
    pub decay: f32,
    pub choke: u8,
}

impl Default for Pad {
    fn default() -> Pad {
        Pad {
            kit: 6,
            src: 0,
            tune: 0.0,
            gain: 1.0,
            pan: 0.0,
            decay: 1.0,
            choke: 0,
        }
    }
}

/// The polyBLEP correction for a step at phase 0 (`dt`: the phase increment per sample).
fn blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        0.0
    } else if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// The analog machine's six metal oscillator frequencies (Hz).
const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

fn noise(a: f32, t: f32, mode: u8, f: f32, q: f32) -> (f32, f32, u8, f32, f32, f32) {
    (a, t, mode, f, q, 0.0)
}

/// Builds the hit for a note on a kit. `v` = velocity 0..1, `rr` = round-robin random −1..1 values.
pub fn build_hit(kit: u8, note: u8, v: f32, rr: [f32; 4]) -> Option<Hit> {
    let mut h = Hit {
        gain: 1.0,
        ..Default::default()
    };
    let elec = kit >= 4;
    let brush = kit == 3;
    let heavy = kit == 2;
    let vintage = kit == 1;
    let var = |x: f32, amt: f32| x * (1.0 + amt * rr[0]);
    let push = |h: &mut Hit, t: (f32, f32, f32, f32, f32)| {
        if h.ntones < MAXT {
            h.tones[h.ntones] = t;
            h.ntones += 1;
        }
    };
    // DKD hi-hat articulations below 35
    let note = if note < 35 {
        match note {
            33 | 34 => 200, // semi-open (internal code)
            26 | 30 => 46,
            31 => 201, // sticks (internal code)
            _ => 42,
        }
    } else {
        note
    };
    match note {
        // ------------------------------------------------------------------ kicks
        35 | 36 => {
            h.group = Group::Kick;
            let alt = note == 35;
            match kit {
                4 => {
                    // 808: a decaying bridged-T resonance, slight pitch drop
                    push(
                        &mut h,
                        (var(58.0, 0.01) * 1.6, var(52.0, 0.01), 0.012, 1.0, 1.1),
                    );
                    h.click = (0.15 + 0.15 * v, 0.006, 1500.0);
                    h.gain = 0.9;
                }
                5 => {
                    // 909: fast sweep down, noisy click
                    push(
                        &mut h,
                        (var(220.0, 0.02), var(54.0, 0.01), 0.022, 1.0, 0.55),
                    );
                    h.click = (0.35 + 0.3 * v, 0.008, 3500.0);
                    h.noise = noise(0.12 * v, 0.02, 1, 6000.0, 0.5);
                    h.drive = 0.4;
                    h.gain = 0.85;
                }
                6 => {
                    push(&mut h, (var(160.0, 0.02), var(50.0, 0.01), 0.03, 1.0, 0.7));
                    h.click = (0.3 + 0.2 * v, 0.01, 2500.0);
                    h.drive = 0.5;
                    h.gain = 0.85;
                }
                _ => {
                    // acoustic: shell fundamental, head overtone, beater click, port air
                    let f = if alt {
                        52.0
                    } else if heavy {
                        50.0
                    } else if vintage {
                        62.0
                    } else {
                        56.0
                    };
                    let f = var(f, 0.015);
                    let snap = 0.3 + 0.7 * v;
                    push(
                        &mut h,
                        (f * 1.9, f, 0.012, 1.0, if vintage { 0.45 } else { 0.32 }),
                    );
                    push(&mut h, (f * 1.6 * 1.3, f * 1.6, 0.01, 0.35, 0.12));
                    push(&mut h, (f * 2.3, f * 2.25, 0.02, 0.12, 0.08));
                    h.click = (
                        if brush { 0.2 } else { 0.5 + 0.6 * v * v } * snap,
                        0.012,
                        if heavy { 4500.0 } else { 3200.0 },
                    );
                    h.noise = noise(0.05 + 0.08 * v, 0.06, 0, 700.0, 0.7);
                    h.drive = if heavy { 0.6 } else { 0.25 };
                    h.gain = 1.3;
                }
            }
        }
        // ------------------------------------------------------------------ snares
        38 | 40 => {
            h.group = Group::Snare;
            let rim = note == 40;
            match kit {
                4 => {
                    push(&mut h, (var(238.0, 0.01), 238.0, 0.01, 0.6, 0.12));
                    push(&mut h, (var(476.0, 0.01), 476.0, 0.01, 0.35, 0.07));
                    h.noise = noise(0.55 + 0.25 * v, 0.17, 2, 1800.0, 0.6);
                    h.gain = 0.6;
                }
                5 => {
                    push(&mut h, (var(260.0, 0.01), 190.0, 0.015, 0.6, 0.11));
                    push(&mut h, (var(400.0, 0.01), 340.0, 0.015, 0.3, 0.06));
                    h.noise = noise(0.75 + 0.2 * v, 0.2, 2, 2500.0, 0.6);
                    h.click = (0.2 * v, 0.004, 4000.0);
                    h.gain = 0.6;
                }
                6 => {
                    push(&mut h, (var(250.0, 0.01), 200.0, 0.02, 0.5, 0.1));
                    h.noise = noise(0.7, 0.18, 1, 3500.0, 0.8);
                    h.noise2 = noise(0.25, 0.4, 2, 1200.0, 0.5);
                    h.drive = 0.4;
                    h.gain = 0.6;
                }
                _ => {
                    // drum head modes (Bessel ratios), wires, stick crack
                    let f = var(
                        if heavy {
                            170.0
                        } else if vintage {
                            205.0
                        } else {
                            190.0
                        },
                        0.015,
                    );
                    let crack = if rim { 1.0 } else { 0.3 + 0.7 * v * v };
                    let decay = if brush { 0.6 } else { 1.0 };
                    push(&mut h, (f * 1.12, f, 0.012, 0.55, 0.18 * decay));
                    push(
                        &mut h,
                        (f * 1.59 * 1.05, f * 1.59, 0.01, 0.35, 0.12 * decay),
                    );
                    push(&mut h, (f * 2.14, f * 2.14, 0.01, 0.2, 0.08 * decay));
                    push(&mut h, (f * 2.65, f * 2.65, 0.01, 0.12, 0.06 * decay));
                    // wires: broadband, longer at high velocity
                    let wires = if brush { 0.9 } else { 0.55 + 0.45 * v };
                    h.noise = noise(wires * 0.9, 0.22 + 0.12 * v, 0, 3000.0 + 2500.0 * v, 0.8);
                    h.noise2 = noise(0.05 * wires, 0.08, 1, 6500.0, 0.7);
                    h.noise_lp = 6000.0 + 3000.0 * v;
                    h.click = (
                        if brush {
                            0.05
                        } else {
                            0.6 * crack + if rim { 0.5 } else { 0.0 }
                        },
                        if rim { 0.012 } else { 0.007 },
                        if rim { 1800.0 } else { 2600.0 },
                    );
                    if brush {
                        h.noise.5 = 0.012; // the brush sweep softens the attack
                    }
                    h.gain = if rim { 0.8 } else { 0.7 };
                }
            }
        }
        37 => {
            h.group = Group::Snare;
            if elec {
                h.click = (0.8, 0.01, 2200.0);
                push(&mut h, (var(1700.0, 0.01), 1700.0, 0.01, 0.4, 0.025));
                push(&mut h, (480.0, 480.0, 0.01, 0.3, 0.03));
                h.gain = 0.5;
            } else {
                // side stick: stick across the rim on the head — woody knock with a short body
                h.click = (0.8, 0.008, 1900.0);
                push(&mut h, (var(520.0, 0.02), 500.0, 0.005, 0.4, 0.05));
                push(&mut h, (var(1650.0, 0.02), 1600.0, 0.005, 0.25, 0.035));
                push(&mut h, (var(205.0, 0.01), 190.0, 0.01, 0.2, 0.06));
                h.noise = noise(0.1, 0.05, 2, 3000.0, 1.0);
                h.gain = 0.55;
            }
        }
        39 => {
            h.group = Group::Snare;
            h.noise = noise(0.9, 0.012, 2, var(1150.0, 0.03), 2.2);
            h.bursts = (4, 0.0095);
            h.noise2 = noise(0.4, 0.18, 2, 1250.0, 1.6);
            h.gain = 0.6;
        }
        // ------------------------------------------------------------------ toms
        41 | 43 | 45 | 47 | 48 | 50 => {
            h.group = Group::Tom;
            let idx = [41, 43, 45, 47, 48, 50]
                .iter()
                .position(|&n| n == note)
                .unwrap_or(0) as f32;
            let f = if elec {
                65.0 * 2f32.powf(idx * 0.42)
            } else {
                78.0 * 2f32.powf(idx * 0.33)
            };
            let f = var(f, 0.012);
            if elec {
                push(
                    &mut h,
                    (f * 1.5, f, 0.05, 1.0, if kit == 4 { 0.5 } else { 0.35 }),
                );
                h.noise = noise(0.1, 0.03, 2, 3000.0, 0.7);
                h.gain = 0.65;
            } else {
                let d = 0.55 - idx * 0.05;
                push(&mut h, (f * 1.18, f, 0.06, 1.0, d));
                push(&mut h, (f * 1.59 * 1.1, f * 1.59, 0.05, 0.4, d * 0.5));
                push(&mut h, (f * 2.14, f * 2.14, 0.05, 0.18, d * 0.3));
                h.click = (if brush { 0.1 } else { 0.25 + 0.4 * v }, 0.008, 2200.0);
                h.noise = noise(0.08 + 0.06 * v, 0.08, 2, 900.0, 0.6);
                h.gain = 0.75;
            }
            h.pan = (idx - 2.5) / 2.5 * -0.6;
        }
        // ------------------------------------------------------------------ hi-hats
        42 | 44 | 46 | 200 => {
            h.group = Group::HiHat;
            h.choke = 1;
            h.pan = 0.35;
            let t = match note {
                42 => 0.07,
                44 => 0.05,
                200 => 0.28,
                _ => 0.75,
            } * (0.9 + 0.2 * v);
            if elec {
                let (bp, hp) = if kit == 4 {
                    (10_000.0, 7000.0)
                } else {
                    (11_000.0, 8000.0)
                };
                h.metal = (0.7, t, 1.0 + 0.002 * rr[1], bp, hp);
                if kit != 4 {
                    h.noise = noise(0.3, t, 1, 9000.0, 0.7);
                }
                h.gain = if kit == 4 { 1.1 } else { 0.7 };
            } else {
                // two cymbals: a metal cluster high up plus "sizzle" noise; tip vs shank by velocity
                h.metal = (0.45, t, 1.9 + 0.02 * rr[1], 8500.0 + 2500.0 * v, 6000.0);
                h.noise = noise(0.35 + 0.25 * v, t * 0.9, 2, 7000.0 + 1500.0 * v, 0.7);
                h.modes = (10, 3200.0, 12000.0, 0.10 * v, t * 1.1, 11);
                if note == 44 {
                    // foot chick: the cymbals clap shut
                    h.noise2 = noise(0.4, 0.025, 2, 1500.0, 1.0);
                    h.click = (0.25, 0.006, 4000.0);
                }
                if brush {
                    h.noise.5 = 0.008;
                }
                h.gain = if note == 44 { 0.5 } else { 0.6 };
            }
        }
        // ------------------------------------------------------------------ cymbals
        49 | 57 | 52 | 55 => {
            h.group = Group::Cymbal;
            let (t, lo, amp) = match note {
                55 => (1.0, 1400.0, 0.8),
                52 => (2.0, 700.0, 1.0),
                57 => (2.6, 900.0, 1.0),
                _ => (2.4, 800.0, 1.0),
            };
            h.pan = if note == 57 { 0.5 } else { -0.45 };
            if elec {
                h.metal = (0.5 * amp, t * 0.7, 1.4, 7000.0, 4500.0);
                h.noise = noise(0.35, t * 0.6, 1, 6000.0, 0.6);
                h.gain = 0.4;
            } else {
                h.modes = (
                    MAXM,
                    lo,
                    14000.0,
                    0.13 * amp * (0.5 + 0.5 * v),
                    t,
                    note as u32 * 7 + (rr[2] * 3.0) as u32,
                );
                // the wash: broadband noise, brighter the harder it's hit, decaying with the
                // partials
                h.noise = noise(
                    0.55 * amp * (0.4 + 0.6 * v),
                    t * 0.85,
                    1,
                    6500.0 - 1800.0 * (1.0 - v),
                    0.45,
                );
                h.noise2 = noise(0.5 * v, 0.05, 1, 3000.0, 0.7); // stick attack
                if note == 52 {
                    h.drive = 0.6;
                }
                h.gain = 0.42;
            }
        }
        51 | 59 | 53 => {
            h.group = Group::Cymbal;
            h.pan = 0.55;
            let bell = note == 53;
            if elec {
                h.metal = (
                    0.45,
                    if bell { 0.9 } else { 1.2 },
                    if bell { 2.6 } else { 1.7 },
                    if bell { 3500.0 } else { 8000.0 },
                    if bell { 1500.0 } else { 4000.0 },
                );
                h.gain = 0.9;
            } else if bell {
                h.modes = (12, 700.0, 6000.0, 0.45, 2.6, 53);
                h.click = (0.3, 0.004, 5000.0);
                h.gain = 0.4;
            } else {
                // stick ping on the bow plus a soft wash
                h.modes = (
                    48,
                    2400.0,
                    12000.0,
                    0.16 + 0.07 * v,
                    2.2,
                    51 + (rr[2] * 2.0) as u32,
                );
                h.noise = noise(0.2 + 0.12 * v, 1.6, 1, 6500.0, 0.5);
                h.click = (0.35 * v, 0.003, 6000.0);
                h.gain = 0.38;
            }
        }
        // ------------------------------------------------------------------ percussion
        54 => {
            h.group = Group::Perc;
            h.modes = (10, 5500.0, 11000.0, 0.3, 0.3, 54);
            h.noise = noise(0.5, 0.18, 2, 8000.0, 1.0);
            h.gain = 0.4;
            h.pan = -0.3;
        }
        56 => {
            h.group = Group::Perc;
            if elec {
                h.metal = (0.0, 0.0, 1.0, 0.0, 0.0);
                push(&mut h, (540.0, 540.0, 0.01, 0.5, 0.3));
                push(&mut h, (800.0, 800.0, 0.01, 0.5, 0.25));
            } else {
                push(&mut h, (var(565.0, 0.01), 560.0, 0.005, 0.6, 0.35));
                push(&mut h, (var(845.0, 0.01), 845.0, 0.005, 0.4, 0.25));
                push(&mut h, (1360.0, 1360.0, 0.005, 0.25, 0.15));
                h.click = (0.3, 0.004, 3000.0);
            }
            h.drive = 0.5;
            h.gain = 0.4;
            h.pan = 0.3;
        }
        58 => {
            h.group = Group::Perc;
            h.noise = noise(0.4, 0.6, 2, 3000.0, 3.0);
            h.bursts = (8, 0.035);
            h.gain = 0.35;
        }
        60 | 61 | 62 | 63 | 64 | 65 | 66 | 86 | 87 => {
            // bongos, congas, timbales, surdo: membrane with a slap
            h.group = Group::Perc;
            let (f, t, slap) = match note {
                60 => (420.0, 0.18, 0.4),
                61 => (290.0, 0.22, 0.4),
                62 => (340.0, 0.12, 0.9), // mute conga
                63 => (330.0, 0.3, 0.5),
                64 => (230.0, 0.35, 0.4),
                65 => (520.0, 0.45, 0.6),
                66 => (390.0, 0.5, 0.6),
                86 => (82.0, 0.25, 0.2),
                _ => (82.0, 0.6, 0.2),
            };
            let f = var(f, 0.01);
            push(&mut h, (f * 1.1, f, 0.015, 1.0, t));
            push(&mut h, (f * 1.59, f * 1.59, 0.01, 0.3, t * 0.5));
            if note == 65 || note == 66 {
                h.modes = (6, f * 2.2, f * 9.0, 0.2, t, 65); // timbale shell ring
            }
            h.click = (slap * (0.4 + 0.6 * v), 0.006, 2500.0);
            h.gain = 0.5;
            h.pan = if note % 2 == 0 { 0.4 } else { -0.4 };
        }
        67 | 68 => {
            h.group = Group::Perc;
            let f = if note == 67 { 900.0 } else { 660.0 };
            push(&mut h, (f, f, 0.01, 0.5, 0.35));
            push(&mut h, (f * 2.76, f * 2.76, 0.01, 0.25, 0.2));
            h.click = (0.2, 0.003, 4000.0);
            h.gain = 0.35;
        }
        69 | 70 | 82 => {
            h.group = Group::Perc;
            let t = if note == 70 { 0.06 } else { 0.09 };
            h.noise = noise(0.7, t, 1, 6000.0, 0.8);
            h.noise.5 = 0.01 + 0.01 * rr[1].abs();
            h.gain = 0.35;
            h.pan = -0.5;
        }
        71 | 72 => {
            h.group = Group::Perc;
            let f = if note == 71 { 2400.0 } else { 2000.0 };
            push(
                &mut h,
                (f, f, 0.01, 0.3, if note == 71 { 0.12 } else { 0.4 }),
            );
            h.noise = noise(0.05, 0.2, 2, f, 4.0);
            h.gain = 0.3;
        }
        73 | 74 => {
            h.group = Group::Perc;
            h.noise = noise(0.5, 0.012, 2, 3500.0, 3.0);
            h.bursts = (if note == 73 { 4 } else { 10 }, 0.016);
            h.gain = 0.35;
        }
        75 | 76 | 77 | 85 | 201 => {
            h.group = Group::Perc;
            let (f, t) = match note {
                201 => (3300.0, 0.025),
                75 => (2500.0, 0.06),
                76 => (1250.0, 0.07),
                77 => (850.0, 0.08),
                _ => (2100.0, 0.03),
            };
            push(&mut h, (var(f, 0.01), f, 0.002, 0.7, t));
            push(&mut h, (f * 2.3, f * 2.3, 0.002, 0.2, t * 0.5));
            h.click = (0.4, 0.002, f);
            h.gain = 0.4;
            h.pan = 0.2;
        }
        78 | 79 => {
            h.group = Group::Perc;
            let f = if note == 78 { 700.0 } else { 450.0 };
            push(&mut h, (f * 0.7, f, 0.06, 0.5, 0.25));
            h.gain = 0.35;
        }
        80 | 81 | 83 | 84 => {
            h.group = Group::Perc;
            let t = match note {
                80 => 0.12,
                81 => 1.6,
                83 => 0.5,
                _ => 2.0,
            };
            h.modes = (8, 3000.0, 11000.0, 0.35, t, note as u32);
            h.click = (0.15, 0.002, 7000.0);
            h.gain = 0.3;
            h.pan = 0.45;
        }
        _ => return None,
    }
    Some(h)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DrumShared {
    rate: f32,
    kit: u8,
    gains: [f32; 6],
    tunes: [f32; 6],
    decays: [f32; 6],
    wires: f32,
    hat_tone: f32,
    vel_sens: f32,
    variation: f32,
    width: f32,
    punch: f32,
    tune_all: f32,
    use_pads: bool,
    pads: [Pad; 128],
    /// Per kit piece (see `drums_dkd`): own tune / decay / gain, bleed into other mics, whether
    /// the overhead mics hear it, which room it feeds (0 none, 1 A, 2 B).
    piece_tune: [f32; dkd::PIECES],
    piece_decay: [f32; dkd::PIECES],
    piece_gain: [f32; dkd::PIECES],
    leak_gain: [f32; dkd::PIECES],
    over_on: [bool; dkd::PIECES],
    room_sel: [u8; dkd::PIECES],
    /// The brush snare hand / mute state of the hit being started.
    brush: Option<dkd::BrushHit>,
}

impl DrumShared {
    fn new(rate: f32) -> DrumShared {
        DrumShared {
            rate,
            kit: 0,
            gains: [1.0; 6],
            tunes: [0.0; 6],
            decays: [1.0; 6],
            wires: 1.0,
            hat_tone: 0.0,
            vel_sens: 0.85,
            variation: 0.5,
            width: 0.6,
            punch: 0.3,
            tune_all: 0.0,
            use_pads: false,
            pads: [Pad::default(); 128],
            piece_tune: [0.0; dkd::PIECES],
            piece_decay: [1.0; dkd::PIECES],
            piece_gain: [1.0; dkd::PIECES],
            leak_gain: [0.0; dkd::PIECES],
            over_on: [true; dkd::PIECES],
            room_sel: [1; dkd::PIECES],
            brush: None,
        }
    }
    /// Kit, source note and pad for a played note.
    fn route(&self, note: u8) -> (u8, u8, Option<Pad>) {
        if self.use_pads {
            let p = self.pads[note as usize & 127];
            (p.kit, if p.src == 0 { note } else { p.src }, Some(p))
        } else {
            (self.kit, note, None)
        }
    }
}

fn gi(g: Group) -> usize {
    match g {
        Group::Kick => 0,
        Group::Snare => 1,
        Group::Tom => 2,
        Group::HiHat => 3,
        Group::Cymbal => 4,
        Group::Perc => 5,
    }
}

pub(crate) struct DrumVoice {
    on: bool,
    pub note: u8,
    hit: Hit,
    t: u32,
    ph: [f32; MAXT],
    tamp: [f32; MAXT],
    tdec: [f32; MAXT],
    glide: [f32; MAXT],
    tones_gt: [f32; MAXT],
    tf: [f32; MAXT],
    natk_step: f32,
    nlp: dsp::OnePole,
    nlp_on: bool,
    metal_inc: [f32; 6],
    nf: Svf,
    nf2: Svf,
    namp: f32,
    ndec: f32,
    natk: f32,
    n2amp: f32,
    n2dec: f32,
    cf: Svf,
    camp: f32,
    cdec: f32,
    mph: [f32; 6],
    mamp: f32,
    mdec: f32,
    mbp: Svf,
    mhp: Svf,
    modes: [Mode; MAXM],
    nmodes: usize,
    rng: Rng,
    gain: f32,
    pan_l: f32,
    pan_r: f32,
    drive: f32,
    fade: Fade,
    killing: bool,
    level: f32,
    burst_left: u8,
    burst_next: u32,
    burst_gap: u32,
    burst_amp: f32,
    pub choke: u8,
    /// Mic mix: the level the close + overhead microphones give together, the bleed of the other
    /// pieces' mics, the room this hit feeds, and what it sends there.
    oh_k: f32,
    leak_g: f32,
    room_to: u8,
    bleed: dsp::OnePole,
    send: [f32; CHUNK],
    send_ok: bool,
}

impl DrumVoice {
    fn new(seed: u32) -> DrumVoice {
        DrumVoice {
            on: false,
            note: 0,
            hit: Hit::default(),
            t: 0,
            ph: [0.0; MAXT],
            tamp: [0.0; MAXT],
            tdec: [0.0; MAXT],
            glide: [0.0; MAXT],
            tones_gt: [0.0; MAXT],
            tf: [0.0; MAXT],
            natk_step: 1.0,
            nlp: dsp::OnePole::default(),
            nlp_on: false,
            metal_inc: [0.0; 6],
            nf: Svf::default(),
            nf2: Svf::default(),
            namp: 0.0,
            ndec: 0.0,
            natk: 1.0,
            n2amp: 0.0,
            n2dec: 0.0,
            cf: Svf::default(),
            camp: 0.0,
            cdec: 0.0,
            mph: [0.0; 6],
            mamp: 0.0,
            mdec: 0.0,
            mbp: Svf::default(),
            mhp: Svf::default(),
            modes: [Mode::default(); MAXM],
            nmodes: 0,
            rng: Rng::new(seed),
            gain: 0.0,
            pan_l: 1.0,
            pan_r: 1.0,
            drive: 0.0,
            fade: Fade::default(),
            killing: false,
            level: 0.0,
            burst_left: 0,
            burst_next: 0,
            burst_gap: 0,
            burst_amp: 0.0,
            choke: 0,
            oh_k: 1.0,
            leak_g: 0.0,
            room_to: 1,
            bleed: dsp::OnePole::default(),
            send: [0.0; CHUNK],
            send_ok: false,
        }
    }

    fn setup(&mut self, note: u8, h: Hit, v: f32, sh: &DrumShared) {
        let rate = sh.rate;
        let g = gi(h.group);
        let pc = dkd::mic_piece(note).unwrap_or(9);
        let tune = dsp::semis(sh.tunes[g] + sh.tune_all + h.tune + sh.piece_tune[pc]);
        let dec = sh.decays[g] * sh.piece_decay[pc] * if h.decay > 0.0 { h.decay } else { 1.0 };
        self.hit = h;
        self.note = note;
        self.t = 0;
        for i in 0..h.ntones {
            let (f0, f1, gt, a, t60) = h.tones[i];
            self.tf[i] = f1 * tune;
            self.glide[i] = (f0 - f1) * tune;
            self.ph[i] = 0.0;
            self.tamp[i] = a;
            self.tdec[i] = dsp::t60_coef(t60 * dec, rate);
            self.tones_gt[i] = dsp::tau_coef(gt, rate);
        }
        let (na, nt, nm, nfq, nq, natk) = h.noise;
        self.namp = na * if g == 1 { sh.wires } else { 1.0 };
        self.ndec = dsp::t60_coef(nt * dec, rate);
        self.natk = if natk > 0.0 { 0.0 } else { 1.0 };
        self.natk_step = if natk > 0.0 { 1.0 / (natk * rate) } else { 1.0 };
        let hat = if g == 3 {
            dsp::semis(sh.hat_tone * 8.0)
        } else {
            1.0
        };
        self.nlp_on = h.noise_lp > 0.0;
        if self.nlp_on {
            self.nlp.lowpass_hz(h.noise_lp, rate);
            self.nlp.z = 0.0;
        }
        self.nf = Svf::new(mode_of(nm), (nfq * hat).min(rate * 0.45), nq, rate);
        let (n2a, n2t, n2m, n2f, n2q, _) = h.noise2;
        self.n2amp = n2a * if g == 1 { sh.wires } else { 1.0 };
        self.n2dec = dsp::t60_coef(n2t * dec, rate);
        self.nf2 = Svf::new(mode_of(n2m), (n2f * hat).min(rate * 0.45), n2q, rate);
        let (ca, ct, cfq) = h.click;
        self.camp = ca;
        self.cdec = dsp::t60_coef(ct, rate);
        self.cf = Svf::new(SvfMode::Band, cfq.min(rate * 0.45), 0.8, rate);
        let (ma, mt, mmul, mbp, mhp) = h.metal;
        self.mamp = ma;
        self.mdec = dsp::t60_coef(mt * dec, rate);
        for k in 0..6 {
            self.mph[k] = self.rng.unit();
        }
        self.metal_inc = [0.0; 6];
        for k in 0..6 {
            self.metal_inc[k] = METAL[k] * mmul * tune * hat / rate;
        }
        self.mbp = Svf::new(
            SvfMode::Band,
            (mbp * hat).clamp(100.0, rate * 0.45),
            1.2,
            rate,
        );
        self.mhp = Svf::new(
            SvfMode::High,
            (mhp * hat).clamp(100.0, rate * 0.45),
            0.7,
            rate,
        );
        let (mc, lo, hi, amp, t60, seed) = h.modes;
        self.nmodes = mc.min(MAXM);
        let mut r = Rng::new(seed.wrapping_add(12345));
        for k in 0..self.nmodes {
            // log-spaced, randomly scattered inharmonic partials; the highest die fastest
            let x = (k as f32 + 0.5 * r.unit()) / self.nmodes as f32;
            let f = lo * (hi / lo).powf(x) * tune * hat;
            let f = f.min(rate * 0.45);
            let t = t60 * dec * (1.0 - 0.6 * x) * (0.7 + 0.6 * r.unit());
            self.modes[k].tune(f, t, rate);
            // (cymbals and hats: the partials' energy rises toward 4-8 kHz, as a real cymbal's
            // does, instead of sitting in the low mids like a gong)
            let tilt = if matches!(h.group, Group::Cymbal | Group::HiHat) { (f / 4000.0).clamp(0.2, 1.4).powf(0.9) } else { 1.0 };
            let a = amp * tilt * (0.5 + r.unit()) / (self.nmodes as f32).sqrt();
            self.modes[k].strike(f, a * (if r.unit() > 0.5 { 1.0 } else { -1.0 }), rate);
        }
        let (bn, bs) = h.bursts;
        self.burst_left = bn.saturating_sub(1);
        self.burst_gap = (bs * rate) as u32;
        self.burst_next = self.burst_gap;
        self.burst_amp = self.namp;
        let vel_gain = (1.0 - sh.vel_sens) + sh.vel_sens * v.powf(1.6);
        // output trim per kit (levels pass: about −13 dBFS RMS on a groove, peaks under −1 dBFS)
        let kit_trim = match h.kit {
            4 => 1.85,
            5 | 6 => 1.95,
            // (acoustic kits: lowered 2.5 dB so a loud crash on a kick no longer clips the mix)
            _ => 1.0,
        };
        self.gain = h.gain * vel_gain * sh.gains[g] * sh.piece_gain[pc] * 0.55 * kit_trim;
        // the mics: without the overheads only the close mic is left (less level, narrower)
        let over = sh.over_on[pc];
        self.oh_k = if over { 1.0 } else { 1.0 - dkd::OVERHEAD_SHARE[g] };
        self.leak_g = sh.leak_gain[pc];
        self.room_to = sh.room_sel[pc];
        self.bleed.lowpass_hz(1200.0, rate);
        self.bleed.z = 0.0;
        let p = (h.pan * sh.width * if over { 1.0 } else { 0.35 }).clamp(-1.0, 1.0);
        self.pan_l = (1.0 - p).sqrt();
        self.pan_r = (1.0 + p).sqrt();
        self.drive = h.drive + sh.punch * if g <= 2 { 0.6 } else { 0.1 };
        self.choke = h.choke;
        self.killing = false;
        self.on = true;
        self.level = 1.0;
    }
}

fn mode_of(m: u8) -> SvfMode {
    match m {
        0 => SvfMode::Low,
        1 => SvfMode::High,
        _ => SvfMode::Band,
    }
}

impl Voice<DrumShared> for DrumVoice {
    fn start(&mut self, note: u8, velocity: u8, sh: &DrumShared, _ctl: &Ctl) {
        let v = velocity.max(1) as f32 / 127.0;
        let var = sh.variation;
        let rr = [
            self.rng.bipolar() * var,
            self.rng.bipolar() * var,
            self.rng.unit() * var * 3.0,
            self.rng.bipolar() * var,
        ];
        // round-robin also nudges the effective velocity a little
        let vv = (v * (1.0 + 0.06 * rr[3])).clamp(0.0, 1.0);
        let (kit, src, pad) = sh.route(note);
        if let Some(mut h) = build_hit(kit, src, vv, rr) {
            if let (Some(b), Group::Snare) = (sh.brush, h.group) {
                // brush snare: the hand pans and tunes it a little, a brush resting on the head
                // damps it; every hit varies a little
                let side = if b.hand == 1 { 1.0 } else { -1.0 };
                h.pan += 0.18 * side;
                h.tune += 0.15 * side;
                if b.hand == 0 && h.noise_lp == 0.0 {
                    h.noise_lp = 9000.0;
                }
                let base = if h.decay > 0.0 { h.decay } else { 1.0 };
                h.decay = base * dkd::mute_decay(b.active, b.passive) * (1.0 + 0.06 * rr[0]);
            }
            if let Some(p) = pad {
                h.tune += p.tune;
                h.decay = p.decay;
                h.gain *= p.gain;
                if p.pan != 0.0 {
                    h.pan = p.pan / sh.width.max(0.01);
                }
                h.choke = p.choke;
            }
            self.setup(note, h, vv, sh);
        } else {
            self.on = false;
        }
    }
    fn release(&mut self, _sh: &DrumShared, _ctl: &Ctl) {}
    fn kill(&mut self, rate: f32) {
        if self.on {
            self.killing = true;
            self.fade.start(0.008, rate);
        }
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32], sh: &DrumShared, ctl: &Ctl) {
        let rate = sh.rate;
        // (MPE: the pad's own pitch bend; the instrument-wide bend leaves drums alone)
        let nb = if ctl.note_bend != 0.0 { crate::dsp::semis(ctl.note_bend) } else { 1.0 };
        let nt = self.hit.ntones;
        let nm = self.nmodes;
        let mut peak = 0.0f32;
        let has_metal = self.mamp > 0.0;
        for i in 0..l.len() {
            let mut x = 0.0;
            for k in 0..nt {
                let f = (self.tf[k] + self.glide[k]) * nb;
                self.glide[k] *= self.tones_gt[k];
                self.ph[k] += f / rate;
                if self.ph[k] >= 1.0 {
                    self.ph[k] -= 1.0;
                }
                x += dsp::sin_cycles(self.ph[k]) * self.tamp[k];
                self.tamp[k] *= self.tdec[k];
            }
            if self.namp > 1e-6 || self.burst_left > 0 {
                if self.natk < 1.0 {
                    self.natk = (self.natk + self.natk_step).min(1.0);
                }
                let nz = self.nf.run(self.rng.bipolar());
                let nz = if self.nlp_on {
                    self.nlp.lp(nz) * 1.6
                } else {
                    nz
                };
                x += nz * self.namp * self.natk;
                self.namp *= self.ndec;
                if self.burst_left > 0 {
                    if self.burst_next == 0 {
                        self.namp = self.burst_amp * (0.8 + 0.2 * self.rng.unit());
                        self.burst_left -= 1;
                        self.burst_next =
                            (self.burst_gap as f32 * (0.85 + 0.3 * self.rng.unit())) as u32;
                    } else {
                        self.burst_next -= 1;
                    }
                }
            }
            if self.n2amp > 1e-6 {
                x += self.nf2.run(self.rng.bipolar()) * self.n2amp;
                self.n2amp *= self.n2dec;
            }
            if self.camp > 1e-6 {
                let e = if self.t < 2 { 3.0 } else { 0.0 };
                x += self.cf.run(self.rng.bipolar() + e) * self.camp;
                self.camp *= self.cdec;
            }
            if has_metal && self.mamp > 1e-6 {
                let mut m = 0.0;
                for k in 0..6 {
                    let dt = self.metal_inc[k];
                    self.mph[k] += dt;
                    if self.mph[k] >= 1.0 {
                        self.mph[k] -= 1.0;
                    }
                    // band-limited square (polyBLEP at both edges): no aliased overtones folding
                    // back as harsh inharmonic tones
                    let ph = self.mph[k];
                    let mut sq = if ph < 0.5 { 1.0 } else { -1.0 };
                    sq += blep(ph, dt);
                    sq -= blep((ph + 0.5).fract(), dt);
                    m += sq;
                }
                x += self.mhp.run(self.mbp.run(m * 0.25)) * self.mamp;
                self.mamp *= self.mdec;
            }
            if nm > 0 {
                let mut s = 0.0;
                for md in &mut self.modes[..nm] {
                    s += md.next();
                }
                x += s;
            }
            if self.drive > 0.0 {
                let d = 1.0 + 3.0 * self.drive;
                x = dsp::soft_clip(x * d) / d.sqrt();
            }
            let mut g = self.gain;
            if self.killing {
                g *= self.fade.next();
            }
            let y = x * g;
            peak = peak.max(y.abs());
            let yo = y * self.oh_k;
            let (mut ol, mut or) = (yo * self.pan_l, yo * self.pan_r);
            if self.leak_g > 0.0 {
                // the other pieces' mics hear this hit a little, duller
                let b = self.bleed.lp(y) * self.leak_g;
                ol += b;
                or += b;
            }
            l[i] += ol;
            r[i] += or;
            self.send[i] = if self.room_to > 0 { 0.5 * (ol + or) } else { 0.0 };
            self.t += 1;
        }
        self.send_ok = true;
        self.level = peak;
        let done = self.t > (rate * 0.05) as u32 && peak < 1e-5 && self.burst_left == 0;
        if done || (self.killing && self.fade.gain <= 0.0) || self.t > (rate * 12.0) as u32 {
            self.on = false;
        }
    }
    fn active(&self) -> bool {
        self.on
    }
    fn level(&self) -> f32 {
        self.level
    }
}

/// The Studio Drum Kit's parameters with the kit pieces' own (`drums_dkd`).
pub fn all_params() -> &'static [Param] {
    static P: std::sync::OnceLock<Vec<Param>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let mut v = PARAMS.to_vec();
        v.extend(dkd::extra_params());
        v
    })
}

pub struct StudioDrumKit {
    /// The Multi Output instance: each kit piece group on its own output (MULTI_OUTPUTS).
    multi: bool,
    /// Kit pieces swapped in from other kits (the pads say which).
    pieces: bool,
    /// Room B (a larger, darker room); Room A is `room`.
    room_b: Room,
    circles: dkd::Circles,
    /// Which Snare Center Mute keys are held (C#0 left, D#0 right).
    mute_held: [bool; 2],
    /// The last brush snare tap: (hand, time in seconds of playing).
    last_tap: Option<(u8, f64)>,
    clock: f64,
    room_b_ringing: bool,
    room_b_last: f64,
    tr: Transport,
    blk_pos: usize,
    free_beats: f64,
    bar_beats: f64,
    params: Params,
    poly: Poly<DrumVoice>,
    ch: Channel,
    sh: DrumShared,
    room: Room,
    rate: f32,
    /// The mod wheel and hi-hat pedal (CC4) as last received (Input Mapping).
    modwheel: u8,
    pedal: u8,
}

impl StudioDrumKit {
    pub fn new(rate: f32) -> StudioDrumKit {
        dsp::warm_tables();
        let mut seed = 1000;
        let mut k = StudioDrumKit {
            multi: false,
            pieces: false,
            room_b: {
                let mut r = Room::new(rate, 0.9);
                r.feedback = 0.8;
                r.damp = 0.55;
                r
            },
            circles: dkd::Circles::new(rate),
            mute_held: [false; 2],
            last_tap: None,
            clock: 0.0,
            room_b_ringing: false,
            room_b_last: 0.0,
            tr: Transport::default(),
            blk_pos: 0,
            free_beats: 0.0,
            bar_beats: 4.0,
            params: Params::new(all_params()),
            poly: Poly::new(48, || {
                seed += 101;
                DrumVoice::new(seed)
            }).tilted(),
            ch: Channel::new(rate),
            sh: DrumShared::new(rate),
            room: Room::new(rate, 0.45),
            rate,
            modwheel: 0,
            pedal: 0,
        };
        k.poly.retrigger_kills = false;
        k.room.feedback = 0.72;
        k.room.damp = 0.35;
        k.update();
        k
    }
    /// Drum Machine Designer mode: every note plays its pad's kit/source/tuning.
    pub fn set_pads(&mut self, pads: &[Pad; 128]) {
        self.sh.pads = *pads;
        self.sh.use_pads = true;
    }
    /// Stops the hits of an exclusive (choke) group, except on `except`'s key.
    pub fn choke_group(&mut self, group: u8, except: u8) {
        for v in &mut self.poly.voices {
            if v.on && v.choke == group && v.note != except {
                v.kill(self.rate);
            }
        }
    }
    /// Selects a kit by index (see `KITS`).
    pub fn with_kit(rate: f32, kit: u8) -> StudioDrumKit {
        let mut k = StudioDrumKit::new(rate);
        k.set(0, kit as f32);
        k
    }
    fn p(&self, id: u32) -> f32 {
        self.params.get(id)
    }
    fn update(&mut self) {
        self.sh.kit = self.p(0).round() as u8;
        let db = lg_dsp::db_to_gain;
        self.sh.gains = [
            db(self.p(2)),
            db(self.p(5)),
            db(self.p(9)),
            db(self.p(12)),
            db(self.p(15)),
            db(self.p(17)),
        ];
        self.sh.tunes = [self.p(3), self.p(6), self.p(10), self.p(30), self.p(31), self.p(32)];
        self.sh.decays = [
            self.p(4),
            self.p(7),
            self.p(11),
            self.p(14),
            self.p(16),
            self.p(33),
        ];
        // kit pieces from other kits (Drum Kit Designer): every note of the piece plays that kit
        let pieces: [u8; 6] = std::array::from_fn(|k| self.p(24 + k as u32).round() as u8);
        // (each piece's own exchange wins over its group's)
        let own: [u8; dkd::PIECES] = std::array::from_fn(|k| self.p(dkd::PIECE_EXCH + k as u32).round() as u8);
        if pieces.iter().any(|&x| x > 0) || own.iter().any(|&x| x > 0) {
            let mut pads = [Pad::default(); 128];
            for n in 0..128u8 {
                let g = piece_of(n).map(|g| g as usize).unwrap_or(5);
                let mp = dkd::mic_piece(n);
                let choice = match mp {
                    Some(m) if own[m] > 0 => own[m],
                    _ => pieces[g],
                };
                let kit = if choice > 0 { choice - 1 } else { self.sh.kit };
                pads[n as usize] = Pad { kit, src: n, ..Pad::default() };
            }
            self.sh.pads = pads;
            self.sh.use_pads = true;
            self.pieces = true;
        } else if self.pieces {
            self.sh.use_pads = false;
            self.pieces = false;
        }
        // per piece: own tune / decay / gain, and the mic switches of miked kits
        let multi = dkd::is_multichannel(self.sh.kit);
        let db = lg_dsp::db_to_gain;
        for k in 0..dkd::PIECES {
            let kk = k as u32;
            self.sh.piece_tune[k] = self.p(dkd::PIECE_TUNE + kk);
            self.sh.piece_decay[k] = self.p(dkd::PIECE_DAMP + kk);
            self.sh.piece_gain[k] = db(self.p(dkd::PIECE_GAIN + kk));
            self.sh.over_on[k] = !multi || self.p(dkd::PIECE_OVER + kk) >= 0.5;
            self.sh.room_sel[k] = if multi { self.p(dkd::PIECE_ROOM + kk).round() as u8 } else { 1 };
        }
        for k in 0..dkd::PIECES {
            // a piece's hits are heard in the mics of the other pieces that have Leak on
            let n = (0..dkd::PIECES).filter(|&q| q != k && multi && self.p(dkd::PIECE_LEAK + q as u32) >= 0.5).count();
            self.sh.leak_gain[k] = 0.015 * n as f32;
        }
        self.sh.wires = self.p(8);
        self.sh.hat_tone = self.p(13);
        self.sh.vel_sens = self.p(19);
        self.sh.variation = self.p(20);
        self.sh.width = self.p(21);
        self.sh.tune_all = self.p(22);
        self.sh.punch = self.p(23);
    }
}

impl Plugin for StudioDrumKit {
    fn params(&self) -> &[Param] {
        all_params()
    }
    fn get(&self, id: u32) -> f32 {
        self.params.get(id)
    }
    fn set(&mut self, id: u32, v: f32) {
        if self.params.set(id, v) {
            self.update();
        }
    }
    fn reset(&mut self) {
        for v in &mut self.poly.voices {
            v.on = false;
        }
        self.room.reset();
        self.room_b.reset();
        self.circles.reset();
        self.mute_held = [false; 2];
        self.ch.reset();
    }
    fn tail(&self) -> f32 {
        3.0
    }
}

impl StudioDrumKit {
    /// Whether the snare Drum Kit Designer plays now is a brush snare (the Brush Kit's, or the
    /// Brush Kit's piece exchanged in): the left / right hand, mute and circle logic is on.
    pub fn brush_snare(&self) -> bool {
        let own = self.p(dkd::PIECE_EXCH + 1).round() as u8;
        let grp = self.p(25).round() as u8;
        let choice = if own > 0 { own } else { grp };
        if choice > 0 { choice == 5 - 1 } else { self.sh.kit == 3 }
    }
    /// The Snare Center Mute keys held: (left, right) — the brush resting on the head.
    pub fn brush_mutes(&self) -> [bool; 2] {
        self.mute_held
    }
    /// How loud the brush circle of a hand is right now (0 when it waits or isn't held).
    pub fn circle_level(&self, hand: u8) -> f32 {
        self.circles.level(hand)
    }
    /// The project's beats in a bar (the circles loop once per bar).
    pub fn set_meter(&mut self, beats_per_bar: f64) {
        self.bar_beats = beats_per_bar.max(1.0);
    }
    fn bar_frac_now(&self) -> f64 {
        let bpm = if self.tr.bpm > 0.0 { self.tr.bpm } else { 120.0 };
        let b = if self.tr.playing { self.tr.beats + self.blk_pos as f64 * bpm / 60.0 / self.rate as f64 } else { self.free_beats };
        let bar = b / self.bar_beats;
        bar - bar.floor()
    }
    fn play(&mut self, pitch: u8, velocity: u8, chan: u8) {
        if velocity == 0 {
            return;
        }
        let pitch = map_input(self.p(INPUT_MAPPING).round() as u8, pitch, self.modwheel, self.pedal);
        let mut pitch = pitch;
        if self.brush_snare() {
            let frac = self.bar_frac_now();
            match pitch {
                dkd::CIRCLE_LEFT | dkd::CIRCLE_RIGHT => {
                    self.circles.start(if pitch == dkd::CIRCLE_LEFT { 0 } else { 1 }, velocity, frac);
                    return;
                }
                dkd::MUTE_LEFT | dkd::MUTE_RIGHT => {
                    // Snare Center Mute: a tap that keeps the brush on the head
                    let hand = if pitch == dkd::MUTE_LEFT { 0 } else { 1 };
                    self.mute_held[hand] = true;
                    self.circles.restart(hand as u8, frac);
                    self.last_tap = Some((hand as u8, self.clock));
                    self.sh.brush = Some(dkd::BrushHit { hand: hand as u8, active: true, passive: self.mute_held[1 - hand] });
                    self.play_hit(38, velocity);
                    self.sh.brush = None;
                    return;
                }
                37 | 38 | 40 => {
                    let hand = dkd::choose_hand(chan, self.last_tap, self.clock);
                    self.last_tap = Some((hand, self.clock));
                    let h = hand as usize;
                    self.circles.restart(hand, frac);
                    self.sh.brush = Some(dkd::BrushHit { hand, active: self.mute_held[h], passive: self.mute_held[1 - h] });
                    self.play_hit(pitch, velocity);
                    self.sh.brush = None;
                    return;
                }
                _ => {}
            }
        }
        pitch = pitch.min(127);
        self.play_hit(pitch, velocity);
    }
    fn play_hit(&mut self, pitch: u8, velocity: u8) {
        let rate = self.rate;
        let (kit, src, pad) = self.sh.route(pitch);
        let probe = build_hit(kit, src, 0.5, [0.0; 4]);
        let Some(mut probe) = probe else { return };
        if let Some(p) = pad {
            probe.choke = p.choke;
        }
        // choke group (closed/pedal hat cuts the open hat) and at most 3 overlapping hits per note
        let mut same = 0;
        let mut oldest: Option<usize> = None;
        for (i, v) in self.poly.voices.iter_mut().enumerate() {
            if !v.on || v.killing {
                continue;
            }
            if probe.choke != 0 && v.choke == probe.choke && v.note != pitch {
                v.kill(rate);
            } else if v.note == pitch {
                same += 1;
                oldest = Some(i);
                let _ = i;
            }
        }
        if same >= 3 {
            if let Some(i) = oldest {
                self.poly.voices[i].kill(rate);
            }
        }
        self.poly.note_on(pitch, velocity, &self.sh, &self.ch.ctl);
        // the extended parameters' gain sliders (Shaker, Tambourine, Claps, Cowbell, Sticks)
        if let Some(k) = extra_of(pitch) {
            let g = lg_dsp::db_to_gain(self.p(EXTRA_GAIN + k as u32));
            for v in self.poly.voices.iter_mut().filter(|v| v.on && v.note == pitch && v.t == 0) {
                v.gain *= g;
            }
        }
    }
}

impl Instrument for StudioDrumKit {
    fn note_on(&mut self, pitch: u8, velocity: u8) {
        self.play(pitch, velocity, 0);
    }
    fn note_on_ch(&mut self, channel: u8, pitch: u8, velocity: u8) {
        // (MPE: the pad voice keeps its member channel: its own bend, pressure and CC 74)
        self.poly.mpe.cur = channel;
        self.play(pitch, velocity, channel);
        self.poly.mpe.cur = crate::poly::NO_CH;
    }
    fn note_off_ch(&mut self, channel: u8, pitch: u8) {
        self.poly.mpe.cur = channel;
        self.note_off(pitch);
        self.poly.mpe.cur = crate::poly::NO_CH;
    }
    fn pitch_bend_ch(&mut self, ch: u8, value: i16) {
        if !self.poly.mpe.bend(ch, value) {
            self.pitch_bend(value)
        }
    }
    fn pressure_ch(&mut self, ch: u8, value: u8) {
        if !self.poly.mpe.pressure(ch, value) {
            self.pressure(value)
        }
    }
    fn controller_ch(&mut self, ch: u8, cc: u8, value: u8) {
        if !self.poly.mpe.controller(ch, cc, value) {
            self.controller(cc, value)
        }
    }
    fn mpe_zones(&mut self, zones: lg_dsp::mpe::Zones) {
        self.poly.mpe.set_zones(zones)
    }
    fn takes_mpe(&self) -> bool {
        true
    }
    // (lift: the kit's hits are one-shots that ignore the key-up: nothing for it to act on)
    fn set_transport(&mut self, t: Transport) {
        self.tr = t;
        self.blk_pos = 0;
    }
    fn note_off(&mut self, pitch: u8) {
        let pitch = map_input(self.p(INPUT_MAPPING).round() as u8, pitch, self.modwheel, self.pedal);
        if self.brush_snare() {
            match pitch {
                dkd::CIRCLE_LEFT => return self.circles.stop(0),
                dkd::CIRCLE_RIGHT => return self.circles.stop(1),
                dkd::MUTE_LEFT => return self.mute_held[0] = false,
                dkd::MUTE_RIGHT => return self.mute_held[1] = false,
                _ => {}
            }
        }
        self.poly.note_off(pitch, &self.sh, &self.ch.ctl);
    }
    fn controller(&mut self, cc: u8, value: u8) {
        match cc {
            1 => self.modwheel = value,
            4 => self.pedal = value,
            _ => {}
        }
        // CC4 (hi-hat pedal) opens/closes: below 64 counts as a closed hat for choking purposes
        if cc == 120 {
            for v in &mut self.poly.voices {
                v.kill(self.rate);
            }
            return;
        }
        let _ = self.ch.cc(cc, value);
    }
    fn pitch_bend(&mut self, value: i16) {
        self.ch.set_bend(value);
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn extra_outputs(&self) -> Vec<String> {
        MULTI_OUTPUTS[1..].iter().map(|s| s.to_string()).collect()
    }
    fn set_multi_output(&mut self, on: bool) {
        self.multi = on;
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.render_outs(left, right, &mut []);
    }
    fn render_outs(&mut self, left: &mut [f32], right: &mut [f32], extra: &mut [(Vec<f32>, Vec<f32>)]) {
        let n = left.len().min(right.len());
        let mut sl = [0.0f32; CHUNK];
        let mut sr = [0.0f32; CHUNK];
        let (gl, gr) = self.ch.out_gains();
        let vol = lg_dsp::db_to_gain(self.p(1));
        let room = self.p(18);
        let mut pos = 0;
        while pos < n {
            let m = (n - pos).min(CHUNK);
            sl[..m].fill(0.0);
            sr[..m].fill(0.0);
            if self.multi && !extra.is_empty() {
                // (Multi Output: each piece group on its own output, the rooms and the brush
                // circles on the main one; the extras take the kit's level below)
                let (sh, ctl) = (&self.sh, &self.ch.ctl);
                for v in &mut self.poly.voices {
                    if !v.active() {
                        continue;
                    }
                    let o = output_of(v.hit.group);
                    match extra.get_mut(o.wrapping_sub(1)) {
                        Some((a, b)) if o > 0 && a.len() >= pos + m && b.len() >= pos + m => v.render(&mut a[pos..pos + m], &mut b[pos..pos + m], sh, ctl),
                        _ => v.render(&mut sl[..m], &mut sr[..m], sh, ctl),
                    }
                }
            } else {
                self.poly
                    .render(&mut sl[..m], &mut sr[..m], &self.sh, &self.ch.ctl);
            }
            // the rooms hear only the pieces that feed them (Room A, Room B, or neither)
            let mut sa = [0.0f32; CHUNK];
            let mut sb = [0.0f32; CHUNK];
            let mut any_b = false;
            for v in self.poly.voices.iter_mut().filter(|v| v.send_ok) {
                v.send_ok = false;
                match v.room_to {
                    1 => (0..m).for_each(|i| sa[i] += v.send[i]),
                    2 => {
                        any_b = true;
                        (0..m).for_each(|i| sb[i] += v.send[i]);
                    }
                    _ => {}
                }
            }
            if room > 0.0 {
                let (mut wl, mut wr) = (sa, sa);
                self.room.process(&mut wl[..m], &mut wr[..m], room);
                for i in 0..m {
                    sl[i] += wl[i] - sa[i];
                    sr[i] += wr[i] - sa[i];
                }
                if any_b || self.room_b_ringing {
                    let (mut bl, mut br) = (sb, sb);
                    self.room_b.process(&mut bl[..m], &mut br[..m], room);
                    for i in 0..m {
                        sl[i] += bl[i] - sb[i];
                        sr[i] += br[i] - sb[i];
                    }
                    self.room_b_ringing = any_b || self.room_b_ringing && self.clock - self.room_b_last < 6.0;
                    if any_b {
                        self.room_b_last = self.clock;
                    }
                }
            }
            // the brush circles loop in time with the project (once a bar)
            if self.circles.held(0) || self.circles.held(1) {
                let bpm = if self.tr.bpm > 0.0 { self.tr.bpm } else { 120.0 };
                let (tr, k, bar_beats, blk, free0, playing) = (self.tr.beats, bpm / 60.0 / self.rate as f64, self.bar_beats, self.blk_pos + pos, self.free_beats, self.tr.playing);
                let at = move |i: usize| if playing { (tr + (blk + i) as f64 * k) / bar_beats } else { (free0 + i as f64 * k) / bar_beats };
                self.circles.render(&mut sl[..m], &mut sr[..m], self.mute_held, at);
            }
            self.clock += m as f64 / self.rate as f64;
            if !self.tr.playing {
                self.free_beats += m as f64 * (if self.tr.bpm > 0.0 { self.tr.bpm } else { 120.0 }) / 60.0 / self.rate as f64;
            }
            for i in 0..m {
                left[pos + i] += sl[i] * gl * vol;
                right[pos + i] += sr[i] * gr * vol;
            }
            pos += m;
        }
        if self.multi {
            for (a, b) in extra.iter_mut() {
                a.iter_mut().take(n).for_each(|x| *x *= gl * vol);
                b.iter_mut().take(n).for_each(|x| *x *= gr * vol);
            }
        }
        self.blk_pos += n;
    }
}

impl StudioDrumKit {
    /// Main keeps the full mix. Each dry hit is also added to its jdrummer multi-out group.
    pub fn render_fanout(&mut self, left: &mut [f32], right: &mut [f32], groups: &mut [(Vec<f32>, Vec<f32>)]) {
        let n = left.len().min(right.len());
        let mut sl = [0.0f32; CHUNK];
        let mut sr = [0.0f32; CHUNK];
        let (gl, gr) = self.ch.out_gains();
        let vol = lg_dsp::db_to_gain(self.p(1));
        let room = self.p(18);
        let mut pos = 0;
        while pos < n {
            let m = (n - pos).min(CHUNK);
            sl[..m].fill(0.0);
            sr[..m].fill(0.0);
            let (sh, ctl) = (&self.sh, &self.ch.ctl);
            self.poly.render_each(m, sh, ctl, |v, vl, vr| {
                for i in 0..m {
                    sl[i] += vl[i];
                    sr[i] += vr[i];
                }
                add_group(groups, output_group_for_note(v.note), pos, vl, vr, gl * vol, gr * vol);
            });
            let mut sa = [0.0f32; CHUNK];
            let mut sb = [0.0f32; CHUNK];
            let mut any_b = false;
            for v in self.poly.voices.iter_mut().filter(|v| v.send_ok) {
                v.send_ok = false;
                match v.room_to {
                    1 => (0..m).for_each(|i| sa[i] += v.send[i]),
                    2 => {
                        any_b = true;
                        (0..m).for_each(|i| sb[i] += v.send[i]);
                    }
                    _ => {}
                }
            }
            if room > 0.0 {
                let (mut wl, mut wr) = (sa, sa);
                self.room.process(&mut wl[..m], &mut wr[..m], room);
                for i in 0..m {
                    sl[i] += wl[i] - sa[i];
                    sr[i] += wr[i] - sa[i];
                }
                if any_b || self.room_b_ringing {
                    let (mut bl, mut br) = (sb, sb);
                    self.room_b.process(&mut bl[..m], &mut br[..m], room);
                    for i in 0..m {
                        sl[i] += bl[i] - sb[i];
                        sr[i] += br[i] - sb[i];
                    }
                    self.room_b_ringing = any_b || self.room_b_ringing && self.clock - self.room_b_last < 6.0;
                    if any_b {
                        self.room_b_last = self.clock;
                    }
                }
            }
            if self.circles.held(0) || self.circles.held(1) {
                let bpm = if self.tr.bpm > 0.0 { self.tr.bpm } else { 120.0 };
                let (tr, k, bar_beats, blk, free0, playing) = (self.tr.beats, bpm / 60.0 / self.rate as f64, self.bar_beats, self.blk_pos + pos, self.free_beats, self.tr.playing);
                let at = move |i: usize| if playing { (tr + (blk + i) as f64 * k) / bar_beats } else { (free0 + i as f64 * k) / bar_beats };
                self.circles.render(&mut sl[..m], &mut sr[..m], self.mute_held, at);
            }
            self.clock += m as f64 / self.rate as f64;
            if !self.tr.playing {
                self.free_beats += m as f64 * (if self.tr.bpm > 0.0 { self.tr.bpm } else { 120.0 }) / 60.0 / self.rate as f64;
            }
            for i in 0..m {
                left[pos + i] += sl[i] * gl * vol;
                right[pos + i] += sr[i] * gr * vol;
            }
            pos += m;
        }
        self.blk_pos += n;
    }
}

/// Drum Kit Designer's Multi Output instance: the main output (rooms, everything not routed)
/// and an output per kit piece group.
pub const MULTI_OUTPUTS: [&str; 7] = ["Main", "Kick", "Snare", "Toms", "Hi-Hat", "Cymbals", "Percussion"];

/// The output (index into MULTI_OUTPUTS) a kit piece group plays on in the Multi Output instance.
pub fn output_of(g: Group) -> usize {
    match g {
        Group::Kick => 1,
        Group::Snare => 2,
        Group::Tom => 3,
        Group::HiHat => 4,
        Group::Cymbal => 5,
        Group::Perc => 6,
    }
}

#[cfg(test)]
mod multi_output_tests {
    use super::*;

    #[test]
    fn multi_output_puts_the_kick_on_its_own_output() {
        let mut k = StudioDrumKit::new(48000.0);
        k.set_multi_output(true);
        let names = k.extra_outputs();
        assert_eq!(names[0], "Kick");
        k.note_on(36, 120);
        let (mut l, mut r) = (vec![0.0; 2048], vec![0.0; 2048]);
        let mut extra: Vec<(Vec<f32>, Vec<f32>)> = names.iter().map(|_| (vec![0.0; 2048], vec![0.0; 2048])).collect();
        k.render_outs(&mut l, &mut r, &mut extra);
        let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        assert!(e(&extra[0].0) > 1e-4, "the kick on its output");
        assert!(e(&extra[1].0) < 1e-9, "nothing on the snare's");
    }
}

#[cfg(test)]
mod input_mapping_tests {
    use super::*;

    fn peak_of(k: &mut StudioDrumKit, note: u8) -> f32 {
        k.reset();
        k.note_on(note, 110);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        k.render(&mut l, &mut r);
        l.iter().fold(0.0f32, |a, v| a.max(v.abs()))
    }

    #[test]
    fn gm_mod_wheel_opens_the_hi_hat() {
        assert_eq!(map_input(0, 46, 0, 0), 46);
        assert_eq!(map_input(1, 46, 0, 0), 42);
        assert_eq!(map_input(1, 42, 64, 0), 33);
        assert_eq!(map_input(1, 42, 127, 0), 46);
        assert_eq!(map_input(1, 44, 127, 0), 44, "the pedal stays the pedal");
        assert_eq!(map_input(1, 38, 127, 0), 38);
    }

    #[test]
    fn v_drum_triggers_and_pedal() {
        assert_eq!(map_input(2, 55, 0, 0), 49);
        assert_eq!(map_input(2, 59, 0, 0), 51);
        assert_eq!(map_input(2, 26, 0, 0), 46, "open edge, pedal up");
        assert_eq!(map_input(2, 46, 0, 127), 42, "pedal down closes");
        assert_eq!(map_input(2, 22, 0, 60), 33);
    }

    #[test]
    fn extra_gain_sliders_change_their_pieces_only() {
        let mut k = StudioDrumKit::new(48_000.0);
        k.set(20, 0.0);
        let tamb = peak_of(&mut k, 54);
        let snare = peak_of(&mut k, 38);
        k.set(EXTRA_GAIN + 1, -12.0);
        let quiet = peak_of(&mut k, 54);
        assert!(quiet < tamb * 0.4 && quiet > 0.0, "{quiet} vs {tamb}");
        assert!((peak_of(&mut k, 38) - snare).abs() < snare * 0.2);
        // sticks have their own sound now and a slider
        assert!(peak_of(&mut k, 31) > 0.0);
        assert!(kit_has_extra(0, 4) && kit_has_extra(0, 2));
    }

    #[test]
    fn mod_wheel_mapping_through_the_instrument() {
        let mut k = StudioDrumKit::new(48_000.0);
        k.set(INPUT_MAPPING, 1.0);
        k.controller(1, 127);
        k.note_on(42, 100);
        assert!(k.poly.voices.iter().any(|v| v.on && v.note == 46));
    }
}

#[cfg(test)]
mod dkd_tests {
    use super::*;
    use crate::drums_dkd as dkd;

    fn hit(k: &mut StudioDrumKit, ch: u8, note: u8, secs: f32) -> (Vec<f32>, Vec<f32>) {
        k.note_on_ch(ch, note, 110);
        let n = (48_000.0 * secs) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        for c in 0..n / 480 {
            let (a, b) = (c * 480, (c + 1) * 480);
            k.render(&mut l[a..b], &mut r[a..b]);
        }
        (l, r)
    }
    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }
    fn fresh(kit: u8) -> StudioDrumKit {
        let mut k = StudioDrumKit::with_kit(48_000.0, kit);
        k.set(20, 0.0);
        k
    }

    #[test]
    fn overheads_switch_removes_the_overhead_mics() {
        let mut k = fresh(0);
        k.set(18, 0.0);
        let on = energy(&hit(&mut k, 0, 49, 0.5).0);
        k.reset();
        k.set(dkd::PIECE_OVER + 6, 0.0);
        let off = energy(&hit(&mut k, 0, 49, 0.5).0);
        assert!(off < on * 0.3, "{off} vs {on}");
        // the electronic kits have no mics: the switch does nothing
        let mut e = fresh(4);
        e.set(18, 0.0);
        let a = energy(&hit(&mut e, 0, 49, 0.3).0);
        e.reset();
        e.set(dkd::PIECE_OVER + 6, 0.0);
        let b = energy(&hit(&mut e, 0, 49, 0.3).0);
        assert!((a - b).abs() < a * 0.15, "{a} vs {b}");
    }

    #[test]
    fn leak_switch_changes_the_bleed_of_the_other_pieces() {
        let mut k = fresh(0);
        k.set(18, 0.0);
        let on = energy(&hit(&mut k, 0, 38, 0.4).0);
        k.reset();
        for p in 0..dkd::PIECES as u32 {
            k.set(dkd::PIECE_LEAK + p, 0.0);
        }
        let off = energy(&hit(&mut k, 0, 38, 0.4).0);
        assert!(on > off * 1.005, "{on} vs {off}");
    }

    #[test]
    fn room_switch_chooses_room_a_b_or_off() {
        let tail = |sel: f32| {
            let mut k = fresh(0);
            k.set(18, 0.8);
            k.set(dkd::PIECE_ROOM + 1, sel);
            let (l, _) = hit(&mut k, 0, 38, 1.5);
            energy(&l[24_000..])
        };
        let (off, a, b) = (tail(0.0), tail(1.0), tail(2.0));
        assert!(a > off * 1.2 && b > off * 1.2, "{off} {a} {b}");
        assert!((a - b).abs() > a * 0.02, "rooms A and B differ: {a} {b}");
    }

    #[test]
    fn a_tom_has_its_own_tune_and_gain_and_all_moves_them_together() {
        let mut k = fresh(0);
        k.set(18, 0.0);
        let t1 = energy(&hit(&mut k, 0, 48, 0.4).0);
        let t2 = energy(&hit(&mut k, 0, 45, 0.4).0);
        k.reset();
        k.set(dkd::PIECE_GAIN + 2, -12.0);
        let t1q = energy(&hit(&mut k, 0, 48, 0.4).0);
        let t2s = energy(&hit(&mut k, 0, 45, 0.4).0);
        assert!(t1q < t1 * 0.1);
        assert!((t2s - t2).abs() < t2 * 0.3, "tom 2 stays");
        k.reset();
        k.set(9, -12.0); // the All tab (the group's level)
        let t2g = energy(&hit(&mut k, 0, 45, 0.4).0);
        assert!(t2g < t2s * 0.3);
    }

    #[test]
    fn a_piece_can_be_exchanged_on_its_own() {
        let mut k = fresh(0);
        k.set(18, 0.0);
        let a = hit(&mut k, 0, 38, 0.3).0;
        k.reset();
        k.set(dkd::PIECE_EXCH + 1, 3.0); // the Heavy Kit's snare
        let b = hit(&mut k, 0, 38, 0.3).0;
        assert!(a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f32>() > 1.0);
        // the kick stays the kit's own
        k.reset();
        let c = hit(&mut k, 0, 36, 0.2).0;
        let mut k0 = fresh(0);
        k0.set(18, 0.0);
        let d = hit(&mut k0, 0, 36, 0.2).0;
        assert!((energy(&c) - energy(&d)).abs() < energy(&d) * 0.15, "the kick is the kit's own");
    }

    fn lr(k: &mut StudioDrumKit, ch: u8) -> (f32, f32) {
        k.reset();
        k.last_tap = None;
        let (l, r) = hit(k, ch, 38, 0.3);
        (energy(&l), energy(&r))
    }

    #[test]
    fn brush_snare_hands_follow_the_midi_channel() {
        let mut k = fresh(3);
        k.set(18, 0.0);
        let (l2, r2) = lr(&mut k, 1); // channel 2: right hand
        let (l3, r3) = lr(&mut k, 2); // channel 3: left hand
        assert!(r2 / l2 > r3 / l3 * 1.1, "{} {}", r2 / l2, r3 / l3);
        // channel 1: right first, then a rapid tap uses the left
        k.reset();
        k.last_tap = None;
        hit(&mut k, 0, 38, 0.01);
        assert_eq!(k.last_tap.map(|t| t.0), Some(1));
        hit(&mut k, 0, 38, 0.01);
        assert_eq!(k.last_tap.map(|t| t.0), Some(0));
    }

    #[test]
    fn center_mute_keeps_the_brush_on_the_head() {
        let mut k = fresh(3);
        k.set(18, 0.0);
        k.reset();
        let open = energy(&hit(&mut k, 1, 38, 0.6).0[12_000..]);
        k.reset();
        hit(&mut k, 1, dkd::MUTE_RIGHT, 0.01);
        assert_eq!(k.brush_mutes(), [false, true]);
        k.reset();
        k.mute_held = [false, true];
        let damped = energy(&hit(&mut k, 1, 38, 0.6).0[12_000..]);
        assert!(damped < open * 0.5, "{damped} vs {open}");
        k.note_off(dkd::MUTE_RIGHT);
        assert_eq!(k.brush_mutes(), [false, false]);
    }

    #[test]
    fn held_circles_loop_with_the_project_and_the_mute_interrupts_the_same_hand() {
        let mut k = fresh(3);
        k.set(18, 0.0);
        k.set_transport(Transport { beats: 0.0, bpm: 120.0, playing: true });
        k.note_on(dkd::CIRCLE_RIGHT, 100);
        let run = |k: &mut StudioDrumKit| {
            let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
            k.render(&mut l, &mut r);
            energy(&l)
        };
        assert!(run(&mut k) > 1e-4, "the circle sounds");
        k.mute_held = [false, true];
        assert!(run(&mut k) < 1e-9, "the same-hand mute interrupts it");
        k.mute_held = [false, false];
        assert!(run(&mut k) > 1e-4, "and it resumes");
        k.note_off(dkd::CIRCLE_RIGHT);
        assert!(run(&mut k) < 1e-9, "released");
    }
}
