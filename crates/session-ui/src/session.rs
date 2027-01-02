//! The drummer's session: character, controls, the manual grid, the phrase, and the notes it plays.

use lg_players::character::Character;
use lg_players::drummer::DrummerParams;
use lg_players::kit::KitMap;
use lg_players::drummer::generate;
use lg_players::{Marker, Note, RegionSpec};

use crate::dmd::DmdDoc;
use crate::grooves;
use crate::manual::{apply_manual, DrumManual};
use crate::mixer::Mixer;
use crate::soundfonts;

/// Phrase length, in bars.
pub const BARS_MIN: u32 = 1;
pub const BARS_MAX: u32 = 32;
pub const BARS_DEFAULT: u32 = 8;

/// A kit the drummer can play. `id` is the engine key (`sample:…`, `synth:…`, `dmd:…`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitChoice {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// Character kit names that play this kit, so typing Coast or Door finds it.
    pub aliases: &'static [&'static str],
}

/// Kits that change the sound. Sampled kits fall back to the matching synthesized kit when the sample library is missing.
pub const KITS: &[KitChoice] = &[
    KitChoice { id: "sample:drums-modern:0", name: "Studio Kit", group: "Sampled", aliases: &["Coast", "Walnut", "Iron", "Pier", "Snap", "Canal", "Dusk", "Lab", "North", "Floor", "Bridge", "Motor", "Room"] },
    KitChoice { id: "sample:drums-vintage:1", name: "Vintage Kit", group: "Sampled", aliases: &["Lark", "Cedar", "Harbor", "Jam", "Honey", "Ribbon", "Calle", "Cafe"] },
    KitChoice { id: "sample:drums-brush:3", name: "Brush Kit", group: "Sampled", aliases: &["Ridge", "Velvet"] },
    KitChoice { id: "synth:0", name: "Studio Kit", group: "Synthesized", aliases: &[] },
    KitChoice { id: "synth:1", name: "Vintage Kit", group: "Synthesized", aliases: &[] },
    KitChoice { id: "synth:2", name: "Heavy Kit", group: "Synthesized", aliases: &[] },
    KitChoice { id: "synth:3", name: "Brush Kit", group: "Synthesized", aliases: &[] },
    KitChoice { id: "synth:4", name: "Analog 808", group: "Synthesized", aliases: &[] },
    KitChoice { id: "synth:5", name: "Analog 909", group: "Synthesized", aliases: &[] },
    KitChoice { id: "synth:6", name: "Electronic Pop", group: "Synthesized", aliases: &[] },
    KitChoice { id: "dmd:0", name: "Drum Synth Kit", group: "Drum machine", aliases: &["Arena", "After", "Crate", "Neon", "Lake"] },
    KitChoice { id: "dmd:1", name: "Analog 808", group: "Drum machine", aliases: &["Deep"] },
    KitChoice { id: "dmd:2", name: "Analog 909", group: "Drum machine", aliases: &["Driver"] },
    KitChoice { id: "dmd:3", name: "Acoustic", group: "Drum machine", aliases: &[] },
    KitChoice { id: "dmd:4", name: "Electronic Pop", group: "Drum machine", aliases: &["Door", "Machine", "Quake"] },
];

/// A kit shown in the browser: a built-in kit, or a SoundFont preset found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserKit {
    pub id: String,
    pub name: String,
    pub group: String,
    pub aliases: Vec<String>,
}

/// Built-in kits, then every SoundFont kit currently in the Soundfonts folder.
pub fn browser_kits() -> Vec<BrowserKit> {
    let mut kits: Vec<BrowserKit> = KITS
        .iter()
        .map(|k| BrowserKit {
            id: k.id.to_string(),
            name: k.name.to_string(),
            group: k.group.to_string(),
            aliases: k.aliases.iter().map(|a| a.to_string()).collect(),
        })
        .collect();
    kits.extend(soundfonts::kits().into_iter().map(|k| BrowserKit {
        id: k.id,
        name: k.name,
        group: "SoundFont".into(),
        aliases: vec![k.file],
    }));
    kits
}

fn known_kit(id: &str) -> bool {
    KITS.iter().any(|k| k.id == id) || soundfonts::parse_id(id).is_some()
}

/// True when `query` is empty or matches the kit name, group, or a character kit name.
pub fn kit_matches(kit: &KitChoice, query: &str) -> bool {
    kit_text_matches(kit.name, kit.group, kit.aliases.iter().copied(), query)
}

