//! The Grooves library: MIDI files grouped by genre, converted to the plug-in's 960-tick notes.

use lg_players::kit::{family_of_note, Family, KitMap, Piece};
use lg_players::Note;

/// One embedded groove file.
pub struct GrooveFile {
    pub id: &'static str,
    pub genre: &'static str,
    pub name: &'static str,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/groove_catalog.rs"));

/// A groove decoded into plug-in ticks.
#[derive(Clone, Debug)]
pub struct Groove {
    pub id: String,
    pub genre: String,
    pub name: String,
    pub signature: (u8, u8),
    pub bars: u32,
    pub notes: Vec<Note>,
}

pub fn catalog() -> &'static [GrooveFile] {
    GROOVE_FILES
}

pub fn find(id: &str) -> Option<Groove> {
    let file = GROOVE_FILES.iter().find(|g| g.id == id)?;
    decode(file)
}

pub fn matches(file: &GrooveFile, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    file.genre.to_ascii_lowercase().contains(&q) || file.name.to_ascii_lowercase().contains(&q) || file.id.to_ascii_lowercase().contains(&q)
}

fn decode(file: &GrooveFile) -> Option<Groove> {
    let parsed = parse_midi(file.bytes)?;
    let scale_num = 960u32;
    let scale_den = parsed.ppq.max(1) as u32;
    let mut notes = Vec::new();
    for n in parsed.notes {
        let pos = n.pos * scale_num / scale_den;
        let len = (n.len * scale_num / scale_den).max(1);
        notes.push(Note { channel: 9, pitch: n.pitch, velocity: n.vel, pos, len, muted: false });
    }
    notes.sort_by_key(|n| (n.pos, n.pitch));
    let bar = lg_players::bar_ticks(parsed.signature).max(1);
    let end = notes.iter().map(|n| n.pos + n.len).max().unwrap_or(bar);
    let bars = end.div_ceil(bar).max(1);
    Some(Groove {
        id: file.id.to_string(),
        genre: file.genre.to_string(),
        name: file.name.to_string(),
        signature: parsed.signature,
        bars,
        notes,
    })
}

/// Repeat or trim `notes` so the phrase lasts `bars` bars of `signature`.
pub fn fit_bars(notes: &[Note], signature: (u8, u8), source_bars: u32, bars: u32) -> Vec<Note> {
    let bar = lg_players::bar_ticks(signature).max(1);
    let source_len = source_bars.max(1) * bar;
    let want = bars.max(1) * bar;
    let mut out = Vec::new();
    let mut offset = 0u32;
    while offset < want {
        for n in notes {
            let pos = n.pos + offset;
            if pos >= want {
                continue;
            }
            let mut note = *n;
            note.pos = pos;
            note.len = note.len.min(want - pos).max(1);
            out.push(note);
        }
        offset += source_len;
        if source_len == 0 {
            break;
        }
    }
    out
}

/// Map a General MIDI drum note onto the kit that is playing.
pub fn map_pitch(pitch: u8, kit: KitMap) -> u8 {
    if kit == KitMap::DrumKitDesigner {
        return pitch;
    }
    let piece = gm_piece(pitch);
    kit.note(piece)
}

fn gm_piece(pitch: u8) -> Piece {
    match pitch {
        35 | 36 => Piece::Kick,
        37 => Piece::SideStick,
        38 => Piece::Snare,
        39 => Piece::Clap,
        40 => Piece::SnareRim,
        41 => Piece::TomFloor,
        42 => Piece::HatClosed,
        43 => Piece::TomLow,
        44 => Piece::HatPedal,
        45 => Piece::TomMid,
        46 => Piece::HatOpen,
        47 | 48 => Piece::TomHigh,
        49 | 57 => Piece::Crash,
        51 | 59 => Piece::Ride,
        52 => Piece::China,
        53 => Piece::RideBell,
        54 => Piece::Tambourine,
        55 => Piece::Splash,
        56 => Piece::Cowbell,
        60 | 61 => Piece::Bongo,
        62 | 63 | 64 => Piece::Conga,
        65 | 66 => Piece::Timbale,
        69 => Piece::Cabasa,
        70 | 82 => Piece::Shaker,
        75 | 76 | 77 => Piece::Woodblock,
        80 | 81 => Piece::Triangle,
        other => match family_of_note(other) {
            Family::Kick => Piece::Kick,
            Family::Snare => Piece::Snare,
            Family::HiHat => Piece::HatClosed,
            Family::Tom => Piece::TomMid,
            Family::Cymbal => Piece::Crash,
            Family::Percussion => Piece::Shaker,
        },
    }
}

