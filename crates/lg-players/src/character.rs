//! The Session Drummer characters, one [`Style`] each. Display names are ours. `seed_key` keeps
//! a character's groove the same if the name changes.

use crate::kit::KitMap;

/// The genres in the drummer browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Genre {
    Rock,
    Songwriter,
    Alternative,
    RnB,
    Electronic,
    HipHop,
    ElectronicAlternative,
    Percussion,
}

impl Genre {
    pub fn name(self) -> &'static str {
        match self {
            Genre::Rock => "Rock",
            Genre::Songwriter => "Songwriter",
            Genre::Alternative => "Alternative",
            Genre::RnB => "R&B",
            Genre::Electronic => "Electronic",
            Genre::HipHop => "Hip Hop",
            Genre::ElectronicAlternative => "Alternative",
            Genre::Percussion => "Percussion",
        }
    }

    /// The drummer type the genre is listed under.
    pub fn electronic(self) -> bool {
        matches!(self, Genre::Electronic | Genre::HipHop | Genre::ElectronicAlternative)
    }
}

/// What the groove is built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Groove {
    /// Kick on the downbeat, snare on the backbeats (2 and 4)
    Backbeat,
    /// Driving eighths, kick and snare busy (punk, garage)
    Driving,
    /// Kick on every beat, snare / clap on the backbeats, open hats on the off-beats
    FourOnFloor,
    /// Half-time: the snare on beat 3 (dubstep, trap)
    HalfTime,
    /// Swung sixteenths, a lazy kick and hard backbeat (boom bap)
    BoomBap,
    /// Trap: half-time snare, hats rolling in 16ths, 32nds and triplets, a syncopated kick
    Trap,
    /// Brushes: swept, soft, the snare carries the time
    Brush,
    /// Hand percussion only
    Percussion,
}

/// How a character plays: our own settings for the generator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub groove: Groove,
    /// 0 eighth-note hats .. 1 sixteenth-note hats (at full complexity)
    pub sixteenths: f32,
    /// default swing (0..1) and whether it swings sixteenths
    pub swing: f32,
    pub swing_sixteenths: bool,
    /// how much the kick wanders off the beat (0 plain .. 1 busy, syncopated)
    pub kick_syncopation: f32,
    /// toms in fills (0 snare-only fills .. 1 around the kit)
    pub toms: f32,
    /// the ride instead of the hats in loud sections (0 never .. 1 always)
    pub ride: f32,
    /// open hats now and then (0..1)
    pub open_hats: f32,
    /// ghost-note habit (scales the Ghost Notes control)
    pub ghosts: f32,
    /// velocity range (how far soft and loud strokes sit apart, 1 = the Pop Rock measurement)
    pub dynamics: f32,
    /// timing looseness (scales Humanize)
    pub looseness: f32,
    /// default feel (-1 pull .. 1 push)
    pub feel: f32,
    /// clap layered on the backbeat (electronic)
    pub clap: bool,
}

impl Style {
    const fn base(groove: Groove) -> Style {
        Style {
            groove,
            sixteenths: 0.3,
            swing: 0.0,
            swing_sixteenths: true,
            kick_syncopation: 0.4,
            toms: 0.6,
            ride: 0.3,
            open_hats: 0.3,
            ghosts: 1.0,
            dynamics: 1.0,
            looseness: 1.0,
            feel: 0.0,
            clap: false,
        }
    }
}

/// One Session Player drummer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Character {
    /// Stable id, also the name in the browser.
    pub id: &'static str,
    pub name: &'static str,
    pub personality: &'static str,
    pub genre: Genre,
    /// The kit's display name.
    pub kit: &'static str,
    pub default_tempo: u32,
    pub style: Style,
    /// Groove seed. Not derived from the display name.
    pub seed_key: u64,
    /// Sampled kit id (`drums-modern`, `drums-vintage`, `drums-brush`), or empty for a drum machine.
    pub sample: &'static str,
    /// Synthesized kit index, or the drum-machine style for an electronic character.
    pub synth_kit: u8,
}

