//! Original presets. Each one sets the pad and a few details; the character's swing, feel and
//! kit stay.

use crate::drummer::DrummerParams;

pub struct Preset {
    pub name: &'static str,
    pub complexity: f32,
    pub intensity: f32,
    pub fills: f32,
    pub ghost_notes: f32,
    pub humanize: f32,
}

pub const LIST: &[Preset] = &[
    Preset { name: "Quiet", complexity: 0.22, intensity: 0.32, fills: 0.12, ghost_notes: 0.08, humanize: 0.12 },
    Preset { name: "Main", complexity: 0.41, intensity: 0.87, fills: 0.35, ghost_notes: 0.22, humanize: 0.22 },
    Preset { name: "Busy", complexity: 0.86, intensity: 0.94, fills: 0.72, ghost_notes: 0.45, humanize: 0.38 },
];

pub fn apply(p: &mut DrummerParams, preset: &Preset) {
    p.complexity = preset.complexity;
    p.intensity = preset.intensity;
    p.fills = preset.fills;
    p.ghost_notes = preset.ghost_notes;
    p.humanize = preset.humanize;
}