/// True when `query` is empty or matches a browser kit's name, group, file name, or alias.
pub fn browser_kit_matches(kit: &BrowserKit, query: &str) -> bool {
    kit_text_matches(&kit.name, &kit.group, kit.aliases.iter().map(String::as_str), query)
}

fn kit_text_matches<'a>(name: &str, group: &str, aliases: impl IntoIterator<Item = &'a str>, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    name.to_ascii_lowercase().contains(&q)
        || group.to_ascii_lowercase().contains(&q)
        || aliases.into_iter().any(|a| a.to_ascii_lowercase().contains(&q))
}

fn sample_id(key: &str) -> Option<&str> {
    key.strip_prefix("sample:").and_then(|rest| rest.split(':').next())
}

fn kit_name(id: &str) -> String {
    if let Some(k) = KITS.iter().find(|k| k.id == id) {
        return format!("{} {}", k.group, k.name);
    }
    if let Some(k) = soundfonts::find(id) {
        return format!("SoundFont {}", k.name);
    }
    if let Some((file, _, _)) = soundfonts::parse_id(id) {
        return format!("SoundFont {}", file.trim_end_matches(".sf2").replace('_', " "));
    }
    id.to_string()
}

/// Everything the window edits and the plug-in saves.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub params: DrummerParams,
    pub manual: DrumManual,
    pub bars: u32,
    pub preview: bool,
    /// When set, this kit plays instead of the character's own kit.
    pub kit: Option<String>,
    /// When set, this groove is the phrase source instead of the drummer.
    pub groove: Option<String>,
    /// Time signature of the current phrase. Generated phrases are 4/4.
    pub signature: (u8, u8),
    pub notes: Vec<Note>,
    pub generation: u64,
    pub bpm: f32,
    /// Drum Machine Designer pads and kit knobs.
    pub dmd: DmdDoc,
    /// Channel volume, pan, mute, and master.
    pub mixer: Mixer,
}

impl Default for Session {
    fn default() -> Self {
        let mut s = Session {
            params: DrummerParams::for_character(Character::default_drummer()),
            manual: DrumManual::default(),
            bars: BARS_DEFAULT,
            preview: false,
            kit: None,
            groove: None,
            signature: (4, 4),
            notes: Vec::new(),
            generation: 0,
            bpm: 120.0,
            dmd: DmdDoc::default(),
            mixer: Mixer::default(),
        };
        s.rebuild();
        s
    }
}

impl Session {
    pub fn length_ticks(&self) -> u32 {
        self.bars.clamp(BARS_MIN, BARS_MAX) * lg_players::bar_ticks(self.signature).max(1)
    }

    pub fn bar_ticks(&self) -> u32 {
        lg_players::bar_ticks(self.signature).max(1)
    }

    /// The kit map the current phrase is written for.
    pub fn kit_map(&self) -> KitMap {
        if self.groove.is_some() {
            if self.kit_key().starts_with("dmd:") { KitMap::DrumMachineDesigner } else { KitMap::DrumKitDesigner }
        } else {
            self.params.character().kit_map()
        }
    }

    /// Rebuild the notes from the controls and the manual grid.
    pub fn rebuild(&mut self) {
        self.bars = self.bars.clamp(BARS_MIN, BARS_MAX);
        self.params.follow = 0.0;
        let mut notes = if let Some(id) = self.groove.clone() {
            if let Some(groove) = grooves::find(&id) {
                self.signature = groove.signature;
                let fitted = grooves::fit_bars(&groove.notes, groove.signature, groove.bars, self.bars);
                grooves::shape(&fitted, &self.params, groove.signature, self.length_ticks(), self.kit_map())
            } else {
                self.groove = None;
                self.signature = (4, 4);
                self.generated_notes()
            }
        } else {
            self.signature = (4, 4);
            self.generated_notes()
        };
        apply_manual(&mut notes, &self.manual, self.kit_map(), 0, self.length_ticks(), self.bar_ticks());
        self.notes = notes;
        self.generation = self.generation.wrapping_add(1);
    }

    fn generated_notes(&self) -> Vec<Note> {
        let mut spec = RegionSpec::new(0, self.length_ticks(), (4, 4));
        spec.bpm = self.bpm;
        spec.markers = vec![Marker { pos: 0, name: "Other".into() }];
        generate(&self.params, &spec, None)
    }

