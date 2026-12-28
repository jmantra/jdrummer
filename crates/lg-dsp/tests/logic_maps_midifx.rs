//! Logic's saved floats <-> Studio's MIDI FX values, against the R9 maps verified on the Mac
//! (data/logic_maps_midifx.tsv, made by lg-synth's tests/data/maps_to_tsv_inst.py midifx).

use std::collections::BTreeMap;

use lg_dsp::midifx;

const MAPS: &str = include_str!("data/logic_maps_midifx.tsv");

#[derive(Default)]
struct Map {
    len: usize,
    defaults: Vec<(usize, f32)>,
    tied: Vec<(usize, f32, f32)>,
}

fn maps() -> BTreeMap<String, Map> {
    let mut out: BTreeMap<String, Map> = BTreeMap::new();
    for l in MAPS.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        let m = out.entry(f[1].to_string()).or_default();
        match f[0] {
            "P" => {
                m.len = f[2].parse().unwrap();
                m.defaults = f.get(3).map_or(vec![], |s| s.split(',').filter(|x| !x.is_empty()).map(|x| {
                    let (i, v) = x.split_once(':').unwrap();
                    (i.parse().unwrap(), v.parse().unwrap())
                }).collect());
            }
            "T" => m.tied.push((f[2].parse().unwrap(), f[5].parse().unwrap(), f[6].parse().unwrap())),
            _ => {}
        }
    }
    out
}

fn blocks(m: &Map) -> (Vec<f32>, Vec<f32>) {
    let n = m.len.max(m.tied.iter().map(|t| t.0 + 1).max().unwrap_or(0));
    let mut a = vec![0.0f32; n];
    for &(i, v) in &m.defaults {
        a[i] = v;
    }
    for t in &m.tied {
        a[t.0] = t.1;
    }
    let mut b = a.clone();
    for t in &m.tied {
        b[t.0] = t.2;
    }
    (a, b)
}

fn bits(a: &[f32], b: &[f32]) -> Option<usize> {
    if a.len() != b.len() {
        return Some(usize::MAX);
    }
    a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits())
}

/// Logic floats -> values -> floats, bit for bit (default, nudged, default again); each tied
/// value edited to Logic's other value writes that float only. Returns (mapped, kept).
fn check(name: &str) -> (usize, usize) {
    let all = maps();
    let m = all.get(name).unwrap_or_else(|| panic!("{name}: no map"));
    let ties = midifx::logic_ties(name);
    let params = midifx::params(name);
    let n = midifx::defaults(name).len();
    for (k, t) in ties.iter().enumerate() {
        assert!(m.tied.iter().any(|x| x.0 == t.at), "{name}: float {} isn't tied", t.at);
        assert!((t.id as usize) < n, "{name}: value {} past the unit's values", t.id);
        assert!(!ties[..k].iter().any(|u| u.id == t.id || u.at == t.at), "{name}: float {} twice", t.at);
        if let Some(p) = params.iter().find(|p| p.id == t.id) {
            for x in [t.conv.to_studio(m.tied.iter().find(|x| x.0 == t.at).unwrap().1), t.conv.to_studio(m.tied.iter().find(|x| x.0 == t.at).unwrap().2)] {
                assert!(x >= p.min && x <= p.max, "{name}: “{}” {x} outside {}..{}", p.name, p.min, p.max);
            }
        }
    }
    let (a, b) = blocks(m);
    for blk in [&a, &b, &a] {
        let v = midifx::from_logic(name, blk);
        assert_eq!(bits(blk, &midifx::to_logic(name, &v, blk)), None, "{name}: block doesn't come back");
        assert!(midifx::build(name, &v).is_some());
    }
    for t in ties {
        for (from, to) in [(&a, &b), (&b, &a)] {
            let mut v = midifx::from_logic(name, from);
            v[t.id as usize] = midifx::from_logic(name, to)[t.id as usize];
            let out = midifx::to_logic(name, &v, from);
            let mut want = from.clone();
            want[t.at] = to[t.at];
            assert_eq!(bits(&want, &out), None, "{name}: float {} edited to {} saves as {}", t.at, to[t.at], out[t.at]);
        }
    }
    let mapped = m.tied.iter().filter(|x| ties.iter().any(|t| t.at == x.0)).count();
    eprintln!("{name}: {mapped}/{} tied floats mapped both ways", m.tied.len());
    (mapped, m.tied.len() - mapped)
}

#[test]
fn arpeggiator() {
    check("Arpeggiator");
}
#[test]
fn chord_trigger() {
    check("Chord Trigger");
}
#[test]
fn modifier() {
    check("Modifier");
}
#[test]
fn modulator() {
    check("Modulator");
}
#[test]
fn note_repeater() {
    check("Note Repeater");
}
#[test]
fn transposer() {
    check("Transposer");
}
#[test]
fn velocity_processor() {
    check("Velocity Processor");
}
/// Randomizer (R10 one-by-one map): the 14-float block, defaults read back as the stand-in's
/// values, an edit writes only its own float.
#[test]
fn randomizer() {
    let mut base = vec![129.0f32, 0.0, 0.0, 127.0, 127.0, 0.0, 0.0, 0.0, 100.0, 2.3813762282264986e+17, -7.21968988316582e+29, 0.0, 60.24261, 0.0];
    let v = midifx::from_logic("Randomizer", &base);
    assert_eq!((v[0], v[1], v[2], v[3], v[4], v[5], v[6]), (1.0, 0.0, 127.0, 127.0, 0.0, 0.0, 0.0));
    // untouched values write back bit for bit
    assert_eq!(midifx::to_logic("Randomizer", &v, &base), base);
    // each control of the one-by-one map: (float, Logic value, Studio id, Studio value)
    for (at, lv, id, sv) in [(0usize, 128.0f32, 0usize, 0.0f32), (0, 131.0, 0, 131.0), (0, 130.0, 0, 130.0), (0, 1.0, 0, 3.0), (0, 117.0, 0, 119.0), (1, 10.0, 6, 10.0), (2, 10.0, 1, 10.0), (3, 107.0, 2, 107.0), (4, 107.0, 3, 107.0), (5, -10.0, 4, -10.0), (6, -20.0, 5, -20.0)] {
        let mut b = base.clone();
        b[at] = lv;
        let v = midifx::from_logic("Randomizer", &b);
        assert_eq!(v[id], sv, "float {at} = {lv}");
        let mut w = midifx::from_logic("Randomizer", &base);
        w[id] = sv;
        let out = midifx::to_logic("Randomizer", &w, &base);
        assert_eq!(out, b, "edit of float {at}");
    }
    base[8] = 50.0; // Probability: no control here, kept
    assert_eq!(midifx::to_logic("Randomizer", &midifx::from_logic("Randomizer", &base), &base), base);
}

#[test]
fn every_unit_is_mapped() {
    let m = maps();
    assert_eq!(m.len(), 8);
    let (mut a, mut b) = (0, 0);
    for n in m.keys() {
        assert!(midifx::NAMES.contains(&n.as_str()), "{n}");
        if n == "Randomizer" {
            continue; // R10 one-by-one map, its own test
        }
        let (x, y) = check(n);
        a += x;
        b += y;
    }
    eprintln!("{a} tied floats mapped both ways, {b} kept as Logic saved them");
}
