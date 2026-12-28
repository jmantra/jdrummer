//! LADSPA plug-ins: the plain C effect format most Linux audio software still ships (swh,
//! CAPS, TAP, CMT, the LADSPA SDK's own …). A `.so` exports `ladspa_descriptor(i)`, one
//! descriptor per plug-in in it. Effects only (LADSPA has no MIDI). Audio ports are connected
//! straight to Studio's buffers; a mono plug-in (1 in, 1 out) runs as two instances, left and
//! right, as Logic runs a mono plug-in on a stereo strip. Control input ports are the
//! parameters (their range hints give the range, default, steps and toggles); a control output
//! named "latency" is the plug-in's delay. The parameters are the whole state.

use std::ffi::{CStr, c_char, c_ulong, c_void};
use std::path::Path;

use crate::{Backend, Ev, Format, Idle, Kind, ParamInfo, PluginInfo, MAX_BLOCK};

type Handle = *mut c_void;

#[repr(C)]
struct RangeHint {
    hint: i32,
    lower: f32,
    upper: f32,
}

#[repr(C)]
struct Descriptor {
    unique_id: c_ulong,
    label: *const c_char,
    properties: i32,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    port_count: c_ulong,
    port_descriptors: *const i32,
    port_names: *const *const c_char,
    port_range_hints: *const RangeHint,
    implementation_data: *mut c_void,
    instantiate: Option<unsafe extern "C" fn(*const Descriptor, c_ulong) -> Handle>,
    connect_port: Option<unsafe extern "C" fn(Handle, c_ulong, *mut f32)>,
    activate: Option<unsafe extern "C" fn(Handle)>,
    run: Option<unsafe extern "C" fn(Handle, c_ulong)>,
    run_adding: Option<unsafe extern "C" fn(Handle, c_ulong)>,
    set_run_adding_gain: Option<unsafe extern "C" fn(Handle, f32)>,
    deactivate: Option<unsafe extern "C" fn(Handle)>,
    cleanup: Option<unsafe extern "C" fn(Handle)>,
}

type DescriptorFn = unsafe extern "C" fn(c_ulong) -> *const Descriptor;

const PORT_INPUT: i32 = 0x1;
const PORT_OUTPUT: i32 = 0x2;
const PORT_CONTROL: i32 = 0x4;
const PORT_AUDIO: i32 = 0x8;

const HINT_BOUNDED_BELOW: i32 = 0x1;
const HINT_BOUNDED_ABOVE: i32 = 0x2;
const HINT_TOGGLED: i32 = 0x4;
const HINT_SAMPLE_RATE: i32 = 0x8;
const HINT_LOGARITHMIC: i32 = 0x10;
const HINT_INTEGER: i32 = 0x20;
const HINT_DEFAULT_MASK: i32 = 0x3C0;

fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().trim().to_string()
}

/// What a port is, read from a descriptor.
#[derive(Clone, Debug)]
struct Port {
    flags: i32,
    name: String,
    hint: i32,
    lower: f32,
    upper: f32,
}

impl Port {
    fn is(&self, f: i32) -> bool {
        self.flags & f == f
    }
}

/// A port's range, scaled by the sample rate when it says so (frequencies), with sensible
/// limits where the plug-in leaves a side open.
fn range(p: &Port, rate: f64) -> (f64, f64) {
    if p.hint & HINT_TOGGLED != 0 {
        return (0.0, 1.0);
    }
    let k = if p.hint & HINT_SAMPLE_RATE != 0 { rate } else { 1.0 };
    let lo = if p.hint & HINT_BOUNDED_BELOW != 0 { p.lower as f64 * k } else { 0.0 };
    let hi = if p.hint & HINT_BOUNDED_ABOVE != 0 { p.upper as f64 * k } else { lo.max(0.0) + 1.0 };
    if hi > lo { (lo, hi) } else { (lo, lo + 1.0) }
}

/// LADSPA's default hints (the SDK's ladspa.h rules: low / middle / high are a quarter, half
/// and three quarters of the range, geometric on a logarithmic port).
fn default_of(p: &Port, rate: f64) -> f64 {
    let (lo, hi) = range(p, rate);
    let log = p.hint & HINT_LOGARITHMIC != 0 && lo > 0.0 && hi > 0.0;
    let mix = |t: f64| if log { (lo.ln() * (1.0 - t) + hi.ln() * t).exp() } else { lo * (1.0 - t) + hi * t };
    let v = match p.hint & HINT_DEFAULT_MASK {
        0x40 => lo,
        0x80 => mix(0.25),
        0xC0 => mix(0.5),
        0x100 => mix(0.75),
        0x140 => hi,
        0x200 => 0.0,
        0x240 => 1.0,
        0x280 => 100.0,
        0x2C0 => 440.0,
        _ => {
            if lo <= 0.0 && hi >= 0.0 { 0.0 } else { lo }
        }
    };
    let v = if p.hint & HINT_INTEGER != 0 { v.round() } else { v };
    v.clamp(lo, hi)
}

