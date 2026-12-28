//! The Zone view's Audio File Tail: a second sample played right after a zone's sample
//! (a reverb tail, a release noise), with its own Tune, Volume and Start / End.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::sampler::{Pcm, SampleData};

#[derive(Clone, Debug)]
pub struct TailDoc {
    pub file: PathBuf,
    pub audio: Option<Arc<SampleData>>,
    /// Cents, relative to the zone's own pitch.
    pub tune: f32,
    pub volume_db: f32,
    pub start: usize,
    /// 0 = to the end of the file.
    pub end: usize,
}

impl TailDoc {
    pub fn load(file: &Path) -> TailDoc {
        let audio = crate::sampler::load_sample(file).ok().map(|e| e.0);
        TailDoc { file: file.to_path_buf(), audio, tune: 0.0, volume_db: 0.0, start: 0, end: 0 }
    }
    pub fn frames(&self) -> usize {
        self.audio.as_ref().and_then(|a| a.ch.first()).map(|c| crate::sampler_doc::pcm_len(c)).unwrap_or(0)
    }
    pub fn name(&self) -> String {
        self.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// The zone's sample up to `main_end` followed by the tail (resampled to the zone's rate and
/// tuned, scaled by its volume). Returns the new sample and the new end marker.
pub fn with_tail(main: &Arc<SampleData>, main_end: usize, t: &TailDoc) -> Option<(Arc<SampleData>, usize)> {
    let a = t.audio.as_ref()?;
    let tl = t.frames();
    let (ts, te) = (t.start.min(tl), if t.end == 0 { tl } else { t.end.min(tl) });
    if te <= ts + 1 || main.ch.is_empty() {
        return None;
    }
    let step = a.rate as f64 / main.rate.max(1.0) as f64 * 2f64.powf(t.tune as f64 / 1200.0);
    let n_out = (((te - ts) as f64) / step).floor() as usize;
    let gain = lg_dsp::db_to_gain(t.volume_db);
    let nc = main.ch.len();
    let mut ch = Vec::with_capacity(nc);
    for c in 0..nc {
        let mut v: Vec<f32> = (0..main_end).map(|i| main.ch[c].at(i)).collect();
        v.reserve(n_out);
        for i in 0..n_out {
            let pos = ts as f64 + i as f64 * step;
            let (i0, fr) = (pos.floor() as usize, (pos - pos.floor()) as f32);
            let at = |k: usize| -> f32 {
                if nc == 1 && a.ch.len() > 1 {
                    a.ch.iter().map(|p| p.at(k)).sum::<f32>() / a.ch.len() as f32
                } else {
                    a.ch[c.min(a.ch.len() - 1)].at(k)
                }
            };
            v.push((at(i0) * (1.0 - fr) + at(i0 + 1) * fr) * gain);
        }
        ch.push(Pcm::F32(v));
    }
    Some((Arc::new(SampleData { rate: main.rate, ch }), main_end + n_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(rate: f32, v: f32, n: usize) -> Arc<SampleData> {
        Arc::new(SampleData { rate, ch: vec![Pcm::F32(vec![v; n])] })
    }

    #[test]
    fn tail_follows_the_main_sample() {
        let main = data(48000.0, 0.5, 1000);
        let t = TailDoc { file: "x.wav".into(), audio: Some(data(48000.0, 0.25, 400)), tune: 0.0, volume_db: 0.0, start: 0, end: 0 };
        let (d, end) = with_tail(&main, 1000, &t).unwrap();
        assert_eq!(end, 1400);
        assert_eq!(d.ch[0].at(999), 0.5);
        assert!((d.ch[0].at(1000) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn tail_tune_and_volume_apply() {
        let main = data(48000.0, 0.5, 1000);
        let t = TailDoc { file: "x.wav".into(), audio: Some(data(48000.0, 0.5, 400)), tune: 1200.0, volume_db: -6.0206, start: 100, end: 300 };
        let (d, end) = with_tail(&main, 1000, &t).unwrap();
        assert_eq!(end, 1100, "an octave up halves the 200 frames");
        assert!((d.ch[0].at(1010) - 0.25).abs() < 1e-3);
    }
}
