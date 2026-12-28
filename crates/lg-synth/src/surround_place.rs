//! Voice placement in a surround bed, shared by the surround instances of ES2 and Sculpture:
//! a pan position (-1 left … +1 right) becomes an angle through Surround Range (0…360 degrees:
//! at 360 a full sawtooth LFO on Pan circles the sound once round the room), and Surround
//! Diversity spreads it over the speakers (0: only the two nearest, 1: all equally).

use lg_dsp::surround::{self as sr, Format};

/// The speakers of a surround format that take placed sound: no LFE, no height channels.
#[derive(Clone, Debug)]
pub struct Bed {
    pub format: Format,
    /// Number of channels of the format (the buffers an instrument renders into).
    pub n: usize,
    /// (channel index in the format, azimuth in degrees, -180…180, 0 = front, + = right),
    /// sorted by azimuth.
    spk: Vec<(usize, f32)>,
}

impl Bed {
    pub fn new(format: Format) -> Bed {
        let mut spk: Vec<(usize, f32)> = format
            .channels()
            .iter()
            .enumerate()
            .filter_map(|(i, &c)| {
                let (az, el) = sr::position(format, c);
                (c != sr::Ch::Lfe && el == 0.0).then_some((i, az))
            })
            .collect();
        spk.sort_by(|a, b| a.1.total_cmp(&b.1));
        Bed { format, n: format.n(), spk }
    }

    /// Where a pan position goes: `pan` -1…1 over `range` degrees centred on the front.
    pub fn angle(pan: f32, range: f32) -> f32 {
        let a = pan.clamp(-1.0, 1.0) * range.clamp(0.0, 360.0) * 0.5;
        let w = (a + 180.0).rem_euclid(360.0) - 180.0;
        // +180 and -180 are the same place; keep full range symmetrical
        if (a - 180.0).abs() < 1e-3 { 180.0 } else { w }
    }

    /// Per-channel gains (length `n`) for a source at `angle` with `diversity` 0…1; the squares
    /// of the gains sum to 1 (equal power).
    pub fn gains(&self, angle: f32, diversity: f32, out: &mut [f32]) {
        for g in out.iter_mut() {
            *g = 0.0;
        }
        let m = self.spk.len();
        if m == 0 {
            return;
        }
        let d = diversity.clamp(0.0, 1.0);
        let eq = d / m as f32;
        if m == 1 {
            out[self.spk[0].0] = 1.0;
            return;
        }
        let a = (angle + 180.0).rem_euclid(360.0) - 180.0;
        // the speaker at or just before `a` (going round), and the next one
        let mut i = m - 1;
        for (k, s) in self.spk.iter().enumerate() {
            if s.1 <= a {
                i = k;
            }
        }
        let j = (i + 1) % m;
        let (a0, mut a1) = (self.spk[i].1, self.spk[j].1);
        let mut a_rel = a;
        if a_rel < a0 {
            a_rel += 360.0;
        }
        if a1 <= a0 {
            a1 += 360.0;
        }
        let t = ((a_rel - a0) / (a1 - a0)).clamp(0.0, 1.0);
        let (p0, p1) = ((t * std::f32::consts::FRAC_PI_2).cos(), (t * std::f32::consts::FRAC_PI_2).sin());
        for (k, s) in self.spk.iter().enumerate() {
            let pair = if k == i { p0 } else if k == j { p1 } else { 0.0 };
            out[s.0] = ((1.0 - d) * pair * pair + eq).sqrt();
        }
    }

    /// Pairs of mirrored channels (left index, right index) for stereo effects.
    pub fn pairs(&self) -> Vec<(usize, usize)> {
        let ch = self.format.channels();
        let mut v = Vec::new();
        for (i, &c) in ch.iter().enumerate() {
            let m = c.mirror();
            if m != c && sr::position(self.format, c).0 < 0.0 {
                if let Some(j) = ch.iter().position(|&x| x == m) {
                    v.push((i, j));
                }
            }
        }
        v
    }
}

/// The hook for the engine: when `ins` is an ES2, a Sculpture or a Sampler, renders this block into one
/// buffer per channel of `format` (instead of `ins.render`) and returns them; None for every
/// other instrument (render those as stereo and pan them as usual).
pub fn render_surround(ins: &mut dyn lg_dsp::Instrument, format: Format, frames: usize) -> Option<Vec<Vec<f32>>> {
    let any = ins.as_any_mut()?;
    let mut out = vec![vec![0.0f32; frames]; format.n()];
    if let Some(s) = any.downcast_mut::<crate::sampler::Sampler>() {
        s.render_surround(format, &mut out);
    } else {
        return None;
    }
    Some(out)
}