fn ports_of(d: &Descriptor) -> Vec<Port> {
    (0..d.port_count as usize)
        .map(|i| unsafe {
            let h = &*d.port_range_hints.add(i);
            Port { flags: *d.port_descriptors.add(i), name: cstr(*d.port_names.add(i)), hint: h.hint, lower: h.lower, upper: h.upper }
        })
        .collect()
}

/// A plug-in library, loaded (kept for the life of every instance made from it).
struct Lib {
    _lib: libloading::Library,
    descriptor: DescriptorFn,
}

fn load(path: &Path) -> Result<Lib, String> {
    let lib = unsafe { libloading::Library::new(path) }.map_err(|e| e.to_string())?;
    let descriptor: DescriptorFn = unsafe { *lib.get::<DescriptorFn>(b"ladspa_descriptor\0").map_err(|_| "not a LADSPA library (no ladspa_descriptor)".to_string())? };
    Ok(Lib { _lib: lib, descriptor })
}

fn descriptors(l: &Lib) -> Vec<*const Descriptor> {
    let mut out = Vec::new();
    for i in 0..4096 {
        let d = unsafe { (l.descriptor)(i) };
        if d.is_null() {
            break;
        }
        out.push(d);
    }
    out
}

/// The id Studio keeps for a plug-in: its LADSPA unique id and label ("1043:delay_5s").
fn id_of(d: &Descriptor) -> String {
    format!("{}:{}", d.unique_id, cstr(d.label))
}

/// The plug-ins in a LADSPA library, as the scan lists them.
pub fn describe(path: &Path) -> Result<Vec<PluginInfo>, String> {
    let lib = load(path)?;
    let mut out = Vec::new();
    for d in descriptors(&lib) {
        let d = unsafe { &*d };
        let ports = ports_of(d);
        let ins = ports.iter().filter(|p| p.is(PORT_AUDIO | PORT_INPUT)).count() as u32;
        let outs = ports.iter().filter(|p| p.is(PORT_AUDIO | PORT_OUTPUT)).count() as u32;
        // (only what can sit in an Audio FX slot: audio in and out)
        if ins == 0 || outs == 0 || d.instantiate.is_none() || d.run.is_none() || d.connect_port.is_none() {
            continue;
        }
        let params = ports.iter().filter(|p| p.is(PORT_CONTROL | PORT_INPUT)).count() as u32;
        let mut info = PluginInfo { format: Format::Ladspa, id: id_of(d), name: cstr(d.name), vendor: cstr(d.maker), version: String::new(), kind: Kind::Effect, category: String::new(), path: path.to_path_buf(), inputs: ins.min(2), outputs: outs.min(2), params, latency: 0, has_editor: false };
        if let Ok(p) = LadspaPlugin::open(path, &info.id, 48000.0) {
            info.latency = Backend::latency(&p);
        }
        out.push(info);
    }
    Ok(out)
}

/// A loaded LADSPA plug-in (one or, for a mono plug-in on a stereo strip, two instances).
pub struct LadspaPlugin {
    _lib: Lib,
    d: *const Descriptor,
    handles: Vec<Handle>,
    ports: Vec<Port>,
    /// The control input ports' values, one boxed cell per port so the plug-in's pointer to it
    /// stays put (shared by both instances).
    controls: Vec<(usize, Box<f32>)>,
    /// Each instance's control outputs (ignored but connected), and the latency output's index.
    outs: Vec<Vec<(usize, Box<f32>)>>,
    latency_port: Option<usize>,
    infos: Vec<ParamInfo>,
    audio_in: Vec<usize>,
    audio_out: Vec<usize>,
    bufs_in: [Vec<f32>; 2],
    bufs_out: [Vec<f32>; 2],
    active: bool,
    rate: f64,
}

// The plug-in's handles are only used from the thread that holds the instance (Studio's engine
// moves it there once, behind its lock).
unsafe impl Send for LadspaPlugin {}

