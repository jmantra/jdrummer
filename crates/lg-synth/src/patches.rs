//! The patch record the sampled-kit loader asks about. Session Drummer only uses drum kits.

#[derive(Clone, Debug)]
pub struct PatchSpec {
    pub engine: Engine,
    pub settings: Vec<(u32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    DrumKit,
    Piano,
    Ensemble,
    Plucks,
    Bass,
    Other,
}
