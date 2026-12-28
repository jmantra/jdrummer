//! Session Drummer as a VST3 and CLAP plug-in and an app of its own.

pub mod app;
pub mod drag;
pub mod engine;
pub mod midi;
mod shared;
mod window;

use std::sync::Arc;

use nice_plug::prelude::*;
use nice_plug_egui::EguiEditor;

use engine::Engine;
use shared::Shared;

pub struct SessionDrummer {
    engine: Engine,
    shared: Arc<Shared>,
    rate: f32,
}

impl Default for SessionDrummer {
    fn default() -> Self {
        let shared = Arc::new(Shared::new());
        SessionDrummer { engine: Engine::new(shared.clone()), shared, rate: 48000.0 }
    }
}

impl Plugin for SessionDrummer {
    const NAME: &'static str = "Session Drummer";
    const VENDOR: &'static str = "Bramble Apps";
    const URL: &'static str = "https://github.com/bramble-apps";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() }];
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
    fn process(&mut self, buffer: &mut Buffer, _: &mut AuxiliaryBuffers, cx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let (bpm, playing, beats0) = {
            let t = cx.transport();
            (t.tempo.filter(|b| *b > 0.0).unwrap_or(120.0), t.playing && t.pos_beats.is_some(), t.pos_beats.unwrap_or(0.0))
        };
        let preview = self.engine.previewing();
        let [l, r] = buffer.as_slice() else { return ProcessStatus::Normal };
        let n = l.len().min(r.len());
        let mut next = cx.next_event();
        let mut at = 0usize;
        let bars = self.shared.doc.try_lock().map(|s| s.bars).unwrap_or(8).max(1) as f64;
        let phrase_ticks = bars * 4.0 * 960.0;
        let rate = self.rate.max(1.0) as f64;
        while at < n {
            while let Some(e) = next.take_if(|e| e.timing() as usize <= at) {
                let tick = (beats0 * 960.0 + at as f64 * bpm / 60.0 * 960.0 / rate).rem_euclid(phrase_ticks) as u32;
                self.engine.event(e, tick);
                next = cx.next_event();
            }
            let to = next.as_ref().map_or(n, |e| (e.timing() as usize).min(n)).max(at + 1).min(n);
            let host_tick = (beats0 * 960.0 + at as f64 * bpm / 60.0 * 960.0 / rate).rem_euclid(phrase_ticks);
            self.engine.render(&mut l[at..to], &mut r[at..to], host_tick, playing, preview, bpm);
            at = to;
        }
        while let Some(e) = next {
            self.engine.event(e, 0);
            next = cx.next_event();
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for SessionDrummer {
    const CLAP_ID: &'static str = "io.github.bramble_apps.SessionDrummer";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Session drummer");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Drum, ClapFeature::Stereo];
}

impl Vst3Plugin for SessionDrummer {
    const VST3_CLASS_ID: [u8; 16] = *b"BrmbleSessionDrm";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Drum, Vst3SubCategory::Stereo];
}

nice_export_clap!(SessionDrummer);
nice_export_vst3!(SessionDrummer);
