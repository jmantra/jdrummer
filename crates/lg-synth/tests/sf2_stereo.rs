//! Stereo SoundFont kits keep both speakers.

use std::path::PathBuf;

use lg_dsp::Instrument;
use lg_synth::sampler::Sampler;

fn soundfont(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Soundfonts").join(name)
}

fn peaks(path: &str, bank: i32, program: i32, pitch: u8) -> (f32, f32) {
    let mut kit = Sampler::from_sf2(&soundfont(path), bank, program, 48000.0).expect(path);
    kit.note_on(pitch, 110);
    let mut l = vec![0.0f32; 4096];
    let mut r = vec![0.0f32; 4096];
    kit.render(&mut l, &mut r);
    let peak = |b: &[f32]| b.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    (peak(&l), peak(&r))
}

#[test]
fn nin_and_muljord_play_both_speakers() {
    for (file, bank, program) in [("NIN_Drumkit.sf2", 128, 0), ("muljord.sf2", 128, 3)] {
        let (l, r) = peaks(file, bank, program, 36);
        assert!(l > 0.001, "{file} left peak {l}");
        assert!(r > 0.001, "{file} right peak {r}");
        let (hl, hr) = peaks(file, bank, program, 42);
        assert!(hl > 0.001, "{file} hat left peak {hl}");
        assert!(hr > 0.001, "{file} hat right peak {hr}");
    }
}

#[test]
fn mono_soundfont_still_plays_both_speakers() {
    let (l, r) = peaks("Standard.sf2", 120, 0, 36);
    assert!(l > 0.001, "Standard left peak {l}");
    assert!(r > 0.001, "Standard right peak {r}");
}
