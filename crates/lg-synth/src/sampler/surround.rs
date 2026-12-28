//! Sampler in a surround instance ("Sampler can run as a mono, stereo or surround instrument";
//! "surround versions of Sculpture, ES2, and Sampler"): every voice is placed in the bed by its
//! pan (zone pan, the Synth pane's Pan and its modulation) instead of being panned between two
//! speakers. Centre is the front centre; a stereo zone's two sides sit either side of the voice's
//! place, a pan of +-0.5 lands on the front left / right speakers (+-30 degrees, so a centred
//! stereo sample sounds as on a stereo strip), and the hard pans reach +-60 degrees.

use super::*;
use crate::surround_place::Bed;
use lg_dsp::surround::Format;

/// Degrees the pan range covers (pan -1 .. +1).
const RANGE: f32 = 120.0;

pub(super) struct Sur {
    bed: Bed,
    /// One buffer per channel of the format, the block long.
    out: Vec<Vec<f32>>,
    tl: Vec<f32>,
    tr: Vec<f32>,
    g: Vec<f32>,
}

impl Sampler {
    /// Renders this block into the channels of a surround format (`out`: one buffer per
    /// channel in the format's order) and adds it to them.
    pub fn render_surround(&mut self, format: Format, out: &mut [Vec<f32>]) {
        let n = out.iter().map(|c| c.len()).min().unwrap_or(0);
        if n == 0 {
            return;
        }
        let bed = Bed::new(format);
        self.sur = Some(Box::new(Sur { out: vec![vec![0.0; n]; bed.n], g: vec![0.0; bed.n], bed, tl: vec![0.0; CHUNK], tr: vec![0.0; CHUNK] }));
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        self.render_outs(&mut l, &mut r, &mut []);
        if let Some(s) = self.sur.take() {
            for (o, s) in out.iter_mut().zip(&s.out) {
                for (a, b) in o.iter_mut().zip(s) {
                    *a += *b;
                }
            }
        }
    }
}

/// Where a pan position goes, in degrees.
fn angle(pan: f32) -> f32 {
    Bed::angle(pan, RANGE)
}

/// The voices of one chunk (`m` frames at `pos`) into the surround buffers, at level `vol`
/// (called from `render_outs` in place of the stereo voice mix).
pub(super) fn place(sur: &mut Sur, voices: &mut [SamplerVoice], sh: &SamplerShared, ctl: &Ctl, pos: usize, m: usize, vol: f32) {
    for v in voices.iter_mut() {
        if !v.active() {
            continue;
        }
        sur.tl[..m].fill(0.0);
        sur.tr[..m].fill(0.0);
        v.render(&mut sur.tl[..m], &mut sur.tr[..m], sh, ctl);
        let (pl, pr) = (v.pan_l, v.pan_r);
        // the voice's pan back from its equal-power gains, and its signal without them
        let p = ((pr * pr - pl * pl) * 0.5).clamp(-1.0, 1.0);
        let stereo = sh.zones.get(v.zone).is_some_and(|z| z.sample.ch.len() > 1);
        let (il, ir) = (if pl > 1e-3 { 1.0 / pl } else { 0.0 }, if pr > 1e-3 { 1.0 / pr } else { 0.0 });
        let sides: [(f32, bool); 2] = if stereo { [(p - 0.5, true), (p + 0.5, false)] } else { [(p, pl >= pr), (p, pl >= pr)] };
        let parts = if stereo { 2 } else { 1 };
        for &(at, left) in sides.iter().take(parts) {
            sur.bed.gains(angle(at), 0.0, &mut sur.g);
            for (k, o) in sur.out.iter_mut().enumerate() {
                let gk = sur.g[k] * vol;
                if gk == 0.0 {
                    continue;
                }
                for i in 0..m {
                    // (a side panned fully away: the other side carries it)
                    let x = match (left, il > 0.0, ir > 0.0) {
                        (true, true, _) | (false, true, false) => sur.tl[i] * il,
                        _ => sur.tr[i] * ir,
                    };
                    o[pos + i] += x * gk;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lg_dsp::surround::Ch;

    fn energy(c: &[f32]) -> f32 {
        c.iter().map(|x| x * x).sum()
    }

    fn sine_sampler(pan: f32) -> Sampler {
        let data: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let mut z = Zone::new(Arc::new(SampleData { ch: vec![Pcm::F32(data)], rate: 48000.0 }));
        z.pan = pan;
        Sampler::new(vec![z], 48000.0)
    }

    fn play(s: &mut Sampler, f: Format) -> Vec<Vec<f32>> {
        s.note_on(60, 100);
        let mut out = vec![vec![0.0f32; 4096]; f.n()];
        for c in (0..4096).step_by(512) {
            let mut blk = vec![vec![0.0f32; 512]; f.n()];
            s.render_surround(f, &mut blk);
            for (o, b) in out.iter_mut().zip(&blk) {
                o[c..c + 512].copy_from_slice(b);
            }
        }
        out
    }

    #[test]
    fn a_centred_mono_zone_plays_from_the_centre_speaker() {
        let f = Format::S51;
        let out = play(&mut sine_sampler(0.0), f);
        let c = f.index(Ch::C).unwrap();
        assert!(energy(&out[c]) > 1.0);
        for (k, o) in out.iter().enumerate() {
            if k != c {
                assert!(energy(o) < 1e-6 * energy(&out[c]), "channel {k}");
            }
        }
    }

    #[test]
    fn half_left_pan_lands_on_the_front_left_speaker_and_never_the_lfe() {
        let f = Format::S71;
        let out = play(&mut sine_sampler(-0.5), f);
        let l = f.index(Ch::L).unwrap();
        let total: f32 = out.iter().map(|o| energy(o)).sum();
        assert!(energy(&out[l]) > 0.99 * total, "{total}");
        assert_eq!(energy(&out[f.index(Ch::Lfe).unwrap()]), 0.0);
    }

    #[test]
    fn the_engine_hook_renders_the_sampler_in_surround() {
        let mut s = sine_sampler(0.0);
        s.note_on(60, 100);
        let ch = crate::surround_place::render_surround(&mut s, Format::S51, 256).expect("Sampler has a surround version");
        assert_eq!(ch.len(), 6);
        assert!(ch.iter().flatten().any(|x| *x != 0.0));
    }
}