impl LadspaPlugin {
    pub fn open(path: &Path, id: &str, rate: f64) -> Result<LadspaPlugin, String> {
        let lib = load(path)?;
        let d = descriptors(&lib).into_iter().find(|d| id_of(unsafe { &**d }) == id).ok_or_else(|| format!("{id} is not in {}", path.display()))?;
        let dd = unsafe { &*d };
        let ports = ports_of(dd);
        let audio_in: Vec<usize> = (0..ports.len()).filter(|&i| ports[i].is(PORT_AUDIO | PORT_INPUT)).collect();
        let audio_out: Vec<usize> = (0..ports.len()).filter(|&i| ports[i].is(PORT_AUDIO | PORT_OUTPUT)).collect();
        if audio_in.is_empty() || audio_out.is_empty() {
            return Err("no audio input or output".into());
        }
        // a mono plug-in runs twice (left, right)
        let copies = if audio_in.len() == 1 && audio_out.len() == 1 { 2 } else { 1 };
        let instantiate = dd.instantiate.ok_or("no instantiate")?;
        let mut handles = Vec::new();
        for _ in 0..copies {
            let h = unsafe { instantiate(d, rate as c_ulong) };
            if h.is_null() {
                for h in handles {
                    if let Some(c) = dd.cleanup {
                        unsafe { c(h) };
                    }
                }
                return Err("the plug-in refused to start".into());
            }
            handles.push(h);
        }
        let mut controls = Vec::new();
        let mut infos = Vec::new();
        let mut latency_port = None;
        for (i, p) in ports.iter().enumerate() {
            if p.is(PORT_CONTROL | PORT_INPUT) {
                let (lo, hi) = range(p, rate);
                let def = default_of(p, rate);
                let steps = if p.hint & HINT_TOGGLED != 0 { 1 } else if p.hint & HINT_INTEGER != 0 && hi - lo <= 64.0 { (hi - lo).round() as u32 } else { 0 };
                infos.push(ParamInfo { native: i as u32, name: p.name.clone(), min: lo, max: hi, default: def, steps, hidden: false, choices: if p.hint & HINT_TOGGLED != 0 { vec!["Off".into(), "On".into()] } else { Vec::new() } });
                controls.push((i, Box::new(def as f32)));
            } else if p.is(PORT_CONTROL | PORT_OUTPUT) && p.name.eq_ignore_ascii_case("latency") {
                latency_port = Some(i);
            }
        }
        let outs: Vec<Vec<(usize, Box<f32>)>> = (0..copies).map(|_| (0..ports.len()).filter(|&i| ports[i].is(PORT_CONTROL | PORT_OUTPUT)).map(|i| (i, Box::new(0f32))).collect()).collect();
        let mut me = LadspaPlugin { _lib: lib, d, handles, ports, controls, outs, latency_port, infos, audio_in, audio_out, bufs_in: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]], bufs_out: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]], active: false, rate };
        me.connect_controls();
        me.activate();
        // (one block of silence: the latency output is filled in by run)
        let mut l = [0f32; 64];
        let mut r = [0f32; 64];
        let (il, ir) = ([0f32; 64], [0f32; 64]);
        me.process([&il, &ir], [&mut l, &mut r], &[], 120.0);
        Ok(me)
    }

    fn desc(&self) -> &Descriptor {
        unsafe { &*self.d }
    }

    fn connect_controls(&mut self) {
        let Some(connect) = self.desc().connect_port else { return };
        for (k, &h) in self.handles.iter().enumerate() {
            for (i, v) in self.controls.iter_mut() {
                unsafe { connect(h, *i as c_ulong, &mut **v) };
            }
            for (i, v) in self.outs[k].iter_mut() {
                unsafe { connect(h, *i as c_ulong, &mut **v) };
            }
        }
    }

    fn activate(&mut self) {
        if let Some(a) = self.desc().activate {
            for &h in &self.handles {
                unsafe { a(h) };
            }
        }
        self.active = true;
    }

    fn deactivate(&mut self) {
        if !self.active {
            return;
        }
        if let Some(a) = self.desc().deactivate {
            for &h in &self.handles {
                unsafe { a(h) };
            }
        }
        self.active = false;
    }
}

impl Drop for LadspaPlugin {
    fn drop(&mut self) {
        self.deactivate();
        if let Some(c) = self.desc().cleanup {
            for &h in &self.handles {
                unsafe { c(h) };
            }
        }
    }
}