impl Character {
    pub fn kit_map(&self) -> KitMap {
        if self.genre.electronic() { KitMap::DrumMachineDesigner } else { KitMap::DrumKitDesigner }
    }

    pub fn electronic(&self) -> bool {
        self.genre.electronic()
    }

    /// Finds a character by its identifier, name or personality (case and spacing ignored).
    pub fn find(key: &str) -> Option<&'static Character> {
        let k = key.trim().to_ascii_lowercase();
        DRUMMERS.iter().find(|c| c.id.trim().eq_ignore_ascii_case(&k) || c.name.eq_ignore_ascii_case(&k) || c.personality.eq_ignore_ascii_case(&k))
    }

    /// The default drummer (Open Rock).
    pub fn default_drummer() -> &'static Character {
        &DRUMMERS[0]
    }
}

macro_rules! ch {
    ($id:expr, $name:expr, $who:expr, $genre:ident, $kit:expr, $tempo:expr, $seed:expr, $sample:expr, $synth:expr, $style:expr) => {
        Character { id: $id, name: $name, personality: $who, genre: Genre::$genre, kit: $kit, default_tempo: $tempo, style: $style, seed_key: $seed, sample: $sample, synth_kit: $synth }
    };
}

const fn with(mut s: Style, sixteenths: f32, swing: f32, kick: f32, toms: f32, ride: f32, open: f32, ghosts: f32, feel: f32) -> Style {
    s.sixteenths = sixteenths;
    s.swing = swing;
    s.kick_syncopation = kick;
    s.toms = toms;
    s.ride = ride;
    s.open_hats = open;
    s.ghosts = ghosts;
    s.feel = feel;
    s
}

const fn clap(mut s: Style) -> Style {
    s.clap = true;
    s
}

const fn eighth_swing(mut s: Style) -> Style {
    s.swing_sixteenths = false;
    s
}

const fn loose(mut s: Style, looseness: f32, dynamics: f32) -> Style {
    s.looseness = looseness;
    s.dynamics = dynamics;
    s
}

use Groove::*;

