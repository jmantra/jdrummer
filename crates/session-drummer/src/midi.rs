//! The current phrase as a MIDI file: format 0, 960 ticks, the host tempo, channel 10.

use lg_players::Note;

const PPQ: u16 = 960;

/// Write `notes` (ticks from the start of the phrase) as a format-0 MIDI file.
pub fn write(notes: &[Note], bpm: f32) -> Vec<u8> {
    let mut track = Vec::new();
    let us = (60_000_000.0 / bpm.max(1.0)).round() as u32;
    track.extend_from_slice(&[0x00, 0xff, 0x51, 0x03, (us >> 16) as u8, (us >> 8) as u8, us as u8]);

    let mut events: Vec<(u32, u8, u8, u8)> = Vec::new();
    for n in notes.iter().filter(|n| !n.muted) {
        // channel 10 is status 0x99 / 0x89
        events.push((n.pos, 0x99, n.pitch, n.velocity.max(1)));
        events.push((n.pos.saturating_add(n.len.max(1)), 0x89, n.pitch, 0));
    }
    events.sort_by_key(|e| (e.0, e.1 == 0x99));

    let mut at = 0u32;
    for (tick, status, pitch, vel) in events {
        write_vlq(&mut track, tick.saturating_sub(at));
        track.extend_from_slice(&[status, pitch, vel]);
        at = tick;
    }
    write_vlq(&mut track, 0);
    track.extend_from_slice(&[0xff, 0x2f, 0x00]);

    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&PPQ.to_be_bytes());
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(&(track.len() as u32).to_be_bytes());
    out.extend_from_slice(&track);
    out
}

fn write_vlq(out: &mut Vec<u8>, mut v: u32) {
    let mut buf = [0u8; 4];
    let mut n = 0;
    buf[n] = (v & 0x7f) as u8;
    n += 1;
    v >>= 7;
    while v > 0 {
        buf[n] = ((v & 0x7f) as u8) | 0x80;
        n += 1;
        v >>= 7;
    }
    for i in (0..n).rev() {
        out.push(buf[i]);
    }
}

/// Note-ons in a format-0 file: (tick, pitch, velocity).
pub fn note_ons(bytes: &[u8]) -> Vec<(u32, u8, u8)> {
    let mut out = Vec::new();
    if bytes.len() < 22 || &bytes[..4] != b"MThd" {
        return out;
    }
    let mut i = 14;
    if &bytes[i..i + 4] != b"MTrk" {
        return out;
    }
    let len = u32::from_be_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
    i += 8;
    let end = (i + len).min(bytes.len());
    let mut tick = 0u32;
    while i < end {
        let (delta, n) = read_vlq(&bytes[i..end]);
        i += n;
        tick += delta;
        if i >= end {
            break;
        }
        let status = bytes[i];
        if status == 0xff {
            let meta_len = bytes.get(i + 2).copied().unwrap_or(0) as usize;
            i += 3 + meta_len;
            continue;
        }
        if status & 0xf0 == 0x90 && i + 2 < end {
            let vel = bytes[i + 2];
            if vel > 0 {
                out.push((tick, bytes[i + 1], vel));
            }
            i += 3;
        } else if status & 0xf0 == 0x80 && i + 2 < end {
            i += 3;
        } else {
            break;
        }
    }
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
    use session_ui::session::Session;

    #[test]
    fn phrase_midi_matches_the_notes() {
        let s = Session::default();
        let bytes = write(&s.notes, 120.0);
        let ons = note_ons(&bytes);
        let mut want: Vec<(u32, u8, u8)> = s.notes.iter().filter(|n| !n.muted).map(|n| (n.pos, n.pitch, n.velocity.max(1))).collect();
        want.sort();
        let mut got = ons;
        got.sort();
        assert_eq!(got, want);
        assert!(bytes.windows(4).any(|w| w == b"MThd"));
    }
}
