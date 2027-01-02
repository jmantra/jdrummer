//! jdrummer as a VST3 and CLAP plug-in and an app of its own.

pub mod app;
pub mod drag;
pub mod engine;
pub mod matcher;
pub mod midi;
pub mod pads;
mod shared;
mod window;

use std::sync::Arc;

use nice_plug::prelude::*;
use nice_plug_egui::EguiEditor;

use engine::Engine;
use shared::Shared;

pub struct Jdrummer {
    engine: Engine,
    shared: Arc<Shared>,
    rate: f32,
}

pub(crate) fn remember_soundfonts() {
    if let Some(path) = plugin_module_path() {
        session_ui::soundfonts::consider_near(&path);
        session_ui::grooves::consider_near(&path);
    }
    if let Ok(exe) = std::env::current_exe() {
        session_ui::soundfonts::consider_near(&exe);
        session_ui::grooves::consider_near(&exe);
    }
    let _ = session_ui::grooves::ensure_user_dir();
}

/// Path of this plug-in library, not the host executable.
fn plugin_module_path() -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    {
        let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
        let addr = remember_soundfonts as *const () as *const libc::c_void;
        if unsafe { libc::dladdr(addr, &mut info) } != 0 && !info.dli_fname.is_null() {
            let path = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) };
            if let Ok(s) = path.to_str() {
                return Some(std::path::PathBuf::from(s));
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
        const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut core::ffi::c_void) -> i32;
            fn GetModuleFileNameW(module: *mut core::ffi::c_void, buf: *mut u16, size: u32) -> u32;
        }
        let mut module = std::ptr::null_mut();
        let addr = remember_soundfonts as *const () as *const u16;
        let ok = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                addr,
                &mut module,
            )
        };
        if ok != 0 && !module.is_null() {
            let mut buf = vec![0u16; 32768];
            let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) };
            if n > 0 && (n as usize) < buf.len() {
                return Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize])));
            }
        }
    }
    None
}

impl Default for Jdrummer {
    fn default() -> Self {
        remember_soundfonts();
        let _ = session_ui::soundfonts::kits();
        let _ = session_ui::grooves::library();
        let shared = Arc::new(Shared::new());
        Jdrummer { engine: Engine::new(shared.clone()), shared, rate: 48000.0 }
    }
}

impl Plugin for Jdrummer {
    const NAME: &'static str = "jdrummer";
    const VENDOR: &'static str = "jmantra and Bramble Apps";
    const URL: &'static str = "https://github.com/bramble-apps";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        aux_output_ports: &[
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
            new_nonzero_u32(2),
        ],
        names: PortNames {
            main_output: Some("Main"),
            aux_outputs: &lg_synth::multiout::OUTPUT_NAMES,
            ..PortNames::const_default()
        },
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;
    type Editor = EguiEditor<window::Window>;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.shared.clone()
    }
    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Self::Editor> {
        window::editor(self.shared.clone())
    }
    fn activate(&mut self, _: &AudioIOLayout, b: &BufferConfig, _: &mut impl ActivateContext<Self>) -> bool {
        self.rate = b.sample_rate;
        self.engine.start(b.sample_rate);
        true
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, cx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let (bpm, playing, beats0) = {
            let t = cx.transport();
            // Host playback comes from the MIDI region. The generated phrase plays from Preview.
            // Following the transport as well doubles the region and keeps looping after it ends.
            (t.tempo.filter(|b| *b > 0.0).unwrap_or(120.0), false, t.pos_beats.unwrap_or(0.0))
        };
        if self.shared.matcher.restart.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.engine.restart_matcher();
        }
        let play_clip = self.shared.matcher.play_clip.load(std::sync::atomic::Ordering::Relaxed);
        let play_groove = self.shared.matcher.play_groove.load(std::sync::atomic::Ordering::Relaxed);
        // Audio-only matcher playback keeps the clip and leaves the groove silent.
        let preview = if play_clip && !play_groove {
            false
        } else {
            self.engine.previewing() || play_groove
        };
        let match_bpm = self.shared.matcher.bpm_hundredths.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0;
        let bpm = if play_groove && match_bpm > 0.0 { match_bpm } else { bpm };
        self.engine.play_audition();
        let [l, r] = buffer.as_slice() else {
            return ProcessStatus::Normal;
        };
        let n = l.len().min(r.len());
        let mut next = cx.next_event();
        let mut at = 0usize;
        let phrase_ticks = self.shared.doc.try_lock().map(|s| s.length_ticks()).unwrap_or(8 * 3840).max(1) as f64;
        let rate = self.rate.max(1.0) as f64;
        while at < n {
            while let Some(e) = next.take_if(|e| e.timing() as usize <= at) {
                let tick = (beats0 * 960.0 + at as f64 * bpm / 60.0 * 960.0 / rate).rem_euclid(phrase_ticks) as u32;
                self.engine.event(e, tick);
                next = cx.next_event();
            }
            let to = next.as_ref().map_or(n, |e| (e.timing() as usize).min(n)).max(at + 1).min(n);
            let host_tick = (beats0 * 960.0 + at as f64 * bpm / 60.0 * 960.0 / rate).rem_euclid(phrase_ticks);
            self.engine.render_multi(&mut l[at..to], &mut r[at..to], host_tick, playing, preview, bpm);
            copy_groups(aux, self.engine.groups(), at, to);
            at = to;
        }
        while let Some(e) = next {
            self.engine.event(e, 0);
            next = cx.next_event();
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Jdrummer {
    const CLAP_ID: &'static str = "io.github.jmantra.jdrummer";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("jdrummer");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Drum, ClapFeature::Stereo];
}

impl Vst3Plugin for Jdrummer {
    const VST3_CLASS_ID: [u8; 16] = *b"jmantrajdrummer!";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Drum, Vst3SubCategory::Stereo];
}

fn copy_groups(aux: &mut AuxiliaryBuffers, groups: &[(Vec<f32>, Vec<f32>)], at: usize, to: usize) {
    for (i, out) in aux.outputs.iter_mut().enumerate() {
        let Some((gl, gr)) = groups.get(i) else { break };
        let buf = out.as_slice();
        if buf.len() < 2 {
            continue;
        }
        let n = (to - at).min(gl.len()).min(gr.len()).min(buf[0].len().saturating_sub(at)).min(buf[1].len().saturating_sub(at));
        if n == 0 {
            continue;
        }
        buf[0][at..at + n].copy_from_slice(&gl[..n]);
        buf[1][at..at + n].copy_from_slice(&gr[..n]);
    }
}

nice_export_clap!(Jdrummer);
nice_export_vst3!(Jdrummer);
