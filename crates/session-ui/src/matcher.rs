//! Groove Matcher view state shared by the panel and the plug-in window.

/// One ranked library groove.
#[derive(Clone, Debug)]
pub struct GrooveMatch {
    pub id: String,
    pub genre: String,
    pub name: String,
    pub score: f32,
}

/// Result of analyzing a clip at one tempo.
#[derive(Clone, Debug, Default)]
pub struct MatchAnalysis {
    pub bpm: f32,
    pub candidates: Vec<f32>,
    pub selected_bpm: f32,
    pub onset_seconds: Vec<f64>,
    pub onset_count: usize,
    pub matches: Vec<GrooveMatch>,
}

/// How the Match tab is playing the clip and the groove.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MatchPlay {
    #[default]
    Stopped,
    Audio,
    Groove,
    Both,
}

/// What the Match tab draws each frame.
#[derive(Clone, Debug, Default)]
pub struct MatchView {
    pub file_name: String,
    pub seconds: f32,
    pub analyzing: bool,
    pub progress: u8,
    pub status: String,
    pub bpm: f32,
    pub candidates: Vec<f32>,
    pub selected_bpm: f32,
    pub custom_bpm: String,
    pub matches: Vec<GrooveMatch>,
    pub selected: Option<usize>,
    pub play: MatchPlay,
    pub has_audio: bool,
}
