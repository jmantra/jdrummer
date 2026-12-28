//! The drummer's session: character, controls, the manual grid, the phrase, and the notes it plays.

use lg_players::character::Character;
use lg_players::drummer::DrummerParams;
use lg_players::presets;
use lg_players::drummer::generate;
use lg_players::{Marker, Note, RegionSpec, SectionKind};

use crate::manual::{apply_manual, DrumManual};

/// Phrase length, in bars.
pub const BARS_MIN: u32 = 1;
pub const BARS_MAX: u32 = 32;
pub const BARS_DEFAULT: u32 = 8;

/// The section names the control offers. Each one is a marker the generator already reads.
pub const SECTIONS: &[(&str, SectionKind)] = &[
    ("Intro", SectionKind::Intro),
    ("Verse", SectionKind::Verse),
    ("Pre-Chorus", SectionKind::PreChorus),
    ("Chorus", SectionKind::Chorus),
    ("Bridge", SectionKind::Bridge),
    ("Breakdown", SectionKind::Breakdown),
    ("Outro", SectionKind::Outro),
    ("Other", SectionKind::Other),
];

/// What the plug-in's MIDI input does to the groove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    Off,
    Rhythm,
    Chords,
}

impl Follow {
    pub fn name(self) -> &'static str {
        match self {
            Follow::Off => "Off",
            Follow::Rhythm => "Rhythm",
            Follow::Chords => "Chords",
        }
    }
    pub fn from_name(s: &str) -> Follow {
        match s {
            "Rhythm" => Follow::Rhythm,
            "Chords" => Follow::Chords,
            _ => Follow::Off,
        }
    }
}

/// Everything the window edits and the plug-in saves.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub params: DrummerParams,
    pub manual: DrumManual,
    pub bars: u32,
    pub section: SectionKind,
    pub follow: Follow,
    pub preset: Option<String>,
    pub preview: bool,
    /// MIDI-input onsets, in phrase ticks. Not saved: they come from what is being played.
    pub onsets: Vec<u32>,
    pub notes: Vec<Note>,
    pub generation: u64,
    pub bpm: f32,
}

impl Default for Session {
    fn default() -> Self {
        let mut s = Session {
            params: DrummerParams::for_character(Character::default_drummer()),
            manual: DrumManual::default(),
            bars: BARS_DEFAULT,
            section: SectionKind::Other,
            follow: Follow::Off,
            preset: None,
            preview: false,
            onsets: Vec::new(),
            notes: Vec::new(),
            generation: 0,
            bpm: 120.0,
        };
        s.rebuild();
        s
    }
}