    pub fn choose_character(&mut self, c: &Character) {
        let seed = self.params.seed;
        self.params = DrummerParams::for_character(c);
        self.params.seed = seed;
        self.groove = None;
        self.signature = (4, 4);
        self.rebuild();
    }

    /// Play this kit. The drummer, controls and groove stay as they are.
    pub fn choose_kit(&mut self, id: &str) {
        if known_kit(id) {
            self.kit = Some(id.to_string());
            if let Some(style) = id.strip_prefix("dmd:").and_then(|s| s.parse::<u8>().ok()) {
                if self.dmd.source.is_some() || self.dmd.style != style {
                    self.dmd.apply_style(style);
                }
            }
            if self.groove.is_some() {
                self.rebuild();
            } else {
                self.generation = self.generation.wrapping_add(1);
            }
        }
    }

    /// Keep the kit that is already selected. Returns a kit id that still needs loading onto the pads.
    pub fn ensure_designer_kit(&mut self) -> Option<String> {
        let key = self.kit_key();
        if let Some(style) = key.strip_prefix("dmd:").and_then(|s| s.parse::<u8>().ok()) {
            if self.dmd.source.is_none() && self.dmd.style != style && self.dmd.rev <= 1 {
                self.dmd.apply_style(style);
            }
            return None;
        }
        if self.dmd.source.as_deref() == Some(key.as_str()) && self.dmd.pads.iter().any(|p| p.kit_sample.is_some()) {
            self.kit = Some(format!("dmd:{}", self.dmd.style));
            if self.groove.is_some() {
                self.rebuild();
            } else {
                self.generation = self.generation.wrapping_add(1);
            }
            return None;
        }
        Some(key)
    }

    /// Kit shown in the Designer picker: the loaded source, or the kit that is playing.
    pub fn designer_kit_id(&self) -> String {
        if self.kit_key().starts_with("dmd:") {
            if let Some(source) = self.dmd.source.as_deref() {
                return source.to_string();
            }
        }
        self.kit_key()
    }