struct Parsed {
    ppq: u16,
    signature: (u8, u8),
    notes: Vec<RawNote>,
}

struct RawNote {
    pos: u32,
    len: u32,
    pitch: u8,
    vel: u8,
}

fn parse_midi(bytes: &[u8]) -> Option<Parsed> {
    if bytes.len() < 14 || &bytes[..4] != b"MThd" {
        return None;
    }
    let tracks = u16::from_be_bytes(bytes[10..12].try_into().ok()?);
    let ppq = u16::from_be_bytes(bytes[12..14].try_into().ok()?);
    if ppq == 0 || ppq & 0x8000 != 0 {
        return None;
    }
    let mut i = 14usize;
    let mut signature = (4u8, 4u8);
    let mut ons: Vec<(u32, u8, u8)> = Vec::new();
    let mut offs: Vec<(u32, u8)> = Vec::new();
    for _ in 0..tracks {
        if i + 8 > bytes.len() || &bytes[i..i + 4] != b"MTrk" {
            return None;
        }
        let len = u32::from_be_bytes(bytes[i + 4..i + 8].try_into().ok()?) as usize;
        i += 8;
        let end = (i + len).min(bytes.len());
        let mut tick = 0u32;
        let mut running = 0u8;
        while i < end {
            let (delta, n) = read_vlq(&bytes[i..end]);
            i += n;
            tick = tick.saturating_add(delta);
            if i >= end {
                break;
            }
            let mut status = bytes[i];
            if status < 0x80 {
                status = running;
            } else {
                i += 1;
                if status < 0xf0 {
                    running = status;
                }
            }
            if status >= 0xf0 {
                running = 0;
            }
            if status == 0xff {
                if i >= end {
                    break;
                }
                let meta = bytes[i];
                i += 1;
                let (mlen, n) = read_vlq(&bytes[i..end]);
                i += n;
                let mlen = mlen as usize;
                if meta == 0x58 && mlen >= 2 && i + 1 < end {
                    signature = (bytes[i].max(1), 1u8 << bytes[i + 1].min(7));
                }
                i += mlen;
                continue;
            }
            if status == 0xf0 || status == 0xf7 {
                let (mlen, n) = read_vlq(&bytes[i..end]);
                i += n + mlen as usize;
                continue;
            }
            let kind = status & 0xf0;
            if kind == 0x80 || kind == 0x90 || kind == 0xa0 || kind == 0xb0 || kind == 0xe0 {
                if i + 1 >= end {
                    break;
                }
                let a = bytes[i];
                let b = bytes[i + 1];
                i += 2;
                if kind == 0x90 && b > 0 {
                    ons.push((tick, a, b));
                } else if kind == 0x80 || (kind == 0x90 && b == 0) {
                    offs.push((tick, a));
                }
            } else if kind == 0xc0 || kind == 0xd0 {
                i += 1;
            } else {
                break;
            }
        }
        i = end;
    }
    offs.sort_unstable();
    let mut used = vec![false; offs.len()];
    let mut notes = Vec::new();
    for (pos, pitch, vel) in ons {
        let mut len = (ppq as u32 / 4).max(1);
        if let Some((i, (t, _))) = offs.iter().enumerate().find(|(i, (t, p))| !used[*i] && *p == pitch && *t > pos) {
            used[i] = true;
            len = (t - pos).max(1);
        }
        notes.push(RawNote { pos, len, pitch, vel });
    }
    Some(Parsed { ppq, signature, notes })
}

