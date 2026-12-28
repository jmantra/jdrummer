//! The Manual grid: sixteen steps on each kit-piece row, and the rows muted.

use lg_players::kit::{Family, KitMap, Piece};
use lg_players::Note;

/// The Manual view's rows (a kit piece each).
pub const MANUAL_ROWS: [(&str, Family); 6] = [
    ("Kick", Family::Kick),
    ("Snare", Family::Snare),
    ("Hi-Hat", Family::HiHat),
    ("Cymbal", Family::Cymbal),
    ("Toms", Family::Tom),
    ("Percussion", Family::Percussion),
];

/// A custom pattern: sixteen steps per kit-piece row, and the rows muted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumManual {
    pub steps: [[bool; 16]; 6],
    pub muted: [bool; 6],
}

impl DrumManual {
    pub fn active(&self) -> bool {
        self.steps.iter().any(|r| r.iter().any(|s| *s))
    }
}

/// The custom pattern and the muted rows on a performance: a muted row's piece is taken out; a
/// row with steps replaces that piece's hits by the steps, bar after bar (velocity from the
/// piece's own hits).
pub fn apply_manual(notes: &mut Vec<Note>, m: &DrumManual, kit: KitMap, start: u32, length: u32, bar_t: u32) {
    let fam = |n: &Note| kit.piece(n.pitch).map(|p| p.family());
    for (row, (_, f)) in MANUAL_ROWS.iter().enumerate() {
        let is = |n: &Note| fam(n) == Some(*f) || (*f == Family::Percussion && fam(n).is_none());
        if m.muted[row] {
            notes.retain(|n| !is(n));
            continue;
        }
        if !m.steps[row].iter().any(|s| *s) {
            continue;
        }
        let mine: Vec<&Note> = notes.iter().filter(|n| is(n)).collect();
        let pitch = mine.first().map(|n| n.pitch).unwrap_or_else(|| {
            kit.note(match f {
                Family::Kick => Piece::Kick,
                Family::Snare => Piece::Snare,
                Family::HiHat => Piece::HatClosed,
                Family::Cymbal => Piece::Crash,
                Family::Tom => Piece::TomMid,
                _ => Piece::Tambourine,
            })
        });
        let vel = if mine.is_empty() { 90 } else { (mine.iter().map(|n| n.velocity as u32).sum::<u32>() / mine.len() as u32) as u8 };
        let ch = mine.first().map_or(9, |n| n.channel);
        notes.retain(|n| !is(n));
        let step = bar_t / 16;
        let mut b = start;
        while b < start + length {
            for (k, on) in m.steps[row].iter().enumerate() {
                let pos = b + k as u32 * step;
                if *on && pos < start + length {
                    notes.push(Note {
                        channel: ch,
                        pitch,
                        velocity: if k % 4 == 0 { vel.saturating_add(8).min(127) } else { vel },
                        pos,
                        len: step,
                        muted: false,
                    });
                }
            }
            b += bar_t;
        }
    }
    notes.sort_by_key(|n| (n.pos, n.pitch));
}
