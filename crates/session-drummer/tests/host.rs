//! Session Drummer loaded the way a DAW does it, through the copied plug-in host.

use std::path::PathBuf;

use lg_dsp::{Instrument, Plugin};
use lg_host::Backend;

fn bundles(name: &str) -> (PathBuf, PathBuf) {
    let deps = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let so = [deps.join("libsession_drummer.so"), deps.parent().unwrap().join("libsession_drummer.so")]
        .into_iter()
        .find(|p| p.exists())
        .expect("the plug-in library");
    let d = deps.parent().unwrap().join("session-drummer-tests").join(name);
    let _ = std::fs::remove_dir_all(&d);
    let v = d.join("Session Drummer.vst3");
    let inner = v.join("Contents").join(format!("{}-linux", std::env::consts::ARCH));
    std::fs::create_dir_all(&inner).unwrap();
    let c = d.join("SessionDrummer.clap");
    std::fs::copy(&so, &c).unwrap();
    std::fs::copy(&so, inner.join("Session Drummer.so")).unwrap();
    (c, v)
}

fn peak(s: &mut lg_host::Instance, blocks: usize) -> f32 {
    let mut m = 0f32;
    for _ in 0..blocks {
        let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
        s.render(&mut l, &mut r);
        m = l.iter().chain(&r).fold(m, |a, x| a.max(x.abs()));
    }
    m
}

fn play(list: Vec<lg_host::PluginInfo>) {
    let i = &list[0];
    assert_eq!(i.name, "Session Drummer");
    let mut s = lg_host::open(i, 48000.0).unwrap();
    // A MIDI note plays the kit even while the phrase is stopped.
    s.note_on(36, 110);
    let hit = peak(&mut s, 40);
    s.note_off(36);
    assert!(hit > 0.01, "kit peak {hit}");
    // Preview plays the generated phrase with the host stopped.
    let preview = s.params().iter().find(|p| p.name == "Preview").expect("Preview").id;
    s.set(preview, 1.0);
    let phrase = peak(&mut s, 80);
    assert!(phrase > 0.01, "phrase peak {phrase}");
    let state = s.save_state().unwrap();
    let mut t = lg_host::open(i, 48000.0).unwrap();
    assert!(t.load_state(&state));
    let text = String::from_utf8_lossy(&state);
    assert!(text.contains("Open Rock") || text.contains("session"), "{text}");
}

#[test]
fn clap_plays_and_saves() {
    play(lg_host::clap::describe(&bundles("clap").0).unwrap());
}

#[test]
fn vst3_plays_and_saves() {
    play(lg_host::vst3::describe(&bundles("vst3").1).unwrap());
}

#[test]
fn drag_export_matches_the_phrase() {
    let session = session_ui::session::Session::default();
    let bytes = session_drummer::midi::write(&session.notes, 120.0);
    let path = session_drummer::drag::write_phrase("test-phrase", &bytes).unwrap();
    let back = std::fs::read(&path).unwrap();
    let ons = session_drummer::midi::note_ons(&back);
    let mut want: Vec<_> = session.notes.iter().map(|n| (n.pos, n.pitch, n.velocity.max(1))).collect();
    want.sort();
    let mut got = ons;
    got.sort();
    assert_eq!(got, want);
    let _ = std::fs::remove_file(path);
}
