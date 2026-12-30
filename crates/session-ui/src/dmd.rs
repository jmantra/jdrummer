//! Drum Machine Designer document: 48 pads, kit knobs, mute/solo, and user sample paths.

pub const FIRST_PAD: u8 = 36;
pub const PADS: usize = 48;
pub const STYLES: &[&str] = &["Drum Synth Kit", "Analog 808", "Analog 909", "Acoustic", "Electronic Pop", "Empty Kit"];
pub const PAD_KITS: &[&str] = &["Studio Kit", "Vintage Kit", "Heavy Kit", "Brush Kit", "Analog 808", "Analog 909", "Electronic Pop", "None"];
pub const NO_KIT: u8 = 7;
pub const EMPTY_STYLE: u8 = 5;

/// One pad's drum voicing, name, and optional user sample.
#[derive(Clone, Debug, PartialEq)]
pub struct DmdPad {
    pub kit: u8,
    pub src: u8,
    pub tune: f32,
    pub level: f32,
    pub pan: f32,
    pub decay: f32,
    pub choke: u8,
    pub name: String,
    pub sample: Option<String>,
    /// Rendered kit one-shot for this pad, restored by Clear after a user sample.
    pub kit_sample: Option<String>,
}

impl DmdPad {
    fn from_layout(_note: u8, kit: u8, src: u8, tune: f32, choke: u8) -> Self {
        DmdPad {
            kit,
            src,
            tune,
            level: 0.0,
            pan: 0.0,
            decay: 1.0,
            choke,
            name: String::new(),
            sample: None,
            kit_sample: None,
        }
    }
}

/// The Designer kit the session plays and saves.
#[derive(Clone, Debug, PartialEq)]
pub struct DmdDoc {
    pub style: u8,
    pub volume: f32,
    pub room: f32,
    pub punch: f32,
    pub hat_tone: f32,
    pub wires: f32,
    pub width: f32,
    pub pads: [DmdPad; PADS],
    pub muted: [bool; PADS],
    pub soloed: [bool; PADS],
    pub rev: u64,
    /// Kit id loaded onto the pads, such as a SoundFont or sampled kit.
    pub source: Option<String>,
}

impl Default for DmdDoc {
    fn default() -> Self {
        DmdDoc::from_style(0)
    }
}

impl DmdDoc {
    pub fn from_style(style: u8) -> Self {
        let mut doc = DmdDoc {
            style: style.min(EMPTY_STYLE),
            volume: 0.0,
            room: 0.15,
            punch: 0.3,
            hat_tone: 0.0,
            wires: 1.0,
            width: 0.6,
            pads: std::array::from_fn(|k| default_pad(style, FIRST_PAD + k as u8)),
            muted: [false; PADS],
            soloed: [false; PADS],
            rev: 1,
            source: None,
        };
        doc.rev = 1;
        doc
    }

    pub fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    /// Rebuild pad drums from a style. User samples, custom names, mute, and solo stay.
    /// Rendered kit one-shots from a loaded SoundFont, sampled, or synth kit are cleared.
    pub fn apply_style(&mut self, style: u8) {
        let style = style.min(EMPTY_STYLE);
        self.style = style;
        self.source = None;
        for k in 0..PADS {
            let note = FIRST_PAD + k as u8;
            let next = default_pad(style, note);
            let rendered = self.pads[k].kit_sample.is_some() && self.pads[k].sample == self.pads[k].kit_sample;
            let sample = if rendered { None } else { self.pads[k].sample.clone() };
            let name = if rendered { String::new() } else { self.pads[k].name.clone() };
            self.pads[k] = next;
            self.pads[k].sample = sample;
            self.pads[k].name = name;
        }
        self.touch();
    }

    /// Put a rendered kit on the pads and play it through Drum Machine Designer.
    pub fn load_kit(&mut self, source: &str, paths: &[String; PADS]) {
        let names = std::array::from_fn(|i| piece_name(FIRST_PAD + i as u8).to_string());
        self.load_kit_named(source, paths, &names);
    }