/// Apply the drummer controls to a loaded groove. The MIDI notes are the source; the controls
/// thin, mute, time and scale those notes.
pub fn shape(notes: &[Note], params: &lg_players::drummer::DrummerParams, signature: (u8, u8), length: u32, kit: KitMap) -> Vec<Note> {
    use lg_players::drummer::{SnareMode, SwingType, TempoFeel};
    use lg_players::{beats_of, Rng};

    let bar = lg_players::bar_ticks(signature).max(1);
    let (_, beat_t) = beats_of(signature);
    let beat_t = beat_t.max(1);
    let complexity = params.complexity.clamp(0.0, 1.0);
    let intensity = params.intensity.clamp(0.0, 1.0);
    let fills = params.fills.clamp(0.0, 1.0);
    let ghost = params.ghost_notes.clamp(0.0, 1.0);
    let hihat = params.hihat.clamp(0.0, 1.0);
    let humanize = params.humanize.clamp(0.0, 1.0);
    let swing = params.swing.clamp(0.0, 1.0);
    let feel = params.feel.clamp(-1.0, 1.0);
    let dynamics = params.dynamics.max(0.0);
    let time_scale = match params.tempo {
        TempoFeel::Half => 2.0,
        TempoFeel::Double => 0.5,
        _ => 1.0,
    };
    let mut drop = Rng::derive(params.seed, 11);
    let mut hr = Rng::derive(params.seed, 2);
    let tsd = if humanize <= 0.0 { 0.0 } else { 3.0 + 28.0 * humanize };
    let vsd = 1.5 + 6.0 * humanize;
    let feel_off = -(feel * if feel < 0.0 { 42.0 } else { 32.0 });
    let last_bar = length.saturating_sub(bar);
    let mut out = Vec::new();

    for n in notes {
        let family = family_of_note(n.pitch);
        if !params.kick_snare.enabled && matches!(family, Family::Kick | Family::Snare) {
            continue;
        }
        if !params.cymbals.enabled && matches!(family, Family::HiHat | Family::Cymbal) {
            continue;
        }
        if !params.percussion.enabled && matches!(family, Family::Tom | Family::Percussion) {
            continue;
        }
        if !params.toms_on && family == Family::Tom {
            continue;
        }
        if !params.crashes_on && matches!(n.pitch, 49 | 52 | 55 | 57) {
            continue;
        }

        let on_beat = n.pos % beat_t < 8;
        let vel_floor = ((1.0 - complexity) * 36.0).round() as u8;
        if n.velocity < vel_floor {
            continue;
        }
        if !on_beat && drop.chance((1.0 - complexity) * 0.55) {
            continue;
        }
        if n.velocity < 40 && ghost < 0.04 {
            continue;
        }
        if n.pos >= last_bar && fills < 0.08 && drop.chance(0.75) {
            continue;
        }

        let mut pitch = n.pitch;
        if matches!(pitch, 38 | 40) {
            pitch = match params.snare {
                SnareMode::SideStick => 37,
                SnareMode::Rimshot => 40,
                SnareMode::Snare => 38,
                SnareMode::Automatic => pitch,
            };
        }
        if family == Family::HiHat {
            if hihat >= 0.7 && pitch == 42 {
                pitch = 46;
            } else if hihat <= 0.2 && pitch == 46 {
                pitch = 42;
            }
        }
        pitch = match (family, pitch) {
            (Family::Tom, t) => match params.toms {
                1 => {
                    if matches!(t, 41 | 43) {
                        47
                    } else {
                        t
                    }
                }
                2 => {
                    if matches!(t, 47 | 48) {
                        43
                    } else {
                        t
                    }
                }
                3 => 41,
                _ => t,
            },
            (_, 49 | 52 | 55 | 57) => match params.cymbal_choice {
                1 => 49,
                2 => {
                    if pitch == 57 {
                        55
                    } else {
                        49
                    }
                }
                3 => 52,
                4 => 53,
                _ => pitch,
            },
            (Family::Percussion, _) => match params.perc_choice {
                1 => 54,
                2 => 70,
                3 => 56,
                _ => pitch,
            },
            _ => pitch,
        };

        let mut vel = n.velocity as f32;
        vel *= 0.25 + 0.75 * intensity;
        if n.velocity < 40 {
            vel *= (ghost / 0.22).clamp(0.0, 2.0);
        }
        if family == Family::HiHat {
            vel *= 0.45 + 0.55 * hihat;
        }
        if n.pos >= last_bar {
            vel *= 0.4 + 0.6 * fills;
        }
        let mean = 80.0;
        vel = mean + (vel - mean) * dynamics + hr.normal() * vsd;
        if n.velocity < 40 {
            vel = vel.min(39.0);
        }

        let mut pos = n.pos as f32 * time_scale;
        let rel = pos as u32;
        let in_beat = (rel % bar) % beat_t;
        match params.swing_type {
            SwingType::Eighths if in_beat.abs_diff(beat_t / 2) < 12 => pos += swing * beat_t as f32 / 6.0,
            SwingType::Sixteenths if (in_beat / 240) % 2 == 1 && in_beat % 240 < 12 => pos += swing * 80.0,
            _ => {}
        }
        pos += feel_off + hr.normal() * tsd;
        let pos = (pos.round() as i64).clamp(0, length.saturating_sub(1) as i64) as u32;
        let len = ((n.len as f32 * time_scale).round() as u32).max(1).min(length.saturating_sub(pos).max(1));
        out.push(Note {
            channel: 9,
            pitch: map_pitch(pitch, kit),
            velocity: lg_players::vel(vel),
            pos,
            len,
            muted: false,
        });
    }
    out.sort_by_key(|n| (n.pos, n.pitch));
    out
}