impl Backend for LadspaPlugin {
    fn param_infos(&mut self) -> Vec<ParamInfo> {
        self.infos.clone()
    }
    fn get(&self, native: u32) -> f64 {
        self.controls.iter().find(|(i, _)| *i == native as usize).map_or(0.0, |(_, v)| **v as f64)
    }
    fn set(&mut self, native: u32, v: f64) {
        let Some(info) = self.infos.iter().find(|p| p.native == native) else { return };
        let mut v = v.clamp(info.min.min(info.max), info.max.max(info.min));
        if info.steps > 0 {
            v = v.round();
        }
        if let Some((_, c)) = self.controls.iter_mut().find(|(i, _)| *i == native as usize) {
            **c = v as f32;
        }
    }
    fn text(&self, native: u32, v: f64) -> Option<String> {
        let info = self.infos.iter().find(|p| p.native == native)?;
        (!info.choices.is_empty()).then(|| info.choices[(v.round().max(0.0) as usize).min(info.choices.len() - 1)].clone())
    }
    fn process(&mut self, inp: [&[f32]; 2], out: [&mut [f32]; 2], _events: &[Ev], _tempo: f64) {
        let n = out[0].len().min(out[1].len()).min(inp[0].len()).min(inp[1].len()).min(MAX_BLOCK);
        if !self.active || n == 0 {
            return;
        }
        let (Some(connect), Some(run)) = (self.desc().connect_port, self.desc().run) else { return };
        self.bufs_in[0][..n].copy_from_slice(&inp[0][..n]);
        self.bufs_in[1][..n].copy_from_slice(&inp[1][..n]);
        if self.handles.len() == 2 {
            // mono: left through the first instance, right through the second
            for (k, &h) in self.handles.iter().enumerate() {
                unsafe {
                    connect(h, self.audio_in[0] as c_ulong, self.bufs_in[k].as_mut_ptr());
                    connect(h, self.audio_out[0] as c_ulong, self.bufs_out[k].as_mut_ptr());
                    run(h, n as c_ulong);
                }
            }
        } else {
            let h = self.handles[0];
            unsafe {
                // inputs: left, right (a mono-in plug-in gets the two summed)
                if self.audio_in.len() == 1 {
                    for i in 0..n {
                        self.bufs_in[0][i] = 0.5 * (self.bufs_in[0][i] + self.bufs_in[1][i]);
                    }
                }
                for (k, &port) in self.audio_in.iter().enumerate() {
                    connect(h, port as c_ulong, self.bufs_in[k.min(1)].as_mut_ptr());
                }
                for (k, &port) in self.audio_out.iter().enumerate() {
                    // (outputs past the second: into the second's buffer, overwritten after)
                    connect(h, port as c_ulong, self.bufs_out[k.min(1)].as_mut_ptr());
                }
                run(h, n as c_ulong);
            }
            if self.audio_out.len() == 1 {
                let (a, b) = self.bufs_out.split_at_mut(1);
                b[0][..n].copy_from_slice(&a[0][..n]);
            }
        }
        out[0][..n].copy_from_slice(&self.bufs_out[0][..n]);
        out[1][..n].copy_from_slice(&self.bufs_out[1][..n]);
        let [ol, or] = out;
        for x in ol[..n].iter_mut().chain(or[..n].iter_mut()) {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
    }
    fn latency(&self) -> u32 {
        let Some(p) = self.latency_port else { return 0 };
        self.outs.first().and_then(|o| o.iter().find(|(i, _)| *i == p)).map_or(0, |(_, v)| v.max(0.0).round() as u32)
    }
    fn reset(&mut self) {
        self.deactivate();
        self.activate();
    }
    fn save_state(&mut self) -> Option<Vec<u8>> {
        // (the parameters are the whole state: Studio saves them itself)
        None
    }
    fn load_state(&mut self, _data: &[u8]) -> bool {
        false
    }
    fn idle(&mut self) -> Idle {
        Idle::default()
    }
    fn has_editor(&self) -> bool {
        false
    }
    fn open_editor(&mut self, _title: &str) -> Result<(), String> {
        Err("LADSPA plug-ins have no editor of their own".into())
    }
    fn close_editor(&mut self) {}
    fn editor_open(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(hint: i32, lower: f32, upper: f32) -> Port {
        Port { flags: PORT_CONTROL | PORT_INPUT, name: "x".into(), hint, lower, upper }
    }

    #[test]
    fn range_hints_give_ranges_and_defaults() {
        let b = HINT_BOUNDED_BELOW | HINT_BOUNDED_ABOVE;
        assert_eq!(range(&port(b, -12.0, 12.0), 48000.0), (-12.0, 12.0));
        assert_eq!(default_of(&port(b | 0xC0, -12.0, 12.0), 48000.0), 0.0);
        assert_eq!(default_of(&port(b | 0x140, -12.0, 12.0), 48000.0), 12.0);
        // a frequency as a share of the sample rate
        assert_eq!(range(&port(b | HINT_SAMPLE_RATE, 0.0, 0.5), 48000.0), (0.0, 24000.0));
        // logarithmic middle: the geometric mean
        let m = default_of(&port(b | HINT_LOGARITHMIC | 0xC0, 20.0, 20000.0), 48000.0);
        assert!((m - (20.0f64 * 20000.0).sqrt()).abs() < 1e-6, "{m}");
        assert_eq!(default_of(&port(b | 0x2C0, 20.0, 20000.0), 48000.0), 440.0);
        assert_eq!(range(&port(HINT_TOGGLED, 0.0, 0.0), 48000.0), (0.0, 1.0));
        let _ = port(0, 0.0, 0.0).name;
    }
}