    /// Put a rendered kit on the pads, naming each pad from the sound that pad plays.
    pub fn load_kit_named(&mut self, source: &str, paths: &[String; PADS], names: &[String; PADS]) {
        self.source = Some(source.to_string());
        for (i, path) in paths.iter().enumerate() {
            self.pads[i].sample = Some(path.clone());
            self.pads[i].kit_sample = Some(path.clone());
            self.pads[i].name = if names[i].is_empty() { "Empty".into() } else { names[i].clone() };
        }
        self.touch();
    }

    /// Restore the loaded kit sound, or remove a user sample on a native drum-machine pad.
    pub fn clear_pad(&mut self, note: u8) {
        let Some(pad) = self.pad_mut(note) else { return };
        if let Some(kit) = pad.kit_sample.clone() {
            pad.sample = Some(kit);
            if pad.name.is_empty() {
                pad.name = piece_name(note).to_string();
            }
        } else {
            pad.sample = None;
            pad.name.clear();
        }
        self.touch();
    }

    pub fn pad_mut(&mut self, note: u8) -> Option<&mut DmdPad> {
        let i = note.checked_sub(FIRST_PAD)? as usize;
        self.pads.get_mut(i)
    }

    pub fn pad(&self, note: u8) -> Option<&DmdPad> {
        let i = note.checked_sub(FIRST_PAD)? as usize;
        self.pads.get(i)
    }

    pub fn index(note: u8) -> Option<usize> {
        let i = note.checked_sub(FIRST_PAD)? as usize;
        (i < PADS).then_some(i)
    }

    /// User or sample name if set, otherwise piece plus kit.
    pub fn pad_name(&self, note: u8) -> String {
        let Some(pad) = self.pad(note) else { return String::new() };
        if !pad.name.is_empty() {
            return pad.name.clone();
        }
        if let Some(path) = pad.sample.as_deref() {
            return std::path::Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Sample")
                .to_string();
        }
        if pad.kit >= NO_KIT {
            return String::new();
        }
        format!("{} ({})", piece_name(pad.src), PAD_KITS.get(pad.kit as usize).copied().unwrap_or("Kit"))
    }

    pub fn write_lines(&self, line: &mut dyn FnMut(&str, &str)) {
        line("dmd_style", &self.style.to_string());
        if let Some(source) = self.source.as_deref() {
            line("dmd_source", source);
        }
        line(
            "dmd_kit",
            &format!("{} {} {} {} {} {}", self.volume, self.room, self.punch, self.hat_tone, self.wires, self.width),
        );
        let muted: String = self.muted.iter().map(|b| if *b { '1' } else { '0' }).collect();
        let soloed: String = self.soloed.iter().map(|b| if *b { '1' } else { '0' }).collect();
        line("dmd_mute", &muted);
        line("dmd_solo", &soloed);
        for (i, pad) in self.pads.iter().enumerate() {
            line(
                "dmd_pad",
                &format!("{i} {} {} {} {} {} {} {}", pad.kit, pad.src, pad.tune, pad.level, pad.pan, pad.decay, pad.choke),
            );
            if !pad.name.is_empty() {
                line("dmd_name", &format!("{i} {}", pad.name));
            }
            if let Some(path) = pad.sample.as_deref() {
                line("dmd_sample", &format!("{i} {path}"));
            }
            if let Some(path) = pad.kit_sample.as_deref() {
                line("dmd_kit_sample", &format!("{i} {path}"));
            }
        }
    }

