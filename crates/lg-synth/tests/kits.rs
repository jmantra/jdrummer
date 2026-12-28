//! The synthesized kits, sample for sample against the reference rendered from Studio.

use std::path::PathBuf;

use lg_dsp::Instrument;
use lg_synth::drums::{StudioDrumKit, KITS};

fn render(kit_index: u8) -> Vec<u8> {
    let rate = 48000.0f32;
    let n = (rate * 4.0) as usize;
    let beat = (rate * 0.5) as usize;
    let mut ev: Vec<(usize, u8, bool)> = Vec::new();
    let mut add = |at: usize, pitch: u8| {
        ev.push((at, pitch, true));
        ev.push((at + 7200, pitch, false));
    };
    for b in 0..8 {
        add(b * beat, if b % 2 == 0 { 36 } else { 38 });
    }
    for k in 0..16 {
        add(k * beat / 2, 42);
    }
    add(0, 49);
    add(6 * beat + beat / 2, 47);
    ev.sort_by_key(|e| (e.0, e.2 as u8));
    let mut kit = StudioDrumKit::with_kit(rate, kit_index);
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    let mut at = 0;
    let mut ei = 0;
    while at < n {
        while ei < ev.len() && ev[ei].0 <= at {
            if ev[ei].2 {
                kit.note_on(ev[ei].1, 100);
            } else {
                kit.note_off(ev[ei].1);
            }
            ei += 1;
        }
        let to = ev.get(ei).map(|e| e.0.min(n)).unwrap_or(n).max(at + 1).min(at + 64).min(n);
        kit.render(&mut l[at..to], &mut r[at..to]);
        at = to;
    }
    let mut bytes = Vec::with_capacity(n * 8);
    for i in 0..n {
        bytes.extend_from_slice(&l[i].to_le_bytes());
        bytes.extend_from_slice(&r[i].to_le_bytes());
    }
    bytes
}

#[test]
fn synthesized_kits_match_the_reference() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference");
    for (k, name) in KITS.iter().enumerate() {
        let got = render(k as u8);
        let want = std::fs::read(dir.join(format!("kit-{k}.f32"))).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got.len(), want.len(), "{name}");
        assert!(got == want, "{name} differs from the reference");
    }
}