/// The drummers, in browser order.
pub static DRUMMERS: [Character; 33] = [
    // Rock
    ch!("Open Rock", "Open Rock", "Cole", Rock, "Coast", 110, 14152147849162574660, "drums-modern", 0, with(Style::base(Backbeat), 0.25, 0.0, 0.35, 0.55, 0.35, 0.2, 1.0, 0.0)),
    ch!("Vintage Rock", "Vintage Rock", "Reed", Rock, "Walnut", 110, 17035840060043741315, "drums-modern", 0, with(Style::base(Backbeat), 0.15, 0.08, 0.45, 0.8, 0.5, 0.35, 0.8, -0.05)),
    ch!("Heavy Rock", "Heavy Rock", "Axel", Rock, "Iron", 80, 8553863081325056710, "drums-modern", 2, loose(with(Style::base(Backbeat), 0.2, 0.0, 0.5, 0.9, 0.6, 0.3, 0.5, -0.1), 0.8, 0.8)),
    ch!("Fast Punk", "Fast Punk", "Nico", Rock, "Pier", 140, 9260926015918973291, "drums-modern", 0, loose(with(Style::base(Driving), 0.05, 0.0, 0.3, 0.7, 0.4, 0.4, 0.3, 0.25), 1.1, 0.8)),
    ch!("Pocket Funk", "Pocket Funk", "Jules", Rock, "Snap", 95, 8393623981228910881, "drums-modern", 0, with(Style::base(Backbeat), 0.8, 0.12, 0.7, 0.6, 0.2, 0.45, 1.5, 0.0)),
    ch!("Anthem Rock", "Anthem Rock", "Ellis", Rock, "Canal", 80, 17709816054218613422, "drums-modern", 0, with(Style::base(Backbeat), 0.5, 0.05, 0.4, 0.6, 0.4, 0.35, 1.0, -0.1)),
    // Songwriter
    ch!("Groove Writer", "Groove Writer", "Soren", Songwriter, "Dusk", 90, 16076524041960832419, "drums-modern", 0, with(Style::base(Backbeat), 0.7, 0.15, 0.55, 0.4, 0.2, 0.3, 1.4, -0.1)),
    ch!("Pop Writer", "Pop Writer", "Dana", Songwriter, "Lark", 100, 1979022416696874603, "drums-vintage", 1, with(Style::base(Backbeat), 0.4, 0.0, 0.35, 0.45, 0.25, 0.2, 1.0, 0.0)),
    ch!("Odd Writer", "Odd Writer", "Gray", Songwriter, "Lab", 100, 948659617013078896, "drums-modern", 0, with(Style::base(Backbeat), 0.6, 0.0, 0.8, 0.7, 0.3, 0.3, 1.0, 0.0)),
    ch!("Roots Writer", "Roots Writer", "Mara", Songwriter, "Cedar", 85, 15574504151561896123, "drums-vintage", 1, loose(with(Style::base(Backbeat), 0.1, 0.2, 0.3, 0.5, 0.4, 0.2, 0.8, -0.15), 1.3, 0.9)),
    ch!("Sixties Writer", "Sixties Writer", "Paige", Songwriter, "Harbor", 110, 15707848119106124831, "drums-vintage", 1, with(eighth_swing(Style::base(Backbeat)), 0.1, 0.1, 0.35, 0.7, 0.5, 0.3, 0.6, 0.0)),
    ch!("Soft Brush", "Soft Brush", "Ash", Songwriter, "Ridge", 85, 2142810367861635871, "drums-brush", 3, loose(with(eighth_swing(Style::base(Brush)), 0.0, 0.3, 0.25, 0.2, 0.1, 0.0, 0.8, -0.1), 1.3, 0.7)),
    ch!("Light Brush", "Light Brush", "Theo", Songwriter, "Velvet", 75, 9256960864637174447, "drums-brush", 3, loose(with(eighth_swing(Style::base(Brush)), 0.0, 0.2, 0.25, 0.2, 0.1, 0.0, 0.8, -0.1), 1.2, 0.7)),
    // Alternative
    ch!("Bright Indie", "Bright Indie", "Aiden", Alternative, "North", 100, 8649129557199761400, "drums-modern", 0, with(Style::base(Backbeat), 0.5, 0.0, 0.45, 0.6, 0.3, 0.25, 0.9, 0.05)),
    ch!("Disco Pop", "Disco Pop", "Nia", Alternative, "Floor", 120, 5209514034505660029, "drums-modern", 0, with(Style::base(FourOnFloor), 0.6, 0.0, 0.2, 0.4, 0.1, 0.8, 0.7, 0.05)),
    ch!("Grit Rock", "Grit Rock", "Gale", Alternative, "Bridge", 100, 7784583496890589410, "drums-modern", 0, with(Style::base(Backbeat), 0.35, 0.0, 0.45, 0.75, 0.5, 0.35, 0.8, 0.05)),
    ch!("Garage Drive", "Garage Drive", "Zed", Alternative, "Motor", 130, 17909365700927786194, "drums-modern", 0, loose(with(Style::base(Driving), 0.1, 0.0, 0.35, 0.7, 0.5, 0.45, 0.4, 0.15), 1.2, 0.85)),
    // R&B
    ch!("Modern Soul", "Modern Soul", "Rosa", RnB, "Jam", 75, 16424432479438634629, "drums-vintage", 1, with(Style::base(Backbeat), 0.8, 0.25, 0.75, 0.35, 0.1, 0.2, 1.4, -0.2)),
    ch!("Warm Soul", "Warm Soul", "Cyrus", RnB, "Honey", 90, 14150773146210091027, "drums-vintage", 1, loose(with(Style::base(Backbeat), 0.7, 0.35, 0.7, 0.4, 0.2, 0.25, 1.6, -0.3), 1.3, 1.1)),
    ch!("Stax Soul", "Stax Soul", "Benji", RnB, "Ribbon", 100, 15182903207022047811, "drums-vintage", 1, with(eighth_swing(Style::base(Backbeat)), 0.2, 0.15, 0.4, 0.5, 0.2, 0.3, 1.0, 0.0)),
    // Electronic
    ch!("Big Room", "Big Room", "Mags", Electronic, "Arena", 128, 7623884016853751539, "", 0, clap(with(Style::base(FourOnFloor), 0.5, 0.0, 0.05, 0.2, 0.1, 0.9, 0.0, 0.0))),
    ch!("Deep House", "Deep House", "Lena", Electronic, "Deep", 125, 3288228823054824913, "", 1, clap(with(Style::base(FourOnFloor), 0.8, 0.1, 0.15, 0.2, 0.1, 0.9, 0.3, 0.0))),
    ch!("Half Step", "Half Step", "Joss", Electronic, "Driver", 140, 15936352134207291270, "", 2, with(Style::base(HalfTime), 0.6, 0.0, 0.7, 0.3, 0.1, 0.2, 0.2, 0.0)),
    ch!("Club House", "Club House", "June", Electronic, "After", 120, 5080002695911682170, "", 0, clap(with(Style::base(FourOnFloor), 0.7, 0.15, 0.1, 0.2, 0.2, 0.9, 0.3, 0.0))),
    // Hip Hop
    ch!("Night Trap", "Night Trap", "Dex", HipHop, "Door", 70, 2604626227560177848, "", 4, clap(with(Style::base(Trap), 1.0, 0.0, 0.85, 0.1, 0.0, 0.05, 0.3, 0.0))),
    ch!("New Hop", "New Hop", "Ant", HipHop, "Machine", 85, 17060516029609821690, "", 4, clap(with(Style::base(BoomBap), 0.8, 0.15, 0.75, 0.2, 0.0, 0.1, 0.5, 0.0))),
    ch!("Boom Bap", "Boom Bap", "Mo", HipHop, "Crate", 85, 3178695302830080259, "", 0, with(Style::base(BoomBap), 0.4, 0.45, 0.7, 0.2, 0.0, 0.15, 0.8, -0.1)),
    ch!("Bright Trap", "Bright Trap", "Ron", HipHop, "Quake", 70, 15917156961702843256, "", 4, clap(with(Style::base(Trap), 1.0, 0.0, 0.8, 0.1, 0.0, 0.05, 0.2, 0.0))),
    // Electronic alternative
    ch!("Eighties", "Eighties", "May", ElectronicAlternative, "Neon", 100, 16858304720626883981, "", 0, clap(with(Style::base(Backbeat), 0.6, 0.0, 0.35, 0.5, 0.0, 0.3, 0.2, 0.0))),
    ch!("Synth Pop", "Synth Pop", "Dunne", ElectronicAlternative, "Lake", 120, 3190000870178500444, "", 0, clap(with(Style::base(Backbeat), 0.7, 0.0, 0.3, 0.4, 0.0, 0.4, 0.2, 0.0))),
    // Percussion
    ch!("Latin Percussion", "Latin Percussion", "Isa", Percussion, "Calle", 95, 15018124582996273604, "drums-vintage", 1, with(Style::base(Percussion), 0.8, 0.1, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0)),
    ch!("Pop Percussion", "Pop Percussion", "Quinn", Percussion, "Room", 110, 12713956819400302552, "drums-modern", 0, with(Style::base(Percussion), 0.7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0)),
    ch!("Cafe Percussion", "Cafe Percussion", "Fern", Percussion, "Cafe", 90, 11761335912553197440, "drums-vintage", 1, with(Style::base(Percussion), 0.5, 0.1, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0)),
];

/// The drummers of one genre, in Logic's order.
pub fn drummers_in(genre: Genre) -> impl Iterator<Item = &'static Character> {
    DRUMMERS.iter().filter(move |c| c.genre == genre)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roster() {
        assert_eq!(Character::find("Cole").unwrap().kit, "Coast");
        assert_eq!(Character::find("Open Rock").unwrap().name, "Open Rock");
        assert_eq!(Character::find("Stax Soul").unwrap().personality, "Benji");
        assert_eq!(drummers_in(Genre::Rock).count(), 6);
        assert!(Character::find("Night Trap").unwrap().electronic());
        assert_eq!(Character::find("Night Trap").unwrap().kit_map(), KitMap::DrumMachineDesigner);
    }
}