    pub fn read_line(&mut self, key: &str, value: &str) -> bool {
        match key {
            "dmd_style" => {
                self.style = value.parse().unwrap_or(self.style).min(EMPTY_STYLE);
                true
            }
            "dmd_source" => {
                self.source = if value.is_empty() { None } else { Some(value.to_string()) };
                true
            }
            "dmd_kit" => {
                let n: Vec<f32> = value.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if let Some(v) = n.first() {
                    self.volume = *v;
                }
                if let Some(v) = n.get(1) {
                    self.room = *v;
                }
                if let Some(v) = n.get(2) {
                    self.punch = *v;
                }
                if let Some(v) = n.get(3) {
                    self.hat_tone = *v;
                }
                if let Some(v) = n.get(4) {
                    self.wires = *v;
                }
                if let Some(v) = n.get(5) {
                    self.width = *v;
                }
                true
            }
            "dmd_mute" => {
                for (i, c) in value.chars().take(PADS).enumerate() {
                    self.muted[i] = c == '1';
                }
                true
            }
            "dmd_solo" => {
                for (i, c) in value.chars().take(PADS).enumerate() {
                    self.soloed[i] = c == '1';
                }
                true
            }
            "dmd_pad" => {
                let mut it = value.split_whitespace();
                let Some(i) = it.next().and_then(|x| x.parse::<usize>().ok()) else { return true };
                if i >= PADS {
                    return true;
                }
                let pad = &mut self.pads[i];
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.kit = v;
                }
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.src = v;
                }
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.tune = v;
                }
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.level = v;
                }
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.pan = v;
                }
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.decay = v;
                }
                if let Some(v) = it.next().and_then(|x| x.parse().ok()) {
                    pad.choke = v;
                }
                true
            }
            "dmd_name" => {
                if let Some((i, name)) = value.split_once(' ') {
                    if let Ok(i) = i.parse::<usize>() {
                        if i < PADS {
                            self.pads[i].name = name.to_string();
                        }
                    }
                }
                true
            }
            "dmd_sample" => {
                if let Some((i, path)) = value.split_once(' ') {
                    if let Ok(i) = i.parse::<usize>() {
                        if i < PADS && !path.is_empty() {
                            self.pads[i].sample = Some(path.to_string());
                        }
                    }
                }
                true
            }
            "dmd_kit_sample" => {
                if let Some((i, path)) = value.split_once(' ') {
                    if let Ok(i) = i.parse::<usize>() {
                        if i < PADS && !path.is_empty() {
                            self.pads[i].kit_sample = Some(path.to_string());
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }
}

pub fn note_name(n: u8) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", N[n as usize % 12], n as i32 / 12 - 2)
}

pub fn piece_name(src: u8) -> &'static str {
    match src {
        35 | 36 => "Kick",
        37 => "Rim",
        38 | 40 => "Snare",
        39 => "Clap",
        41 | 43 | 45 | 47 | 48 | 50 => "Tom",
        42 | 44 | 46 => "Hi-Hat",
        49 | 57 => "Crash",
        51 | 59 => "Ride",
        _ => "Perc",
    }
}

/// General MIDI drum name for a note, used when a kit has no sample name of its own.
pub fn gm_drum_name(note: u8) -> &'static str {
    match note {
        35 | 36 => "Kick",
        37 => "Rim",
        38 | 40 => "Snare",
        39 => "Clap",
        41 | 43 | 45 | 47 | 48 | 50 => "Tom",
        42 | 44 | 46 => "Hi-Hat",
        49 | 57 => "Crash",
        51 | 59 => "Ride",
        52 => "China",
        53 => "Ride Bell",
        54 => "Tambourine",
        55 => "Splash",
        56 => "Cowbell",
        60 | 61 => "Bongo",
        62 | 63 | 64 => "Conga",
        _ => "Perc",
    }
}

/// Readable pad label from a SoundFont sample or instrument name.
pub fn clean_pad_name(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches(".wav").trim_end_matches(".flac").to_string();
    if let Some((head, rest)) = s.split_once('-') {
        if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
            s = rest.to_string();
        }
    }
    if let Some((stem, tail)) = s.rsplit_once('-') {
        if tail.chars().all(|c| c.is_ascii_digit()) {
            s = stem.to_string();
        }
    }
    let s = s.replace('_', " ");
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, c) in chars.iter().copied().enumerate() {
        if i > 0 && c.is_ascii_uppercase() && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit()) {
            out.push(' ');
        }
        if c == '-' {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { "Empty".into() } else { out }
}