fn read_vlq(bytes: &[u8]) -> (u32, usize) {
    let mut v = 0u32;
    for (i, b) in bytes.iter().enumerate() {
        v = (v << 7) | (b & 0x7f) as u32;
        if b & 0x80 == 0 {
            return (v, i + 1);
        }
    }
    (v, bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_embeds_every_groove() {
        assert_eq!(catalog().len(), 1005);
        assert!(catalog().iter().any(|g| g.id == "rockballad/rockballad_01"));
        assert!(catalog().iter().any(|g| g.id == "broadwaywaltz/broadwaywaltz_04"));
    }

    #[test]
    fn four_four_and_waltz_convert_to_plugin_ticks() {
        let four = find("rockballad/rockballad_01").expect("4/4 groove");
        assert_eq!(four.signature, (4, 4));
        assert_eq!(four.bars, 8);
        assert!(!four.notes.is_empty());
        assert!(four.notes.iter().all(|n| n.pos < 8 * 3840));
        assert!(four.notes.iter().any(|n| n.pos % 5 == 0));

        let waltz = find("broadwaywaltz/broadwaywaltz_04").expect("waltz groove");
        assert_eq!(waltz.signature, (3, 4));
        assert_eq!(waltz.bars, 8);
        assert!(!waltz.notes.is_empty());
        assert!(waltz.notes.iter().all(|n| n.pos < 8 * 2880));

        let six = find("68swing/68swing_02").expect("6/8 groove");
        assert_eq!(six.signature, (6, 8));
        assert_eq!(six.bars, 8);
        assert!(!six.notes.is_empty());
        assert!(six.notes.iter().all(|n| n.pos < 8 * 2880));
    }

    #[test]
    fn every_embedded_groove_decodes() {
        for file in catalog() {
            let groove = find(file.id).unwrap_or_else(|| panic!("unreadable {}", file.id));
            assert!(!groove.notes.is_empty(), "{}", file.id);
            assert!(matches!(groove.signature, (3, 4) | (4, 4) | (5, 4) | (6, 8)), "{} {:?}", file.id, groove.signature);
        }
    }
}