impl Session {
    pub fn section_name(&self) -> &'static str {
        SECTIONS.iter().find(|(_, k)| *k == self.section).map(|(n, _)| *n).unwrap_or("Other")
    }

    pub fn length_ticks(&self) -> u32 {
        self.bars.clamp(BARS_MIN, BARS_MAX) * 3840
    }

    /// Rebuild the notes from the controls, the section, the follow onsets and the manual grid.
    pub fn rebuild(&mut self) {
        self.bars = self.bars.clamp(BARS_MIN, BARS_MAX);
        self.params.follow = if self.follow == Follow::Off { 0.0 } else { 1.0 };
        let mut spec = RegionSpec::new(0, self.length_ticks(), (4, 4));
        spec.bpm = self.bpm;
        spec.ending = self.section == SectionKind::Outro;
        spec.markers = vec![Marker { pos: 0, name: self.section_name().into() }];
        let follow = if self.follow == Follow::Off || self.onsets.is_empty() { None } else { Some(self.onsets.as_slice()) };
        let mut notes = generate(&self.params, &spec, follow);
        apply_manual(&mut notes, &self.manual, self.params.character().kit_map(), 0, self.length_ticks(), 3840);
        self.notes = notes;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn choose_character(&mut self, c: &Character) {
        let seed = self.params.seed;
        self.params = DrummerParams::for_character(c);
        self.params.seed = seed;
        if let Some(name) = self.preset.clone() {
            if let Some(p) = presets::LIST.iter().find(|p| p.name == name) {
                presets::apply(&mut self.params, p);
            }
        }
        self.rebuild();
    }

    pub fn apply_preset(&mut self, name: &str) {
        if let Some(p) = presets::LIST.iter().find(|p| p.name == name) {
            presets::apply(&mut self.params, p);
            self.preset = Some(name.to_string());
            self.rebuild();
        }
    }

    /// The kit the character plays: a sampled id, or a synthesized kit / drum-machine style.
    pub fn kit_key(&self) -> String {
        let c = self.params.character();
        if c.electronic() {
            format!("dmd:{}", c.synth_kit)
        } else if !c.sample.is_empty() {
            format!("sample:{}:{}", c.sample, c.synth_kit)
        } else {
            format!("synth:{}", c.synth_kit)
        }
    }

    /// Saved state. One `key value` line each.
    pub fn write(&self) -> String {
        let p = &self.params;
        let mut s = String::from("session-drummer 1\n");
        let line = |s: &mut String, k: &str, v: &str| {
            s.push_str(k);
            s.push(' ');
            s.push_str(v);
            s.push('\n');
        };
        line(&mut s, "character", &p.character);
        line(&mut s, "complexity", &p.complexity.to_string());
        line(&mut s, "intensity", &p.intensity.to_string());
        line(&mut s, "kick", &format!("{} {}", p.kick_snare.enabled as u8, p.kick_snare.variation));
        line(&mut s, "cymbals", &format!("{} {}", p.cymbals.enabled as u8, p.cymbals.variation));
        line(&mut s, "percussion", &format!("{} {}", p.percussion.enabled as u8, p.percussion.variation));
        line(&mut s, "fills", &p.fills.to_string());
        line(&mut s, "swing", &p.swing.to_string());
        line(&mut s, "swing16", if p.swing_type == lg_players::drummer::SwingType::Sixteenths { "1" } else { "0" });
        line(&mut s, "feel", &p.feel.to_string());
        line(&mut s, "ghost", &p.ghost_notes.to_string());
        line(&mut s, "hihat", &p.hihat.to_string());
        line(&mut s, "snare", &format!("{:?}", p.snare));
        line(&mut s, "dynamics", &p.dynamics.to_string());
        line(&mut s, "humanize", &p.humanize.to_string());
        line(&mut s, "tempo", p.tempo.name());
        line(&mut s, "fill_complexity", &p.fill_complexity.to_string());
        line(&mut s, "toms_on", &(p.toms_on as u8).to_string());
        line(&mut s, "crashes_on", &(p.crashes_on as u8).to_string());
        line(&mut s, "toms", &p.toms.to_string());
        line(&mut s, "cymbal_choice", &p.cymbal_choice.to_string());
        line(&mut s, "perc_choice", &p.perc_choice.to_string());
        line(&mut s, "brush_taps", &(p.brush_taps as u8).to_string());
        line(&mut s, "piece", &p.piece_complexity.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
        line(&mut s, "phrase_variation", &p.phrase_variation.to_string());
        line(&mut s, "seed", &p.seed.to_string());
        line(&mut s, "bars", &self.bars.to_string());
        line(&mut s, "section", self.section_name());
        line(&mut s, "follow", self.follow.name());
        line(&mut s, "preset", self.preset.as_deref().unwrap_or(""));
        for (i, row) in self.manual.steps.iter().enumerate() {
            let bits: String = row.iter().map(|b| if *b { '1' } else { '0' }).collect();
            line(&mut s, &format!("manual{i}"), &bits);
        }
        let muted: String = self.manual.muted.iter().map(|b| if *b { '1' } else { '0' }).collect();
        line(&mut s, "muted", &muted);
        s
    }

    pub fn read(text: &str) -> Option<Session> {
        let mut s = Session::default();
        let mut saw = false;
        for raw in text.lines() {
            let raw = raw.trim();
            if raw.is_empty() || raw.starts_with("session-drummer") {
                saw |= raw.starts_with("session-drummer");
                continue;
            }
            let Some((k, v)) = raw.split_once(' ') else { continue };
            let p = &mut s.params;
            match k {
                "character" => p.character = v.to_string(),
                "complexity" => p.complexity = v.parse().unwrap_or(p.complexity),
                "intensity" => p.intensity = v.parse().unwrap_or(p.intensity),
                "kick" => p.kick_snare = parse_section(v),
                "cymbals" => p.cymbals = parse_section(v),
                "percussion" => p.percussion = parse_section(v),
                "fills" => p.fills = v.parse().unwrap_or(p.fills),
                "swing" => p.swing = v.parse().unwrap_or(p.swing),
                "swing16" => {
                    p.swing_type = if v == "true" || v == "1" {
                        lg_players::drummer::SwingType::Sixteenths
                    } else {
                        lg_players::drummer::SwingType::Eighths
                    }
                }
                "feel" => p.feel = v.parse().unwrap_or(p.feel),
                "ghost" => p.ghost_notes = v.parse().unwrap_or(p.ghost_notes),
                "hihat" => p.hihat = v.parse().unwrap_or(p.hihat),
                "snare" => {
                    p.snare = match v {
                        "Snare" => lg_players::drummer::SnareMode::Snare,
                        "SideStick" => lg_players::drummer::SnareMode::SideStick,
                        "Rimshot" => lg_players::drummer::SnareMode::Rimshot,
                        _ => lg_players::drummer::SnareMode::Automatic,
                    }
                }
                "dynamics" => p.dynamics = v.parse().unwrap_or(p.dynamics),
                "humanize" => p.humanize = v.parse().unwrap_or(p.humanize),
                "tempo" => {
                    p.tempo = lg_players::drummer::TempoFeel::ALL.iter().copied().find(|t| t.name() == v).unwrap_or(p.tempo);
                }
                "fill_complexity" => p.fill_complexity = v.parse().unwrap_or(p.fill_complexity),
                "toms_on" => p.toms_on = v == "1",
                "crashes_on" => p.crashes_on = v == "1",
                "toms" => p.toms = v.parse().unwrap_or(p.toms),
                "cymbal_choice" => p.cymbal_choice = v.parse().unwrap_or(p.cymbal_choice),
                "perc_choice" => p.perc_choice = v.parse().unwrap_or(p.perc_choice),
                "brush_taps" => p.brush_taps = v == "1",
                "piece" => {
                    let nums: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                    for (i, n) in nums.into_iter().take(4).enumerate() {
                        p.piece_complexity[i] = n;
                    }
                }
                "phrase_variation" => p.phrase_variation = v.parse().unwrap_or(p.phrase_variation),
                "seed" => p.seed = v.parse().unwrap_or(p.seed),
                "bars" => s.bars = v.parse().unwrap_or(s.bars),
                "section" => {
                    s.section = SECTIONS.iter().find(|(n, _)| *n == v).map(|(_, k)| *k).unwrap_or(SectionKind::Other);
                }
                "follow" => s.follow = Follow::from_name(v),
                "preset" => s.preset = if v.is_empty() { None } else { Some(v.to_string()) },
                "muted" => {
                    for (i, c) in v.chars().take(6).enumerate() {
                        s.manual.muted[i] = c == '1';
                    }
                }
                other if other.starts_with("manual") => {
                    if let Ok(i) = other[6..].parse::<usize>() {
                        if i < 6 {
                            for (k, c) in v.chars().take(16).enumerate() {
                                s.manual.steps[i][k] = c == '1';
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !saw && text.trim().is_empty() {
            return None;
        }
        s.preview = false;
        s.onsets.clear();
        s.rebuild();
        Some(s)
    }
}

fn parse_section(v: &str) -> lg_players::drummer::KitSection {
    let mut it = v.split_whitespace();
    let enabled = it.next() == Some("1");
    let variation = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    lg_players::drummer::KitSection { enabled, variation }
}