/// Drum family used to check that a pad label matches the sound it plays.
pub fn sound_family(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.is_empty() || n == "empty" || n.contains("dead air") {
        return "empty";
    }
    const KEYS: &[(&str, &str)] = &[
        ("floor tom", "tom"),
        ("floortom", "tom"),
        ("floor edge", "tom"),
        ("flooredge", "tom"),
        ("tom", "tom"),
        ("hi-hat", "hat"),
        ("hihat", "hat"),
        ("hat", "hat"),
        ("hhcl", "hat"),
        ("hhpd", "hat"),
        ("hhop", "hat"),
        ("crash", "cymbal"),
        ("splash", "cymbal"),
        ("china", "cymbal"),
        ("cymbal", "cymbal"),
        ("ride", "ride"),
        ("kick", "kick"),
        ("cajonthump", "kick"),
        ("cajon thump", "kick"),
        ("snare", "snare"),
        ("sidestick", "snare"),
        ("side stick", "snare"),
        ("stickclick", "snare"),
        ("stick click", "snare"),
        ("rim", "snare"),
        ("clap", "clap"),
        ("conga", "conga"),
        ("bongo", "bongo"),
        ("cowbell", "perc"),
        ("tambourine", "perc"),
        ("shaker", "perc"),
        ("maraca", "perc"),
        ("clave", "perc"),
    ];
    for (needle, family) in KEYS {
        if n.contains(needle) {
            return family;
        }
    }
    "perc"
}

fn default_pad(style: u8, note: u8) -> DmdPad {
    let kit = match style {
        1 => 4,
        2 => 5,
        3 => 0,
        EMPTY_STYLE => NO_KIT,
        _ => 6,
    };
    let mut src = note;
    let mut tune = 0.0;
    let mut choke = if (42..=46).contains(&note) && note % 2 == 0 { 1 } else { 0 };
    let mut pad_kit = kit;
    if style == 0 {
        if let Some((k, s, t)) = style0(note) {
            pad_kit = k;
            src = s;
            tune = t;
        }
        if note == 54 {
            choke = 1;
        }
    }
    DmdPad::from_layout(note, pad_kit, src, tune, choke)
}

fn style0(note: u8) -> Option<(u8, u8, f32)> {
    Some(match note {
        36 => (6, 36, 0.0),
        37 => (6, 37, 0.0),
        38 => (5, 38, 0.0),
        39 => (6, 39, 0.0),
        40 => (6, 38, 2.0),
        41 => (6, 41, 0.0),
        42 => (6, 42, 0.0),
        43 => (6, 45, 0.0),
        44 => (6, 44, 0.0),
        45 => (6, 48, 0.0),
        46 => (6, 46, 0.0),
        47 => (4, 36, -3.0),
        48 => (5, 36, 0.0),
        49 => (6, 49, 0.0),
        50 => (4, 37, 2.0),
        51 => (6, 51, 0.0),
        52 => (4, 40, 0.0),
        53 => (4, 75, 0.0),
        54 => (4, 42, 1.0),
        55 => (5, 53, 5.0),
        56 => (5, 39, -2.0),
        57 => (4, 56, 0.0),
        58 => (5, 56, -5.0),
        59 => (4, 36, -6.0),
        60 => (0, 36, 0.0),
        61 => (6, 64, -5.0),
        62 => (6, 82, 0.0),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_drum_machine_pad_names_follow_the_played_source() {
        let doc = DmdDoc::from_style(0);
        assert!(doc.pad_name(36).starts_with("Kick"), "{}", doc.pad_name(36));
        assert!(doc.pad_name(43).starts_with("Tom"), "{}", doc.pad_name(43));
        assert!(doc.pad_name(48).starts_with("Kick"), "pad 48 plays Kick 1, got {}", doc.pad_name(48));
        assert!(doc.pad_name(50).starts_with("Rim"), "pad 50 plays Rim 2, got {}", doc.pad_name(50));
        assert_eq!(sound_family(&doc.pad_name(48)), "kick");
        assert_ne!(sound_family(&doc.pad_name(48)), "tom");
    }

    #[test]
    fn cleaned_avl_sample_names_keep_the_real_drum() {
        assert_eq!(clean_pad_name("48-HatSwish-01"), "Hat Swish");
        assert_eq!(clean_pad_name("50-Crash1Choke-01"), "Crash1 Choke");
        assert_eq!(sound_family("Hat Swish"), "hat");
        assert_eq!(sound_family("Crash1 Choke"), "cymbal");
        assert_eq!(sound_family("Floor Tom"), "tom");
        assert_ne!(sound_family("Hat Swish"), "tom");
    }
}