    /// After pad one-shots are written, play the loaded kit through Drum Machine Designer.
    pub fn finish_designer_load(&mut self, source: &str, paths: &[String; crate::dmd::PADS], names: &[String; crate::dmd::PADS]) {
        self.dmd.load_kit_named(source, paths, names);
        if !self.kit_key().starts_with("dmd:") {
            self.kit = Some("dmd:0".into());
        }
        if self.groove.is_some() {
            self.rebuild();
        } else {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Play this groove on the current kit.
    pub fn choose_groove(&mut self, id: &str) {
        if grooves::find(id).is_some() {
            self.groove = Some(id.to_string());
            self.rebuild();
        }
    }

    /// The groove name shown in the title, if a groove is loaded.
    pub fn groove_label(&self) -> Option<String> {
        let id = self.groove.as_deref()?;
        grooves::library().into_iter().find(|g| g.id == id).map(|g| g.name.replace('_', " "))
    }

    /// The kit name shown in the title: the override, or the character's own kit.
    pub fn kit_label(&self) -> String {
        if self.kit_key().starts_with("dmd:") {
            if let Some(id) = self.dmd.source.as_deref() {
                return kit_name(id);
            }
        }
        if let Some(id) = self.kit.as_deref() {
            return kit_name(id);
        }
        self.params.character().kit.to_string()
    }

    /// True when this catalog kit is the one currently playing.
    pub fn kit_is_current(&self, kit: &KitChoice) -> bool {
        self.kit_id_is_current(kit.id)
    }

    /// True when this browser kit is the one currently playing.
    pub fn browser_kit_is_current(&self, kit: &BrowserKit) -> bool {
        self.kit_id_is_current(&kit.id)
    }

    fn kit_id_is_current(&self, id: &str) -> bool {
        let key = self.kit_key();
        if key == id {
            return true;
        }
        match (sample_id(&key), sample_id(id)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// The kit that plays: the chosen kit, or the character's own sampled id / synthesized kit / drum-machine style.
    pub fn kit_key(&self) -> String {
        if let Some(id) = self.kit.as_deref() {
            if known_kit(id) {
                return id.to_string();
            }
        }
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
        let mut s = String::from("jdrummer 2\n");
        let line = |s: &mut String, k: &str, v: &str| {
            s.push_str(k);
            s.push(' ');
            s.push_str(v);
            s.push('\n');
        };
        line(&mut s, "character", &p.character);
        line(&mut s, "complexity", &p.complexity.to_string());
        line(&mut s, "intensity", &p.intensity.to_string());
        line(&mut s, "kick", &format!("{} {}", p.kick_snare.level as u8, p.kick_snare.variation));
        line(&mut s, "cymbals", &format!("{} {}", p.cymbals.level as u8, p.cymbals.variation));
        line(&mut s, "percussion", &format!("{} {}", p.percussion.level as u8, p.percussion.variation));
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
        line(&mut s, "toms_level", &(p.toms_level as u8).to_string());
        line(&mut s, "crashes_level", &(p.crashes_level as u8).to_string());
        line(&mut s, "toms", &p.toms.to_string());
        line(&mut s, "cymbal_choice", &p.cymbal_choice.to_string());
        line(&mut s, "perc_choice", &p.perc_choice.to_string());
        line(&mut s, "brush_taps", &(p.brush_taps as u8).to_string());
        line(&mut s, "piece", &p.piece_complexity.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
        line(&mut s, "phrase_variation", &p.phrase_variation.to_string());
        line(&mut s, "seed", &p.seed.to_string());
        line(&mut s, "bars", &self.bars.to_string());
        line(&mut s, "kit", self.kit.as_deref().unwrap_or(""));
        line(&mut s, "groove", self.groove.as_deref().unwrap_or(""));
        for (i, row) in self.manual.steps.iter().enumerate() {
            let bits: String = row.iter().map(|b| if *b { '1' } else { '0' }).collect();
            line(&mut s, &format!("manual{i}"), &bits);
        }
        let muted: String = self.manual.muted.iter().map(|b| if *b { '1' } else { '0' }).collect();
        line(&mut s, "muted", &muted);
        self.dmd.write_lines(&mut |k, v| line(&mut s, k, v));
        self.mixer.write_lines(&mut |k, v| line(&mut s, k, v));
        s
    }

    pub fn read(text: &str) -> Option<Session> {
        let mut s = Session::default();
        let mut saw = false;
        let mut saw_dmd = false;
        let mut version = 1u32;
        for raw in text.lines() {
            let raw = raw.trim();
            if raw.is_empty() || raw.starts_with("jdrummer") {
                if let Some(rest) = raw.strip_prefix("jdrummer") {
                    saw = true;
                    version = rest.trim().parse().unwrap_or(1);
                }
                continue;
            }
            let Some((k, v)) = raw.split_once(' ') else { continue };
            let p = &mut s.params;
            let legacy = version < 2;
            match k {
                "character" => p.character = v.to_string(),
                "complexity" => p.complexity = v.parse().unwrap_or(p.complexity),
                "intensity" => p.intensity = v.parse().unwrap_or(p.intensity),
                "kick" => p.kick_snare = parse_section(v, legacy),
                "cymbals" => p.cymbals = parse_section(v, legacy),
                "percussion" => p.percussion = parse_section(v, legacy),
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
                "toms_on" => p.toms_level = lg_players::drummer::KitLevel::from_legacy(v.parse().unwrap_or(1)),
                "crashes_on" => p.crashes_level = lg_players::drummer::KitLevel::from_legacy(v.parse().unwrap_or(1)),
                "toms_level" => p.toms_level = lg_players::drummer::KitLevel::from_u8(v.parse().unwrap_or(3)),
                "crashes_level" => p.crashes_level = lg_players::drummer::KitLevel::from_u8(v.parse().unwrap_or(3)),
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
                "kit" => s.kit = if v.is_empty() { None } else { Some(v.to_string()) },
                "groove" => s.groove = if v.is_empty() { None } else { Some(v.to_string()) },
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
                other if s.dmd.read_line(other, v) => saw_dmd = true,
                other if s.mixer.read_line(other, v) => {}
                _ => {}
            }
        }
        if !saw && text.trim().is_empty() {
            return None;
        }
        if !saw_dmd {
            if let Some(style) = s.kit.as_deref().and_then(|id| id.strip_prefix("dmd:")).and_then(|n| n.parse().ok()) {
                s.dmd = DmdDoc::from_style(style);
            }
        } else {
            s.dmd.touch();
        }
        s.preview = false;
        s.rebuild();
        Some(s)
    }
}

fn parse_section(v: &str, legacy: bool) -> lg_players::drummer::KitSection {
    let mut it = v.split_whitespace();
    let n = it.next().and_then(|x| x.parse().ok()).unwrap_or(if legacy { 1 } else { 3 });
    let variation = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let level = if legacy {
        lg_players::drummer::KitLevel::from_legacy(n)
    } else {
        lg_players::drummer::KitLevel::from_u8(n)
    };
    lg_players::drummer::KitSection { level, variation }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lg_players::character::Character;

    #[test]
    fn kit_override_changes_key_survives_save_and_character_keeps_it() {
        let mut s = Session::default();
        let character = s.params.character.clone();
        let notes = s.notes.clone();
        let before = s.kit_key();
        s.choose_kit("synth:2");
        assert_eq!(s.kit_key(), "synth:2");
        assert_ne!(s.kit_key(), before);
        assert_eq!(s.params.character, character);
        assert_eq!(s.notes, notes);

        let loaded = Session::read(&s.write()).unwrap();
        assert_eq!(loaded.kit_key(), "synth:2");
        assert_eq!(loaded.params.character, character);
        assert_eq!(loaded.notes, notes);

        s.choose_character(Character::find("Night Trap").unwrap());
        assert_eq!(s.kit.as_deref(), Some("synth:2"));
        assert_eq!(s.kit_key(), "synth:2");
        assert!(s.groove.is_none());
    }

    #[test]
    fn groove_keeps_kit_and_controls_change_the_phrase() {
        let mut s = Session::default();
        s.choose_kit("synth:2");
        s.choose_groove("rockballad/rockballad_01");
        assert_eq!(s.groove.as_deref(), Some("rockballad/rockballad_01"));
        assert_eq!(s.kit_key(), "synth:2");
        assert_eq!(s.signature, (4, 4));
        assert!(!s.notes.is_empty());
        let notes = s.notes.clone();

        s.choose_kit("sample:drums-modern:0");
        assert_eq!(s.kit_key(), "sample:drums-modern:0");
        assert_eq!(s.notes, notes);

        s.params.complexity = 0.05;
        s.params.intensity = 0.2;
        s.rebuild();
        assert_ne!(s.notes, notes);

        s.params.complexity = 0.41;
        s.params.intensity = 0.87;
        s.params.humanize = 1.0;
        s.params.swing = 1.0;
        s.rebuild();
        let shaped = s.notes.clone();
        assert_ne!(shaped, notes);

        s.params.kick_snare.level = lg_players::drummer::KitLevel::Off;
        s.rebuild();
        assert_ne!(s.notes, shaped);
        assert!(s.notes.iter().all(|n| !matches!(lg_players::kit::family_of_note(n.pitch), lg_players::kit::Family::Kick | lg_players::kit::Family::Snare)));

        let saved = s.write();
        let loaded = Session::read(&saved).unwrap();
        assert_eq!(loaded.groove.as_deref(), Some("rockballad/rockballad_01"));
        assert_eq!(loaded.kit_key(), "sample:drums-modern:0");
        assert_eq!(loaded.notes, s.notes);

        let generated = {
            let mut d = Session::default();
            d.choose_kit("sample:drums-modern:0");
            d.choose_character(d.params.character());
            d.notes
        };
        s.choose_character(s.params.character());
        assert!(s.groove.is_none());
        assert_eq!(s.kit_key(), "sample:drums-modern:0");
        assert_eq!(s.signature, (4, 4));
        assert_eq!(s.notes, generated);
    }

    #[test]
    fn drum_machine_kit_remaps_groove_notes() {
        let mut s = Session::default();
        s.choose_groove("rockballad/rockballad_01");
        let acoustic = s.notes.clone();
        s.choose_kit("dmd:1");
        assert_eq!(s.kit_key(), "dmd:1");
        assert_eq!(s.groove.as_deref(), Some("rockballad/rockballad_01"));
        assert_eq!(s.notes.len(), acoustic.len());
        assert!(s.notes.iter().zip(acoustic.iter()).all(|(a, b)| a.pos == b.pos));
        assert!(s.notes.iter().all(|n| n.pitch >= 36));
    }

    #[test]
    fn waltz_groove_uses_its_own_bar_length() {
        let mut s = Session::default();
        s.choose_groove("broadwaywaltz/broadwaywaltz_04");
        assert_eq!(s.signature, (3, 4));
        assert_eq!(s.length_ticks(), 8 * 2880);
        assert!(!s.notes.is_empty());
        assert!(s.notes.iter().all(|n| n.pos < s.length_ticks()));
    }

    #[test]
    fn old_save_without_kit_follows_the_drummer() {
        let s = Session::default();
        let text: String = s.write().lines().filter(|l| !l.starts_with("kit ")).collect::<Vec<_>>().join("\n");
        let loaded = Session::read(&text).unwrap();
        assert!(loaded.kit.is_none());
        assert_eq!(loaded.kit_key(), s.kit_key());
    }

    #[test]
    fn kit_search_finds_character_kit_names() {
        let coast: Vec<_> = KITS.iter().filter(|k| kit_matches(k, "Coast")).map(|k| k.id).collect();
        assert_eq!(coast, ["sample:drums-modern:0"]);
        let door: Vec<_> = KITS.iter().filter(|k| kit_matches(k, "Door")).map(|k| k.id).collect();
        assert_eq!(door, ["dmd:4"]);
        assert!(KITS.iter().filter(|k| kit_matches(k, "")).count() == KITS.len());
    }

    #[test]
    fn soundfont_kit_can_be_chosen_saved_and_keeps_gm_groove_map() {
        let _guard = soundfonts::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        soundfonts::set_test_roots(None, None);
        let kits = soundfonts::kits();
        let kit = kits.iter().find(|k| k.file == "Standard.sf2").expect("Standard SoundFont kit");
        let mut s = Session::default();
        s.choose_kit("synth:2");
        s.choose_groove("rockballad/rockballad_01");
        let acoustic = s.notes.clone();
        s.choose_kit(&kit.id);
        assert_eq!(s.kit_key(), kit.id);
        assert_eq!(s.kit_label(), format!("SoundFont {}", kit.name));
        assert_eq!(s.groove.as_deref(), Some("rockballad/rockballad_01"));
        assert_eq!(s.kit_map(), lg_players::kit::KitMap::DrumKitDesigner);
        assert_eq!(s.notes, acoustic);

        s.choose_character(Character::find("Night Trap").unwrap());
        assert_eq!(s.kit.as_deref(), Some(kit.id.as_str()));
        assert_eq!(s.kit_key(), kit.id);

        let loaded = Session::read(&s.write()).unwrap();
        assert_eq!(loaded.kit_key(), kit.id);
        assert!(browser_kits().iter().any(|k| k.id == kit.id && k.group == "SoundFont"));
        assert!(browser_kits().iter().any(|k| browser_kit_matches(k, "SoundFont") && k.id == kit.id));
        assert!(browser_kits().iter().any(|k| browser_kit_matches(k, "Standard") && k.aliases.iter().any(|a| a == "Standard.sf2")));
    }

    #[test]
    fn designer_pads_and_samples_survive_save() {
        let mut s = Session::default();
        s.choose_kit("dmd:0");
        s.dmd.volume = -3.0;
        s.dmd.pads[0].tune = 2.5;
        s.dmd.pads[0].level = -6.0;
        s.dmd.pads[0].name = "My Kick".into();
        s.dmd.pads[0].sample = Some("/tmp/my kick.wav".into());
        s.dmd.muted[1] = true;
        s.dmd.soloed[2] = true;
        s.dmd.touch();
        let loaded = Session::read(&s.write()).unwrap();
        assert_eq!(loaded.kit_key(), "dmd:0");
        assert!((loaded.dmd.volume - -3.0).abs() < 1e-4);
        assert!((loaded.dmd.pads[0].tune - 2.5).abs() < 1e-4);
        assert_eq!(loaded.dmd.pads[0].name, "My Kick");
        assert_eq!(loaded.dmd.pads[0].sample.as_deref(), Some("/tmp/my kick.wav"));
        assert!(loaded.dmd.muted[1]);
        assert!(loaded.dmd.soloed[2]);
        assert!(loaded.write().starts_with("jdrummer 2\n"));
    }

    #[test]
    fn designer_keeps_the_selected_kit_and_saves_a_loaded_source() {
        let mut s = Session::default();
        s.choose_kit("synth:0");
        assert_eq!(s.ensure_designer_kit().as_deref(), Some("synth:0"));
        assert_eq!(s.kit_key(), "synth:0");

        let paths = std::array::from_fn(|i| format!("/tmp/kit-synth-0-{}.wav", 36 + i));
        let names = std::array::from_fn(|i| crate::dmd::gm_drum_name(36 + i as u8).to_string());
        s.finish_designer_load("synth:0", &paths, &names);
        assert_eq!(s.kit_key(), "dmd:0");
        assert_eq!(s.dmd.source.as_deref(), Some("synth:0"));
        assert_eq!(s.designer_kit_id(), "synth:0");
        assert_eq!(s.kit_label(), "Synthesized Studio Kit");
        assert_eq!(s.dmd.pads[0].sample.as_deref(), Some("/tmp/kit-synth-0-36.wav"));
        assert_eq!(s.dmd.pads[0].kit_sample.as_deref(), Some("/tmp/kit-synth-0-36.wav"));
        assert_eq!(s.ensure_designer_kit(), None);

        s.dmd.pads[0].sample = Some("/tmp/user kick.wav".into());
        s.dmd.pads[0].name = "User Kick".into();
        s.dmd.clear_pad(36);
        assert_eq!(s.dmd.pads[0].sample.as_deref(), Some("/tmp/kit-synth-0-36.wav"));

        let loaded = Session::read(&s.write()).unwrap();
        assert_eq!(loaded.kit_key(), "dmd:0");
        assert_eq!(loaded.dmd.source.as_deref(), Some("synth:0"));
        assert_eq!(loaded.dmd.pads[0].sample.as_deref(), Some("/tmp/kit-synth-0-36.wav"));
        assert_eq!(loaded.dmd.pads[0].kit_sample.as_deref(), Some("/tmp/kit-synth-0-36.wav"));
        assert!(loaded.write().starts_with("jdrummer 2\n"));

        loaded_style_clears_rendered_samples();
    }

    #[test]
    fn kit_levels_survive_save_and_legacy_on_off() {
        use lg_players::drummer::{KitLevel, KitSection};

        let mut s = Session::default();
        s.params.kick_snare = KitSection { level: KitLevel::Low, variation: 2 };
        s.params.cymbals = KitSection { level: KitLevel::Medium, variation: 1 };
        s.params.percussion = KitSection { level: KitLevel::High, variation: 0 };
        s.params.toms_level = KitLevel::Off;
        s.params.crashes_level = KitLevel::Low;
        let loaded = Session::read(&s.write()).unwrap();
        assert_eq!(loaded.params.kick_snare.level, KitLevel::Low);
        assert_eq!(loaded.params.kick_snare.variation, 2);
        assert_eq!(loaded.params.cymbals.level, KitLevel::Medium);
        assert_eq!(loaded.params.percussion.level, KitLevel::High);
        assert_eq!(loaded.params.toms_level, KitLevel::Off);
        assert_eq!(loaded.params.crashes_level, KitLevel::Low);

        let legacy = "jdrummer 1\ncharacter Open Rock\nkick 1 0\ncymbals 0 0\npercussion 1 3\ntoms_on 1\ncrashes_on 0\n";
        let old = Session::read(legacy).unwrap();
        assert_eq!(old.params.kick_snare.level, KitLevel::High);
        assert_eq!(old.params.cymbals.level, KitLevel::Off);
        assert_eq!(old.params.percussion.level, KitLevel::High);
        assert_eq!(old.params.percussion.variation, 3);
        assert_eq!(old.params.toms_level, KitLevel::High);
        assert_eq!(old.params.crashes_level, KitLevel::Off);
    }

    #[test]
    fn mixer_settings_survive_save_and_old_sessions_keep_defaults() {
        let mut s = Session::default();
        s.mixer.channels[0].volume = 0.4;
        s.mixer.channels[0].pan = -0.5;
        s.mixer.channels[0].mute = true;
        s.mixer.channels[1].volume = 1.2;
        s.mixer.master = 0.8;
        let loaded = Session::read(&s.write()).unwrap();
        assert!((loaded.mixer.channels[0].volume - 0.4).abs() < 1e-5);
        assert!((loaded.mixer.channels[0].pan + 0.5).abs() < 1e-5);
        assert!(loaded.mixer.channels[0].mute);
        assert!((loaded.mixer.channels[1].volume - 1.2).abs() < 1e-5);
        assert!((loaded.mixer.master - 0.8).abs() < 1e-5);
        assert!(loaded.write().starts_with("jdrummer 2\n"));

        let text: String = s.write().lines().filter(|l| !l.starts_with("mixer")).collect::<Vec<_>>().join("\n");
        let old = Session::read(&text).unwrap();
        assert_eq!(old.mixer, Mixer::default());

        let legacy = format!("{text}\nmixer_master 1\nmixer0 0.5 -0.25 0.7 1\n");
        let from_comp = Session::read(&legacy).unwrap();
        assert!((from_comp.mixer.channels[0].volume - 0.5).abs() < 1e-5);
        assert!((from_comp.mixer.channels[0].pan + 0.25).abs() < 1e-5);
        assert!(from_comp.mixer.channels[0].mute);
    }

    #[test]
    fn percussion_slider_changes_the_phrase() {
        use lg_players::drummer::{KitLevel, KitSection};
        use lg_players::kit::{family_of_note, Family};

        let mut s = Session::default();
        s.params.percussion = KitSection::AUTO;
        s.rebuild();
        let count = |s: &Session| s.notes.iter().filter(|n| family_of_note(n.pitch) == Family::Percussion || n.pitch == 39).count();
        let high = count(&s);
        assert!(high > 0, "percussion High");

        s.params.percussion.level = KitLevel::Medium;
        s.rebuild();
        let medium = count(&s);
        s.params.percussion.level = KitLevel::Low;
        s.rebuild();
        let low = count(&s);
        s.params.percussion.level = KitLevel::Off;
        s.rebuild();
        assert_eq!(count(&s), 0);
        assert!(low > 0, "percussion Low still plays");
        assert!(low < medium, "Low {low} < Medium {medium}");
        assert!(medium < high, "Medium {medium} < High {high}");

        s.params.percussion.level = KitLevel::Low;
        s.rebuild();
        let mid = s.length_ticks() / 2;
        let perc = |n: &lg_players::Note| family_of_note(n.pitch) == Family::Percussion || n.pitch == 39;
        assert!(s.notes.iter().any(|n| perc(n) && n.pos < mid), "Low percussion in the first half");
        assert!(s.notes.iter().any(|n| perc(n) && n.pos >= mid), "Low percussion in the second half");
    }

    #[test]
    fn groove_percussion_slider_plays_when_the_midi_has_none() {
        use lg_players::drummer::{KitLevel, KitSection};
        use lg_players::kit::{family_of_note, Family};

        let mut s = Session::default();
        s.choose_groove("rockballad/rockballad_01");
        let perc = |s: &Session| s.notes.iter().filter(|n| family_of_note(n.pitch) == Family::Percussion || n.pitch == 39).count();
        s.params.percussion = KitSection::OFF;
        s.rebuild();
        assert_eq!(perc(&s), 0);
        s.params.percussion.level = KitLevel::High;
        s.rebuild();
        let high = perc(&s);
        assert!(high > 0, "rockballad High percussion");
        s.params.percussion.level = KitLevel::Low;
        s.rebuild();
        let low = perc(&s);
        assert!(low > 0 && low < high, "Low {low} < High {high}");
        s.choose_groove("16beat1/16beat1_01");
        s.params.percussion.level = KitLevel::High;
        s.rebuild();
        assert!(s.notes.iter().any(|n| n.pitch == 70), "MIDI 110 maps to shaker");
        assert!(s.notes.iter().all(|n| n.pitch != 110), "unplayable 110 is remapped");
    }

    #[test]
    fn custom_groove_survives_save_and_follows_controls() {
        let _guard = grooves::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("jdrummer-session-custom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let src = grooves::catalog().iter().find(|g| g.id == "rockballad/rockballad_01").unwrap();
        std::fs::write(tmp.join("savedbeat.mid"), src.bytes).unwrap();
        grooves::set_test_dirs(Some(vec![tmp.clone()]), Some(tmp.clone()));

        let mut s = Session::default();
        s.choose_groove("custom/savedbeat");
        assert_eq!(s.groove.as_deref(), Some("custom/savedbeat"));
        assert_eq!(s.groove_label().as_deref(), Some("savedbeat"));
        let notes = s.notes.clone();
        s.params.complexity = 0.05;
        s.params.intensity = 0.2;
        s.rebuild();
        assert_ne!(s.notes, notes);

        let loaded = Session::read(&s.write()).unwrap();
        assert_eq!(loaded.groove.as_deref(), Some("custom/savedbeat"));
        assert_eq!(loaded.notes, s.notes);

        grooves::set_test_dirs(None, None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn loaded_style_clears_rendered_samples() {
        let mut s = Session::default();
        let paths = std::array::from_fn(|i| format!("/tmp/kit-{i}.wav"));
        let names = std::array::from_fn(|i| crate::dmd::gm_drum_name(36 + i as u8).to_string());
        s.finish_designer_load("sf2:Standard.sf2:128:0", &paths, &names);
        s.choose_kit("dmd:1");
        assert_eq!(s.kit_key(), "dmd:1");
        assert!(s.dmd.source.is_none());
        assert!(s.dmd.pads[0].sample.is_none());
        assert!(s.dmd.pads[0].kit_sample.is_none());
    }
}
