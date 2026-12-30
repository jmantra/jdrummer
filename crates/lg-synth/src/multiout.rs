//! jdrummer multi-out: Main keeps the full mix, and each drum fans out to one of 16 stereo buses.

/// Extra stereo outputs after Main, in bus order.
pub const OUTPUT_NAMES: [&str; 16] = [
    "Kick",
    "Snare",
    "HiHat Closed",
    "HiHat Open",
    "Tom Low",
    "Tom Mid",
    "Tom High",
    "Crash",
    "Ride",
    "Rim",
    "Clap",
    "Tambourine",
    "Cowbell",
    "Perc 1",
    "Perc 2",
    "Perc 3",
];

pub const OUTPUT_COUNT: usize = OUTPUT_NAMES.len();

/// Map a MIDI drum note to an output group (0-15), matching jdrummer's GM pad map.
pub fn output_group_for_note(midi_note: u8) -> usize {
    match midi_note {
        36 | 35 => 0,           // Kick
        38 | 40 => 1,           // Snare
        42 | 44 => 2,           // Hi-Hat Closed / Pedal
        46 => 3,                // Hi-Hat Open
        41 | 43 | 45 => 4,      // Low Tom
        47 | 48 => 5,           // Mid Tom
        50 => 6,                // High Tom
        49 | 57 => 7,           // Crash
        51 | 59 => 8,           // Ride
        37 => 9,                // Side Stick / Rim
        39 => 10,               // Hand Clap
        54 => 11,               // Tambourine
        56 => 12,               // Cowbell
        60 | 61 => 13,          // Perc 1
        62 | 63 => 14,          // Perc 2
        _ => 15,                // Perc 3
    }
}

/// Add `src` into one group's stereo buffers, clipped to the available length.
pub fn add_group(groups: &mut [(Vec<f32>, Vec<f32>)], group: usize, pos: usize, left: &[f32], right: &[f32], gain_l: f32, gain_r: f32) {
    let Some((gl, gr)) = groups.get_mut(group) else { return };
    let n = left.len().min(right.len()).min(gl.len().saturating_sub(pos)).min(gr.len().saturating_sub(pos));
    for i in 0..n {
        gl[pos + i] += left[i] * gain_l;
        gr[pos + i] += right[i] * gain_r;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_map_matches_jdrummer() {
        assert_eq!(output_group_for_note(35), 0);
        assert_eq!(output_group_for_note(36), 0);
        assert_eq!(output_group_for_note(38), 1);
        assert_eq!(output_group_for_note(40), 1);
        assert_eq!(output_group_for_note(42), 2);
        assert_eq!(output_group_for_note(44), 2);
        assert_eq!(output_group_for_note(46), 3);
        assert_eq!(output_group_for_note(41), 4);
        assert_eq!(output_group_for_note(43), 4);
        assert_eq!(output_group_for_note(45), 4);
        assert_eq!(output_group_for_note(47), 5);
        assert_eq!(output_group_for_note(48), 5);
        assert_eq!(output_group_for_note(50), 6);
        assert_eq!(output_group_for_note(49), 7);
        assert_eq!(output_group_for_note(57), 7);
        assert_eq!(output_group_for_note(51), 8);
        assert_eq!(output_group_for_note(59), 8);
        assert_eq!(output_group_for_note(37), 9);
        assert_eq!(output_group_for_note(39), 10);
        assert_eq!(output_group_for_note(54), 11);
        assert_eq!(output_group_for_note(56), 12);
        assert_eq!(output_group_for_note(60), 13);
        assert_eq!(output_group_for_note(61), 13);
        assert_eq!(output_group_for_note(62), 14);
        assert_eq!(output_group_for_note(63), 14);
        assert_eq!(output_group_for_note(70), 15);
        assert_eq!(output_group_for_note(0), 15);
        assert_eq!(OUTPUT_NAMES[0], "Kick");
        assert_eq!(OUTPUT_NAMES[15], "Perc 3");
    }
}
