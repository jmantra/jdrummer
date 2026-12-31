//! The jdrummer window. The host stands in for regenerate, undo and preview.

use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, pos2, vec2};
use lg_players::character::{DRUMMERS, Genre};
use lg_players::drummer::{CYMBAL_CHOICES, KitLevel, PERC_CHOICES, SnareMode, TOM_CHOICES, TempoFeel};

use crate::dmd::{self, FIRST_PAD, PAD_KITS, STYLES};
use crate::glyphs;
use crate::grooves;
use crate::look;
use crate::manual::MANUAL_ROWS;
use crate::matcher::{MatchPlay, MatchView};
use crate::mixer::{max_gain, CHANNEL_COUNT, CHANNEL_SHORT};
use crate::session::{browser_kit_matches, browser_kits, BARS_MAX, BARS_MIN, Session};

pub const W: f32 = 1100.0;
pub const H: f32 = 640.0;

const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd6, 0x0a);
const TITLE_H: f32 = 37.0;
const BAR_H: f32 = 40.0;
const RULER_H: f32 = 23.0;
const REGION_H: f32 = 71.0;

/// What the window does that the panel itself cannot: regenerate, undo, preview, and drag the phrase out.
pub trait DrummerHost {
    fn session(&mut self) -> &mut Session;
    /// Remember the session, then apply an edit and rebuild the notes.
    fn edit(&mut self, f: &mut dyn FnMut(&mut Session));
    /// Change mixer settings without regenerating the phrase.
    fn edit_mix(&mut self, f: &mut dyn FnMut(&mut Session)) {
        self.edit(f);
    }
    fn regenerate(&mut self);
    fn undo(&mut self);
    fn set_preview(&mut self, on: bool);
    fn preview(&self) -> bool;
    /// Write the current phrase as a MIDI file and start an OS file drag.
    fn drag_phrase(&mut self);
    /// Pick an `.sf2` file, copy it into the user Soundfonts folder, and return its kit id.
    fn open_soundfont(&mut self) -> Option<String>;
    /// Hits in the last flash window: pitch, velocity, and 1 at the hit down to 0 when the flash ends.
    fn recent_hits(&mut self) -> Vec<(u8, u8, f32)>;
    /// Play a kit note from a pad. Velocity 0 is note-off.
    fn play_note(&mut self, pitch: u8, vel: u8);
    /// Current Groove Matcher tab state.
    fn match_view(&mut self) -> MatchView {
        MatchView::default()
    }
    /// Open an audio file picker for the matcher.
    fn open_match_audio(&mut self) {}
    /// Load a dropped or chosen audio path into the matcher.
    fn load_match_audio(&mut self, _path: &std::path::Path) {}
    fn clear_match_audio(&mut self) {}
    fn analyze_match(&mut self) {}
    fn set_match_bpm(&mut self, _bpm: f32) {}
    fn set_match_custom_bpm(&mut self, _text: String) {}
    fn choose_match(&mut self, _index: usize) {}
    fn set_match_play(&mut self, _play: MatchPlay) {}
    /// Keep the current kit when Designer opens, and start a pad load if needed.
    fn ensure_designer_kit(&mut self) {}
    /// Load a kit from the Designer picker onto the pads.
    fn load_designer_kit(&mut self, _id: &str) {}
    /// Short Designer status, such as "Loading kit…".
    fn designer_status(&mut self) -> String {
        String::new()
    }
    fn open_pad_audio(&mut self, _note: u8) {}
    fn load_pad_audio(&mut self, _note: u8, _path: &std::path::Path) {}
    fn clear_pad_audio(&mut self, _note: u8) {}
    fn set_designer_target(&mut self, _selected: u8, _hover: Option<u8>) {}
}

/// Draw the drummer. `picking` is the character browser, kept by the host across frames.
/// `drummer_query`, `kit_query` and `groove_query` are the three search fields.
pub fn show(ui: &mut egui::Ui, host: &mut dyn DrummerHost, picking: &mut bool, drummer_query: &mut String, kit_query: &mut String, groove_query: &mut String) {
    let area = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(area, 0.0, look::pane_bg());

    let title = Rect::from_min_size(area.min, vec2(area.width(), TITLE_H));
    let bar = Rect::from_min_size(pos2(area.min.x, title.max.y), vec2(area.width(), BAR_H));
    let ruler = Rect::from_min_size(pos2(area.min.x, bar.max.y), vec2(area.width(), RULER_H));
    let strip = Rect::from_min_size(pos2(area.min.x + 12.0, ruler.max.y + 4.0), vec2(area.width() - 24.0, REGION_H));
    let body = Rect::from_min_max(pos2(area.min.x, strip.max.y + 8.0), area.max);

    p.rect_filled(title, 0.0, look::header_bg());
    p.rect_filled(bar, 0.0, look::header_bg());
    glyphs::paint(&p, Rect::from_center_size(pos2(title.min.x + 22.0, title.center().y), vec2(18.0, 18.0)), glyphs::br::DRUM, 16.0, YELLOW);
    p.text(pos2(title.min.x + 40.0, title.center().y), Align2::LEFT_CENTER, "jdrummer", look::semibold(15.0), look::text());

    let ch = host.session().params.character();
    let kit = host.session().kit_label();
    let who = if let Some(groove) = host.session().groove_label() {
        format!("{groove}  ·  {kit}")
    } else {
        format!("{}  ·  {}  ·  {}", ch.personality, ch.name, kit)
    };
    let who_r = Rect::from_min_size(pos2(title.min.x + 180.0, title.min.y + 6.0), vec2(520.0, 25.0));
    if button(ui, who_r, &who) {
        *picking = !*picking;
    }

    // Undo, regenerate, preview.
    let undo_r = Rect::from_min_size(pos2(title.max.x - 150.0, title.min.y + 6.0), vec2(28.0, 25.0));
    let regen_r = Rect::from_min_size(pos2(title.max.x - 116.0, title.min.y + 6.0), vec2(28.0, 25.0));
    let play_r = Rect::from_min_size(pos2(title.max.x - 82.0, title.min.y + 6.0), vec2(64.0, 25.0));
    if icon_button(ui, undo_r, glyphs::ph::ARROW_COUNTER_CLOCKWISE) {
        host.undo();
    }
    if icon_button(ui, regen_r, glyphs::ph::ARROWS_CLOCKWISE) {
        host.regenerate();
    }
    let playing = host.preview();
    if button(ui, play_r, if playing { "Stop" } else { "Preview" }) {
        host.set_preview(!playing);
    }

    // Phrase length.
    let bars = host.session().bars;
    p.text(pos2(bar.min.x + 12.0, bar.center().y), Align2::LEFT_CENTER, format!("{bars} bars"), look::regular(13.0), look::text());
    let minus = Rect::from_min_size(pos2(bar.min.x + 82.0, bar.min.y + 8.0), vec2(24.0, 24.0));
    let plus = Rect::from_min_size(pos2(bar.min.x + 110.0, bar.min.y + 8.0), vec2(24.0, 24.0));
    if button(ui, minus, "−") && bars > BARS_MIN {
        host.edit(&mut |s| s.bars -= 1);
    }
    if button(ui, plus, "+") && bars < BARS_MAX {
        host.edit(&mut |s| s.bars += 1);
    }
    p.text(pos2(bar.max.x - 12.0, bar.center().y), Align2::RIGHT_CENTER, "Drag the phrase into the DAW", look::regular(12.0), look::text_dim());

    // Ruler and phrase strip. Dragging the strip writes a MIDI file and starts the OS drag.
    p.rect_filled(ruler, 0.0, look::pick(0x1e1e1e, 0xe8e8ea));
    let bars_now = host.session().bars.max(1);
    for b in 0..=bars_now {
        let x = strip.min.x + strip.width() * b as f32 / bars_now as f32;
        p.line_segment([pos2(x, ruler.min.y), pos2(x, ruler.max.y)], Stroke::new(1.0, look::line()));
        if b < bars_now {
            p.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, format!("{}", b + 1), look::regular(11.0), look::text_dim());
        }
    }
    let strip_resp = ui.interact(strip, ui.id().with("phrase"), Sense::click_and_drag());
    p.rect_filled(strip, 4.0, look::pick(0x1a1a1a, 0xffffff));
    p.rect_stroke(strip, 4.0, Stroke::new(1.0, if strip_resp.dragged() { YELLOW } else { look::line() }), egui::StrokeKind::Inside);
    let len = host.session().length_ticks().max(1) as f32;
    let notes = host.session().notes.clone();
    for n in &notes {
        let x = strip.min.x + 4.0 + (strip.width() - 8.0) * n.pos as f32 / len;
        let y = strip.max.y - 6.0 - (n.pitch.saturating_sub(30) as f32 / 40.0).clamp(0.0, 1.0) * (strip.height() - 12.0);
        let h = 3.0 + n.velocity as f32 / 40.0;
        p.rect_filled(Rect::from_min_size(pos2(x, y - h), vec2(3.0, h)), 1.0, YELLOW);
    }
    if strip_resp.drag_started() {
        host.drag_phrase();
    }

    if *picking {
        character_browser(ui, body, host, drummer_query, kit_query, groove_query);
        return;
    }
    ui.data_mut(|d| d.insert_temp(ui.id().with("browser-open"), false));

    // Tabs.
    let tab = ui.data(|d| d.get_temp::<usize>(ui.id().with("tab")).unwrap_or(0));
    let mut tab_now = tab;
    let mut tab_x = body.min.x + 12.0;
    for (i, name) in ["Main", "Mixer", "Details", "Manual", "Match", "Designer"].iter().enumerate() {
        let w = if *name == "Designer" { 84.0 } else { 72.0 };
        let r = Rect::from_min_size(pos2(tab_x, body.min.y), vec2(w, 24.0));
        if button(ui, r, name) {
            tab_now = i;
        }
        if tab_now == i {
            p.rect_filled(Rect::from_min_size(pos2(r.min.x, r.max.y - 2.0), vec2(r.width(), 2.0)), 0.0, YELLOW);
        }
        tab_x += w + 6.0;
    }
    if tab_now == 5 && tab != 5 {
        host.ensure_designer_kit();
    }
    ui.data_mut(|d| d.insert_temp(ui.id().with("tab"), tab_now));

    let panel = Rect::from_min_max(pos2(body.min.x + 8.0, body.min.y + 32.0), pos2(body.max.x - 8.0, body.max.y - 8.0));
    match tab_now {
        1 => mixer_tab(ui, panel, host),
        2 => details(ui, panel, host),
        3 => manual(ui, panel, host),
        4 => match_tab(ui, panel, host),
        5 => designer_tab(ui, panel, host),
        _ => main_tab(ui, panel, host),
    }
}

fn mixer_tab(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let master_w = 58.0;
    let gap = 4.0;
    let strip_w = ((panel.width() - master_w - gap) / CHANNEL_COUNT as f32).max(48.0);
    for i in 0..CHANNEL_COUNT {
        let r = Rect::from_min_size(pos2(panel.min.x + i as f32 * strip_w, panel.min.y), vec2(strip_w - 2.0, panel.height()));
        mixer_strip(ui, r, i, host);
    }
    let master = Rect::from_min_size(pos2(panel.max.x - master_w, panel.min.y), vec2(master_w, panel.height()));
    mixer_master(ui, master, host);
}

fn mixer_strip(ui: &mut egui::Ui, r: Rect, index: usize, host: &mut dyn DrummerHost) {
    let ch = host.session().mixer.channels[index];
    ui.painter().rect_filled(r, 4.0, look::pick(0x1c1c1c, 0xffffff));
    ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, look::line()), egui::StrokeKind::Inside);
    ui.painter().text(pos2(r.center().x, r.min.y + 12.0), Align2::CENTER_CENTER, CHANNEL_SHORT[index], look::regular(11.0), look::text());

    let mute_r = Rect::from_center_size(pos2(r.center().x, r.min.y + 30.0), vec2(22.0, 16.0));
    let mute_resp = ui.interact(mute_r, ui.id().with(("mix-mute", index)), Sense::click());
    ui.painter().rect_filled(mute_r, 3.0, if ch.mute { YELLOW } else { look::group_bg() });
    ui.painter().text(mute_r.center(), Align2::CENTER_CENTER, "M", look::regular(11.0), if ch.mute { Color32::BLACK } else { look::text() });
    if mute_resp.clicked() {
        host.edit_mix(&mut |s| s.mixer.channels[index].mute = !s.mixer.channels[index].mute);
    }

    let pan_r = Rect::from_min_size(pos2(r.min.x + 4.0, r.min.y + 44.0), vec2(r.width() - 8.0, 28.0));
    if let Some(pan) = mixer_pan(ui, pan_r, index, ch.pan) {
        host.edit_mix(&mut |s| s.mixer.channels[index].pan = pan);
    }

    let comp_r = Rect::from_min_size(pos2(r.min.x + 2.0, r.min.y + 74.0), vec2(r.width() - 4.0, 52.0));
    if let Some(comp) = mixer_knob(ui, comp_r, ("mix-comp", index), "Comp", ch.compress) {
        host.edit_mix(&mut |s| s.mixer.channels[index].compress = comp);
    }

    let fader = Rect::from_min_max(pos2(r.min.x + 8.0, r.min.y + 132.0), pos2(r.max.x - 8.0, r.max.y - 18.0));
    if let Some(volume) = mixer_fader(ui, fader, ("mix-vol", index), ch.volume) {
        host.edit_mix(&mut |s| s.mixer.channels[index].volume = volume);
    }
    ui.painter().text(pos2(r.center().x, r.max.y - 8.0), Align2::CENTER_CENTER, gain_label(ch.volume), look::regular(10.0), look::text_dim());
}

fn mixer_master(ui: &mut egui::Ui, r: Rect, host: &mut dyn DrummerHost) {
    let master = host.session().mixer.master;
    ui.painter().rect_filled(r, 4.0, look::pick(0x242424, 0xf4f4f6));
    ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, look::line()), egui::StrokeKind::Inside);
    ui.painter().text(pos2(r.center().x, r.min.y + 12.0), Align2::CENTER_CENTER, "Master", look::semibold(11.0), look::text());
    let fader = Rect::from_min_max(pos2(r.min.x + 10.0, r.min.y + 28.0), pos2(r.max.x - 10.0, r.max.y - 18.0));
    if let Some(volume) = mixer_fader(ui, fader, "mix-master", master) {
        host.edit_mix(&mut |s| s.mixer.master = volume);
    }
    ui.painter().text(pos2(r.center().x, r.max.y - 8.0), Align2::CENTER_CENTER, gain_label(master), look::regular(10.0), look::text_dim());
}

fn mixer_pan(ui: &mut egui::Ui, r: Rect, index: usize, pan: f32) -> Option<f32> {
    ui.painter().text(pos2(r.center().x, r.min.y + 6.0), Align2::CENTER_CENTER, "Pan", look::regular(10.0), look::text_dim());
    let track = Rect::from_min_size(pos2(r.min.x, r.min.y + 14.0), vec2(r.width(), 6.0));
    let resp = ui.interact(track.expand(6.0), ui.id().with(("mix-pan", index)), Sense::click_and_drag());
    ui.painter().rect_filled(track, 3.0, look::pick(0x3a3a3a, 0xd0d0d4));
    let t = ((pan.clamp(-1.0, 1.0) + 1.0) * 0.5).clamp(0.0, 1.0);
    ui.painter().circle_filled(pos2(track.min.x + t * track.width(), track.center().y), 5.0, YELLOW);
    if resp.double_clicked() {
        return Some(0.0);
    }
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let x = resp.interact_pointer_pos().unwrap().x;
        let next = (((x - track.min.x) / track.width()).clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
        if (next - pan).abs() > 1e-4 {
            return Some(next);
        }
    }
    None
}

fn mixer_knob(ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str, value: f32) -> Option<f32> {
    let resp = ui.interact(r, ui.id().with(id), Sense::click_and_drag());
    let c = pos2(r.center().x, r.min.y + 20.0);
    let start = std::f32::consts::PI * (0.5 + 1.0 / 6.0);
    let sweep = std::f32::consts::PI * 5.0 / 3.0;
    let frac = value.clamp(0.0, 1.0);
    let ring_r = 14.0;
    let p = ui.painter();
    knob_arc(p, c, ring_r, start, start + sweep, 3.0, Color32::from_gray(0x2a));
    if frac > 0.01 {
        knob_arc(p, c, ring_r, start, start + sweep * frac, 3.0, YELLOW);
    }
    p.circle_filled(c, 11.0, Color32::from_gray(if resp.hovered() || resp.dragged() { 0x44 } else { 0x3a }));
    let ang = start + sweep * frac;
    p.line_segment([pos2(c.x + ang.cos() * 5.0, c.y + ang.sin() * 5.0), pos2(c.x + ang.cos() * 10.0, c.y + ang.sin() * 10.0)], Stroke::new(2.0, YELLOW));
    p.text(pos2(r.center().x, r.max.y - 6.0), Align2::CENTER_CENTER, name, look::regular(10.0), look::text());
    if resp.double_clicked() {
        return Some(0.0);
    }
    if resp.dragged() {
        let next = (value - resp.drag_delta().y * 0.008).clamp(0.0, 1.0);
        if (next - value).abs() > 1e-4 {
            return Some(next);
        }
    }
    None
}

fn mixer_fader(ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, gain: f32) -> Option<f32> {
    let resp = ui.interact(r, ui.id().with(id), Sense::click_and_drag());
    let track = Rect::from_center_size(r.center(), vec2(6.0, r.height() - 8.0));
    ui.painter().rect_filled(track, 3.0, look::pick(0x3a3a3a, 0xd0d0d4));
    let t = gain_to_fader(gain);
    let y = track.max.y - t * track.height();
    let cap = Rect::from_center_size(pos2(track.center().x, y), vec2(r.width().min(28.0), 10.0));
    ui.painter().rect_filled(cap, 2.0, if resp.hovered() || resp.dragged() { YELLOW } else { look::pick(0xd0d0d0, 0x3a3a3a) });
    if resp.double_clicked() {
        return Some(1.0);
    }
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let py = resp.interact_pointer_pos().unwrap().y;
        let next_t = (1.0 - (py - track.min.y) / track.height()).clamp(0.0, 1.0);
        let next = fader_to_gain(next_t);
        if (next - gain).abs() > 1e-4 {
            return Some(next);
        }
    }
    None
}

fn gain_to_fader(gain: f32) -> f32 {
    let g = gain.clamp(0.0, max_gain());
    if g <= 1.0 { g * 0.8 } else { 0.8 + (g - 1.0) / (max_gain() - 1.0) * 0.2 }
}

fn fader_to_gain(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.8 { t / 0.8 } else { 1.0 + (t - 0.8) / 0.2 * (max_gain() - 1.0) }
}

fn gain_label(gain: f32) -> String {
    if gain <= 1e-4 {
        "-inf".into()
    } else {
        format!("{:.1}", 20.0 * gain.log10())
    }
}

fn match_tab(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let view = host.match_view();
    let left = Rect::from_min_max(panel.min, pos2(panel.min.x + 520.0, panel.max.y));
    let right = Rect::from_min_max(pos2(left.max.x + 12.0, panel.min.y), panel.max);

    ui.painter().text(pos2(left.min.x + 8.0, left.min.y + 14.0), Align2::LEFT_CENTER, "Groove Matcher", look::semibold(14.0), look::text());
    let browse = Rect::from_min_size(pos2(left.min.x + 8.0, left.min.y + 28.0), vec2(72.0, 24.0));
    let clear = Rect::from_min_size(pos2(browse.max.x + 8.0, browse.min.y), vec2(64.0, 24.0));
    let analyze = Rect::from_min_size(pos2(clear.max.x + 8.0, browse.min.y), vec2(84.0, 24.0));
    if button(ui, browse, "Browse") {
        host.open_match_audio();
    }
    if button(ui, clear, "Clear") {
        host.clear_match_audio();
    }
    if button(ui, analyze, "Analyze") {
        host.analyze_match();
    }
    let file_label = if view.has_audio {
        format!("{}  ·  {:.1}s", view.file_name, view.seconds)
    } else {
        "Drop a WAV, AIFF, MP3, FLAC or OGG file".into()
    };
    ui.painter().text(pos2(left.min.x + 8.0, left.min.y + 66.0), Align2::LEFT_CENTER, file_label, look::regular(12.0), look::text_dim());
    if view.analyzing {
        ui.painter().text(pos2(left.min.x + 8.0, left.min.y + 84.0), Align2::LEFT_CENTER, format!("Analyzing… {}%", view.progress), look::regular(12.0), YELLOW);
    } else if !view.status.is_empty() {
        ui.painter().text(pos2(left.min.x + 8.0, left.min.y + 84.0), Align2::LEFT_CENTER, &view.status, look::regular(12.0), look::text_dim());
    }

    let mut bpm_x = left.min.x + 8.0;
    let bpm_y = left.min.y + 100.0;
    let mut bpms = Vec::new();
    if view.bpm > 0.0 {
        bpms.push((view.bpm, format!("{:.1} detected", view.bpm)));
    }
    for c in &view.candidates {
        if (*c - view.bpm).abs() > 5.0 {
            bpms.push((*c, format!("{:.1}", c)));
        }
    }
    for (bpm, label) in bpms {
        let w = 108.0;
        let r = Rect::from_min_size(pos2(bpm_x, bpm_y), vec2(w, 24.0));
        if button(ui, r, &label) {
            host.set_match_bpm(bpm);
        }
        if (view.selected_bpm - bpm).abs() < 0.05 {
            ui.painter().rect_filled(Rect::from_min_size(pos2(r.min.x, r.max.y - 2.0), vec2(r.width(), 2.0)), 0.0, YELLOW);
        }
        bpm_x += w + 6.0;
    }
    let custom = Rect::from_min_size(pos2(left.min.x + 8.0, left.min.y + 130.0), vec2(80.0, 24.0));
    let mut custom_text = view.custom_bpm.clone();
    ui.put(custom, egui::TextEdit::singleline(&mut custom_text).hint_text("BPM").desired_width(custom.width()));
    if custom_text != view.custom_bpm {
        host.set_match_custom_bpm(custom_text.clone());
    }
    if button(ui, Rect::from_min_size(pos2(custom.max.x + 8.0, custom.min.y), vec2(56.0, 24.0)), "Use") {
        if let Ok(bpm) = custom_text.trim().parse::<f32>() {
            host.set_match_bpm(bpm);
        }
    }

    let plays = [
        (MatchPlay::Both, "Play Both"),
        (MatchPlay::Audio, "Audio"),
        (MatchPlay::Groove, "Groove"),
        (MatchPlay::Stopped, "Stop"),
    ];
    for (i, (mode, label)) in plays.iter().enumerate() {
        let r = Rect::from_min_size(pos2(left.min.x + 8.0 + i as f32 * 86.0, left.min.y + 162.0), vec2(80.0, 24.0));
        if button(ui, r, label) {
            host.set_match_play(*mode);
        }
        if view.play == *mode {
            ui.painter().rect_filled(Rect::from_min_size(pos2(r.min.x, r.max.y - 2.0), vec2(r.width(), 2.0)), 0.0, YELLOW);
        }
    }

    let list = Rect::from_min_max(pos2(left.min.x + 8.0, left.min.y + 196.0), pos2(left.max.x - 8.0, left.max.y - 8.0));
    let mut pick = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
        egui::ScrollArea::vertical().id_salt("match-list").auto_shrink([false, false]).show(ui, |ui| {
            if view.matches.is_empty() {
                ui.label(egui::RichText::new("Analyze a clip to see matching grooves").font(look::regular(13.0)).color(look::text_dim()));
            }
            for (i, m) in view.matches.iter().enumerate() {
                let current = view.selected == Some(i);
                let text = format!("{:>3.0}%   {}   {}", m.score, m.genre, m.name);
                let color = if current { YELLOW } else { look::text() };
                if ui.selectable_label(current, egui::RichText::new(text).font(look::regular(13.0)).color(color)).clicked() {
                    pick = Some(i);
                }
            }
        });
    });
    if let Some(i) = pick {
        host.choose_match(i);
    }

    let groove = host.session().groove_label().unwrap_or_else(|| "No groove loaded".into());
    ui.painter().text(pos2(right.min.x + 8.0, right.min.y + 14.0), Align2::LEFT_CENTER, groove, look::semibold(14.0), look::text());
    let knobs = [
        ("Fills", host.session().params.fills, 0.0),
        ("Swing", host.session().params.swing, 0.0),
        ("Feel", (host.session().params.feel + 1.0) * 0.5, 0.5),
        ("Ghost", host.session().params.ghost_notes, 0.0),
        ("Humanize", host.session().params.humanize, 0.0),
        ("Hi-Hat", host.session().params.hihat, 0.0),
    ];
    for (i, (name, value, origin)) in knobs.iter().enumerate() {
        let col = i % 3;
        let row = i / 3;
        let r = Rect::from_min_size(pos2(right.min.x + 8.0 + col as f32 * 80.0, right.min.y + 32.0 + row as f32 * 90.0), vec2(64.0, 84.0));
        match *name {
            "Fills" => knob(ui, r, name, *value, *origin, &mut |v, host| host.edit(&mut |s| s.params.fills = v), host),
            "Swing" => knob(ui, r, name, *value, *origin, &mut |v, host| host.edit(&mut |s| s.params.swing = v), host),
            "Feel" => knob(ui, r, name, *value, *origin, &mut |v, host| host.edit(&mut |s| s.params.feel = v * 2.0 - 1.0), host),
            "Ghost" => knob(ui, r, name, *value, *origin, &mut |v, host| host.edit(&mut |s| s.params.ghost_notes = v), host),
            "Humanize" => knob(ui, r, name, *value, *origin, &mut |v, host| host.edit(&mut |s| s.params.humanize = v), host),
            _ => knob(ui, r, name, *value, *origin, &mut |v, host| host.edit(&mut |s| s.params.hihat = v), host),
        }
    }
    let rows = [
        ("Kick & Snare", host.session().params.kick_snare.level),
        ("Hi-Hat / Cymbal", host.session().params.cymbals.level),
        ("Percussion", host.session().params.percussion.level),
    ];
    let rows_top = right.min.y + 220.0;
    for (i, (name, level)) in rows.iter().enumerate() {
        let r = Rect::from_min_size(pos2(right.min.x + 8.0, rows_top + i as f32 * 40.0), vec2(right.width() - 16.0, 36.0));
        if let Some(next) = kit_level_slider(ui, r, name, *level, &format!("match-{name}")) {
            host.edit(&mut |s| match i {
                0 => s.params.kick_snare.level = next,
                1 => s.params.cymbals.level = next,
                _ => s.params.percussion.level = next,
            });
        }
    }
    let bars = host.session().bars;
    ui.painter().text(pos2(right.min.x + 8.0, rows_top + 132.0), Align2::LEFT_CENTER, format!("Bars  {bars}"), look::regular(13.0), look::text());
    if button(ui, Rect::from_min_size(pos2(right.min.x + 90.0, rows_top + 120.0), vec2(28.0, 24.0)), "−") {
        host.edit(&mut |s| s.bars = s.bars.saturating_sub(1).max(BARS_MIN));
    }
    if button(ui, Rect::from_min_size(pos2(right.min.x + 124.0, rows_top + 120.0), vec2(28.0, 24.0)), "+") {
        host.edit(&mut |s| s.bars = (s.bars + 1).min(BARS_MAX));
    }
}

fn designer_tab(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let page = ui.data(|d| d.get_temp::<usize>(ui.id().with("dmd-page")).unwrap_or(0)).min(2);
    let selected = ui.data(|d| d.get_temp::<u8>(ui.id().with("dmd-sel")).unwrap_or(FIRST_PAD));
    let pane = ui.data(|d| d.get_temp::<u8>(ui.id().with("dmd-pane")).unwrap_or(0));
    let left = Rect::from_min_max(panel.min, pos2(panel.min.x + 500.0, panel.max.y));
    let right = Rect::from_min_max(pos2(left.max.x + 12.0, panel.min.y), panel.max);
    let kit_id = host.session().designer_kit_id();
    let kit_name = browser_kits()
        .into_iter()
        .find(|k| k.id == kit_id)
        .map(|k| format!("{} · {}", k.group, k.name))
        .unwrap_or_else(|| STYLES.get(host.session().dmd.style as usize).copied().unwrap_or("Drum Synth Kit").to_string());
    let status = host.designer_status();
    let title = if status.is_empty() {
        format!("Drum Machine Designer  ·  {kit_name}")
    } else {
        format!("Drum Machine Designer  ·  {kit_name}  ·  {status}")
    };
    ui.painter().text(pos2(left.min.x + 8.0, left.min.y + 12.0), Align2::LEFT_CENTER, title, look::semibold(14.0), look::text());

    let grid = Rect::from_min_max(pos2(left.min.x + 8.0, left.min.y + 28.0), pos2(left.max.x - 8.0, left.max.y - 36.0));
    let gap = 6.0;
    let pw = (grid.width() - gap * 5.0) / 4.0;
    let ph = (grid.height() - gap * 5.0) / 4.0;
    let mut hover = None;
    let mut pick = None;
    let mut play = None;
    let hits = host.recent_hits();
    for k in 0..16 {
        let pos = page * 16 + k;
        let note = FIRST_PAD + pos as u8;
        let row = k / 4;
        let col = k % 4;
        let r = Rect::from_min_size(
            pos2(grid.min.x + gap + col as f32 * (pw + gap), grid.max.y - gap - (row as f32 + 1.0) * (ph + gap) + gap),
            vec2(pw, ph),
        );
        let resp = ui.interact(r, ui.id().with(("dmd-pad", pos)), Sense::click());
        if resp.hovered() {
            hover = Some(note);
        }
        if resp.clicked() {
            pick = Some(note);
            play = Some(note);
        }
        let pad = host.session().dmd.pad(note);
        let has_sample = pad.and_then(|p| p.sample.as_ref()).is_some();
        let empty = pad.is_some_and(|p| p.kit >= dmd::NO_KIT && p.sample.is_none());
        let muted = dmd::DmdDoc::index(note).is_some_and(|i| host.session().dmd.muted[i]);
        let any_solo = host.session().dmd.soloed.iter().any(|s| *s);
        let solo = dmd::DmdDoc::index(note).is_some_and(|i| host.session().dmd.soloed[i]);
        let mut base = if has_sample {
            Color32::from_rgb(0x3d, 0x7f, 0xb8)
        } else if empty {
            Color32::from_gray(0x3a)
        } else {
            Color32::from_rgb(0x5a, 0x4a, 0x8a)
        };
        if muted || (any_solo && !solo) {
            base = base.gamma_multiply(0.35);
        }
        let flash = hits.iter().filter(|(p, _, _)| *p == note).map(|(_, vel, fade)| (*vel as f32 / 127.0) * fade).fold(0.0f32, f32::max);
        if flash > 0.0 {
            base = base.gamma_multiply(1.0 + flash);
        }
        ui.painter().rect_filled(r, 8.0, if resp.hovered() { base.gamma_multiply(1.15) } else { base });
        if selected == note {
            ui.painter().rect_stroke(r, 8.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Inside);
        }
        ui.painter().text(r.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, dmd::note_name(note), look::regular(10.0), Color32::from_white_alpha(180));
        let name = host.session().dmd.pad_name(note);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, name, look::regular(11.0), look::text());
    }
    if let Some(note) = pick {
        ui.data_mut(|d| d.insert_temp(ui.id().with("dmd-sel"), note));
    }
    if let Some(note) = play {
        host.play_note(note, 110);
    }
    let selected = ui.data(|d| d.get_temp::<u8>(ui.id().with("dmd-sel")).unwrap_or(FIRST_PAD));
    host.set_designer_target(selected, hover);

    let mut page_now = page;
    if button(ui, Rect::from_min_size(pos2(left.min.x + 180.0, left.max.y - 28.0), vec2(28.0, 22.0)), "‹") && page_now > 0 {
        page_now -= 1;
    }
    for pg in 0..3 {
        let r = Rect::from_center_size(pos2(left.min.x + 230.0 + pg as f32 * 18.0, left.max.y - 17.0), vec2(12.0, 12.0));
        let resp = ui.interact(r, ui.id().with(("dmd-page-dot", pg)), Sense::click());
        ui.painter().circle_stroke(r.center(), 4.0, Stroke::new(1.0, look::text_dim()));
        if page_now == pg {
            ui.painter().circle_filled(r.center(), 4.0, Color32::WHITE);
        }
        if resp.clicked() {
            page_now = pg;
        }
    }
    if button(ui, Rect::from_min_size(pos2(left.min.x + 290.0, left.max.y - 28.0), vec2(28.0, 22.0)), "›") && page_now < 2 {
        page_now += 1;
    }
    ui.data_mut(|d| d.insert_temp(ui.id().with("dmd-page"), page_now));

    let pad_label = format!("Pad {} — {}", dmd::note_name(selected), host.session().dmd.pad_name(selected));
    ui.painter().text(pos2(right.min.x + 8.0, right.min.y + 12.0), Align2::LEFT_CENTER, pad_label, look::semibold(13.0), look::text());
    let panes = [(0u8, "Kit"), (1, "Pad"), (2, "Drum Synth")];
    let mut pane_now = pane;
    for (i, (id, label)) in panes.iter().enumerate() {
        let r = Rect::from_min_size(pos2(right.min.x + 8.0 + i as f32 * 92.0, right.min.y + 28.0), vec2(86.0, 22.0));
        if button(ui, r, label) {
            pane_now = *id;
        }
        if pane_now == *id {
            ui.painter().rect_filled(Rect::from_min_size(pos2(r.min.x, r.max.y - 2.0), vec2(r.width(), 2.0)), 0.0, YELLOW);
        }
    }
    ui.data_mut(|d| d.insert_temp(ui.id().with("dmd-pane"), pane_now));

    let load = Rect::from_min_size(pos2(right.min.x + 8.0, right.min.y + 56.0), vec2(120.0, 22.0));
    let clear = Rect::from_min_size(pos2(load.max.x + 6.0, load.min.y), vec2(64.0, 22.0));
    let mute = Rect::from_min_size(pos2(clear.max.x + 6.0, load.min.y), vec2(56.0, 22.0));
    let solo = Rect::from_min_size(pos2(mute.max.x + 6.0, load.min.y), vec2(56.0, 22.0));
    if button(ui, load, "Load Audio File") {
        host.open_pad_audio(selected);
    }
    if button(ui, clear, "Clear") {
        host.clear_pad_audio(selected);
    }
    let muted = dmd::DmdDoc::index(selected).is_some_and(|i| host.session().dmd.muted[i]);
    let soloed = dmd::DmdDoc::index(selected).is_some_and(|i| host.session().dmd.soloed[i]);
    if button(ui, mute, if muted { "Muted" } else { "Mute" }) {
        host.edit(&mut |s| {
            if let Some(i) = dmd::DmdDoc::index(selected) {
                s.dmd.muted[i] = !s.dmd.muted[i];
                s.dmd.touch();
            }
        });
    }
    if button(ui, solo, if soloed { "Soloed" } else { "Solo" }) {
        host.edit(&mut |s| {
            if let Some(i) = dmd::DmdDoc::index(selected) {
                s.dmd.soloed[i] = !s.dmd.soloed[i];
                s.dmd.touch();
            }
        });
    }

    let mut y = right.min.y + 88.0;
    match pane_now {
        0 => {
            designer_kit_choice(ui, right, y, host);
            y += 28.0;
            designer_slider(ui, right, y, "Volume", host.session().dmd.volume, -40.0, 12.0, host, &mut |s, v| { s.dmd.volume = v; s.dmd.touch(); });
            y += 26.0;
            designer_slider(ui, right, y, "Room", host.session().dmd.room, 0.0, 1.0, host, &mut |s, v| { s.dmd.room = v; s.dmd.touch(); });
            y += 26.0;
            designer_slider(ui, right, y, "Punch", host.session().dmd.punch, 0.0, 1.0, host, &mut |s, v| { s.dmd.punch = v; s.dmd.touch(); });
            y += 26.0;
            designer_slider(ui, right, y, "Hi-Hat Tone", host.session().dmd.hat_tone, -1.0, 1.0, host, &mut |s, v| { s.dmd.hat_tone = v; s.dmd.touch(); });
            y += 26.0;
            designer_slider(ui, right, y, "Snare Wires", host.session().dmd.wires, 0.0, 2.0, host, &mut |s, v| { s.dmd.wires = v; s.dmd.touch(); });
            y += 26.0;
            designer_slider(ui, right, y, "Stereo Width", host.session().dmd.width, 0.0, 1.0, host, &mut |s, v| { s.dmd.width = v; s.dmd.touch(); });
        }
        1 => {
            let pad = host.session().dmd.pad(selected).cloned();
            if let Some(pad) = pad {
                designer_slider(ui, right, y, "Tune", pad.tune, -24.0, 24.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.tune = v; }
                    s.dmd.touch();
                });
                y += 26.0;
                designer_slider(ui, right, y, "Level", pad.level, -40.0, 12.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.level = v; }
                    s.dmd.touch();
                });
                y += 26.0;
                designer_slider(ui, right, y, "Pan", pad.pan, -1.0, 1.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.pan = v; }
                    s.dmd.touch();
                });
                y += 26.0;
                designer_slider(ui, right, y, "Decay", pad.decay, 0.1, 4.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.decay = v; }
                    s.dmd.touch();
                });
                y += 26.0;
                designer_slider(ui, right, y, "Exclusive", pad.choke as f32, 0.0, 8.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.choke = v.round() as u8; }
                    s.dmd.touch();
                });
            }
        }
        _ => {
            let pad = host.session().dmd.pad(selected).cloned();
            if let Some(pad) = pad {
                designer_choice(ui, right, y, "Kit", PAD_KITS, pad.kit, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.kit = v; }
                    s.dmd.touch();
                });
                y += 28.0;
                designer_slider(ui, right, y, "Sound", pad.src as f32, 0.0, 127.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.src = v.round() as u8; }
                    s.dmd.touch();
                });
                y += 26.0;
                designer_slider(ui, right, y, "Tune", pad.tune, -24.0, 24.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.tune = v; }
                    s.dmd.touch();
                });
                y += 26.0;
                designer_slider(ui, right, y, "Decay", pad.decay, 0.1, 4.0, host, &mut |s, v| {
                    if let Some(p) = s.dmd.pad_mut(selected) { p.decay = v; }
                    s.dmd.touch();
                });
            }
        }
    }
    let _ = y;
}

fn designer_slider(ui: &mut egui::Ui, panel: Rect, y: f32, name: &str, value: f32, lo: f32, hi: f32, host: &mut dyn DrummerHost, set: &mut dyn FnMut(&mut Session, f32)) {
    ui.painter().text(pos2(panel.min.x + 8.0, y + 10.0), Align2::LEFT_CENTER, name, look::regular(12.0), look::text());
    let track = Rect::from_min_size(pos2(panel.min.x + 110.0, y + 6.0), vec2((panel.width() - 150.0).max(80.0), 8.0));
    let resp = ui.interact(track.expand(6.0), ui.id().with(("dmd", name)), Sense::click_and_drag());
    ui.painter().rect_filled(track, 4.0, look::pick(0x3a3a3a, 0xd0d0d4));
    let t = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
    ui.painter().circle_filled(pos2(track.min.x + t * track.width(), track.center().y), 7.0, YELLOW);
    ui.painter().text(pos2(panel.max.x - 8.0, y + 10.0), Align2::RIGHT_CENTER, format!("{value:.2}"), look::regular(11.0), look::text_dim());
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let x = resp.interact_pointer_pos().unwrap().x;
        let v = lo + ((x - track.min.x) / track.width()).clamp(0.0, 1.0) * (hi - lo);
        host.edit(&mut |s| set(s, v));
    }
}

fn designer_kit_choice(ui: &mut egui::Ui, panel: Rect, y: f32, host: &mut dyn DrummerHost) {
    ui.painter().text(pos2(panel.min.x + 8.0, y + 12.0), Align2::LEFT_CENTER, "Kit", look::regular(12.0), look::text());
    let kits = browser_kits();
    let current = host.session().designer_kit_id();
    let shown = kits
        .iter()
        .find(|k| k.id == current)
        .map(|k| format!("{} · {}", k.group, k.name))
        .unwrap_or_else(|| current.clone());
    let mut pick = None;
    let r = Rect::from_min_size(pos2(panel.min.x + 110.0, y), vec2((panel.width() - 126.0).max(120.0), 24.0));
    egui::ComboBox::from_id_salt("dmd-kit").selected_text(shown).width(r.width()).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)), |ui| {
        for kit in &kits {
            let label = format!("{} · {}", kit.group, kit.name);
            if ui.selectable_label(kit.id == current, label).clicked() {
                pick = Some(kit.id.clone());
            }
        }
    });
    if let Some(id) = pick {
        host.load_designer_kit(&id);
    }
}

fn designer_choice(ui: &mut egui::Ui, panel: Rect, y: f32, name: &str, names: &[&str], current: u8, host: &mut dyn DrummerHost, set: &mut dyn FnMut(&mut Session, u8)) {
    ui.painter().text(pos2(panel.min.x + 8.0, y + 12.0), Align2::LEFT_CENTER, name, look::regular(12.0), look::text());
    let mut pick = None;
    let r = Rect::from_min_size(pos2(panel.min.x + 110.0, y), vec2((panel.width() - 126.0).max(120.0), 24.0));
    let shown = names.get(current as usize).copied().unwrap_or(names[0]);
    egui::ComboBox::from_id_salt(("dmd", name)).selected_text(shown).width(r.width()).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)), |ui| {
        for (i, n) in names.iter().enumerate() {
            if ui.selectable_label(current as usize == i, *n).clicked() {
                pick = Some(i as u8);
            }
        }
    });
    if let Some(v) = pick {
        host.edit(&mut |s| set(s, v));
    }
}

fn main_tab(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let pad = Rect::from_min_size(pos2(panel.min.x + 8.0, panel.min.y + 8.0), vec2(280.0, 220.0));
    xy_pad(ui, pad, host);
    let mut x = pad.max.x + 24.0;
    let y = panel.min.y + 16.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Fills", host.session().params.fills, 0.0, &mut |v, host| host.edit(&mut |s| s.params.fills = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Swing", host.session().params.swing, 0.0, &mut |v, host| host.edit(&mut |s| s.params.swing = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Feel", (host.session().params.feel + 1.0) * 0.5, 0.5, &mut |v, host| host.edit(&mut |s| s.params.feel = v * 2.0 - 1.0), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Ghost", host.session().params.ghost_notes, 0.0, &mut |v, host| host.edit(&mut |s| s.params.ghost_notes = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Humanize", host.session().params.humanize, 0.0, &mut |v, host| host.edit(&mut |s| s.params.humanize = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Hi-Hat", host.session().params.hihat, 0.0, &mut |v, host| host.edit(&mut |s| s.params.hihat = v), host);

    let pads = kit_pads(ui, panel, pad, host);

    // Kit sections.
    let rows = [
        ("Kick & Snare", host.session().params.kick_snare.level),
        ("Hi-Hat / Cymbal", host.session().params.cymbals.level),
        ("Percussion", host.session().params.percussion.level),
    ];
    let rows_top = pad.max.y.max(pads.max.y) + 8.0;
    for (i, (name, level)) in rows.iter().enumerate() {
        let r = Rect::from_min_size(pos2(panel.min.x + 8.0, rows_top + i as f32 * 40.0), vec2(panel.width() - 16.0, 36.0));
        if let Some(next) = kit_level_slider(ui, r, name, *level, &format!("main-{name}")) {
            host.edit(&mut |s| match i {
                0 => s.params.kick_snare.level = next,
                1 => s.params.cymbals.level = next,
                _ => s.params.percussion.level = next,
            });
        }
    }
}

/// Pads in the old kit-photo area, left to right and top to bottom.
#[derive(Clone, Copy)]
enum Pad {
    Kick,
    Snare,
    Rim,
    Clap,
    Hat,
    HatOpen,
    TomHigh,
    TomMid,
    TomLow,
    TomFloor,
    Crash,
    Crash2,
    Splash,
    China,
    Ride,
    RideBell,
    Percussion,
}

const PADS: [Pad; 17] = [
    Pad::Kick,
    Pad::Snare,
    Pad::Rim,
    Pad::Clap,
    Pad::Hat,
    Pad::HatOpen,
    Pad::TomHigh,
    Pad::TomMid,
    Pad::TomLow,
    Pad::TomFloor,
    Pad::Crash,
    Pad::Crash2,
    Pad::Splash,
    Pad::China,
    Pad::Ride,
    Pad::RideBell,
    Pad::Percussion,
];

impl Pad {
    fn label(self) -> &'static str {
        match self {
            Pad::Kick => "Kick",
            Pad::Snare => "Snare",
            Pad::Rim => "Rim",
            Pad::Clap => "Clap",
            Pad::Hat => "Hi-Hat",
            Pad::HatOpen => "Open Hat",
            Pad::TomHigh => "Tom High",
            Pad::TomMid => "Tom Mid",
            Pad::TomLow => "Tom Low",
            Pad::TomFloor => "Floor Tom",
            Pad::Crash => "Crash",
            Pad::Crash2 => "Crash 2",
            Pad::Splash => "Splash",
            Pad::China => "China",
            Pad::Ride => "Ride",
            Pad::RideBell => "Ride Bell",
            Pad::Percussion => "Percussion",
        }
    }

    fn piece(self) -> lg_players::kit::Piece {
        use lg_players::kit::Piece::*;
        match self {
            Pad::Kick => Kick,
            Pad::Snare => Snare,
            Pad::Rim => SideStick,
            Pad::Clap => Clap,
            Pad::Hat => HatClosed,
            Pad::HatOpen => HatOpen,
            Pad::TomHigh => TomHigh,
            Pad::TomMid => TomMid,
            Pad::TomLow => TomLow,
            Pad::TomFloor => TomFloor,
            Pad::Crash => Crash,
            Pad::Crash2 => Crash2,
            Pad::Splash => Splash,
            Pad::China => China,
            Pad::Ride => Ride,
            Pad::RideBell => RideBell,
            Pad::Percussion => Tambourine,
        }
    }

    fn note(self, map: lg_players::kit::KitMap) -> u8 {
        map.note(self.piece())
    }
}

fn pad_lights(map: lg_players::kit::KitMap, pad: Pad, pitch: u8) -> bool {
    use lg_players::kit::{family_of_note, Family, Piece::*};
    if pad.note(map) == pitch {
        return true;
    }
    match pad {
        Pad::Rim => pitch == map.note(SideStick) || pitch == map.note(SnareRim),
        Pad::Hat => pitch == map.note(HatClosed) || pitch == map.note(HatHalf) || pitch == map.note(HatPedal),
        Pad::Percussion => {
            family_of_note(pitch) == Family::Percussion
                || lg_players::kit::ALL_PIECES.iter().any(|p| p.family() == Family::Percussion && map.note(*p) == pitch)
        }
        _ => false,
    }
}

fn kit_pads(ui: &mut egui::Ui, panel: Rect, xy: Rect, host: &mut dyn DrummerHost) -> Rect {
    let left = xy.max.x + 24.0;
    let top = panel.min.y + 16.0 + 84.0 + 8.0;
    let rows_h = 3.0 * 40.0 + 8.0;
    let max_w = (panel.max.x - 8.0 - left).max(80.0);
    let max_h = (panel.max.y - rows_h - top).max(40.0);
    let area = Rect::from_min_size(pos2(left, top), vec2(max_w, max_h));

    let map = host.session().kit_map();
    let mut glow = [0.0f32; 17];
    for (pitch, vel, fade) in host.recent_hits() {
        let brightness = (vel as f32 / 127.0) * fade;
        for (i, pad) in PADS.iter().enumerate() {
            if pad_lights(map, *pad, pitch) {
                glow[i] = glow[i].max(brightness);
            }
        }
    }

    const COLS: usize = 6;
    const ROWS: usize = 3;
    const LABEL_H: f32 = 14.0;
    let cell_w = area.width() / COLS as f32;
    let cell_h = area.height() / ROWS as f32;
    let radius = ((cell_w.min(cell_h - LABEL_H) - 8.0) * 0.5).max(8.0);
    let pads_id = ui.id().with("kit-pads");
    let held_id = pads_id.with("held");
    let mut pressed = None;

    for (i, pad) in PADS.iter().enumerate() {
        let col = i % COLS;
        let row = i / COLS;
        let cell = Rect::from_min_size(
            pos2(area.min.x + col as f32 * cell_w, area.min.y + row as f32 * cell_h),
            vec2(cell_w, cell_h),
        );
        let center = pos2(cell.center().x, cell.min.y + (cell_h - LABEL_H) * 0.5);
        let hit = Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0));
        ui.painter().circle_filled(center, radius, Color32::BLACK);
        if glow[i] > 0.0 {
            let inner = radius * 0.72;
            let v = glow[i].clamp(0.0, 1.0);
            let lit = Color32::from_rgb((255.0 * v) as u8, (236.0 * v) as u8, (170.0 * v) as u8);
            ui.painter().circle_filled(center, inner, lit);
        }
        ui.painter().circle_stroke(center, radius, Stroke::new(1.0, look::line()));
        ui.painter().text(
            pos2(cell.center().x, cell.max.y - 2.0),
            Align2::CENTER_BOTTOM,
            pad.label(),
            look::regular(10.0),
            look::text_dim(),
        );

        let resp = ui.interact(hit, pads_id.with(i), Sense::click());
        if resp.is_pointer_button_down_on() {
            pressed = Some(pad.note(map));
        }
    }

    if let Some(pitch) = pressed {
        let held = ui.data(|d| d.get_temp::<u8>(held_id)).unwrap_or(255);
        if held != pitch {
            if held != 255 {
                host.play_note(held, 0);
            }
            host.play_note(pitch, 100);
            ui.data_mut(|d| d.insert_temp(held_id, pitch));
        }
    } else if let Some(held) = ui.data(|d| d.get_temp::<u8>(held_id)) {
        host.play_note(held, 0);
        ui.data_mut(|d| d.remove::<u8>(held_id));
    }

    area
}

fn details(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let mut y = panel.min.y + 8.0;
    slider(ui, panel, y, "Dynamics", host.session().params.dynamics, 0.0, 2.0, host, &mut |s, v| s.params.dynamics = v);
    y += 36.0;
    slider(ui, panel, y, "Fill Complexity", host.session().params.fill_complexity, 0.0, 1.0, host, &mut |s, v| s.params.fill_complexity = v);
    y += 36.0;
    slider(ui, panel, y, "Phrase Variation", host.session().params.phrase_variation, 0.0, 1.0, host, &mut |s, v| s.params.phrase_variation = v);
    y += 44.0;

    let tempo = host.session().params.tempo;
    let mut tempo_pick = None;
    let tr = Rect::from_min_size(pos2(panel.min.x + 8.0, y), vec2(180.0, 24.0));
    egui::ComboBox::from_id_salt("tempo").selected_text(tempo.name()).width(180.0).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(tr)), |ui| {
        for t in TempoFeel::ALL {
            if ui.selectable_label(tempo == t, t.name()).clicked() {
                tempo_pick = Some(t);
            }
        }
    });
    if let Some(t) = tempo_pick {
        host.edit(&mut |s| s.params.tempo = t);
    }

    let snare = host.session().params.snare;
    let mut snare_pick = None;
    let sr = Rect::from_min_size(pos2(panel.min.x + 200.0, y), vec2(160.0, 24.0));
    let snare_name = match snare {
        SnareMode::Automatic => "Automatic",
        SnareMode::Snare => "Snare",
        SnareMode::SideStick => "Side Stick",
        SnareMode::Rimshot => "Rimshot",
    };
    egui::ComboBox::from_id_salt("snare").selected_text(snare_name).width(160.0).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(sr)), |ui| {
        for (m, name) in [(SnareMode::Automatic, "Automatic"), (SnareMode::Snare, "Snare"), (SnareMode::SideStick, "Side Stick"), (SnareMode::Rimshot, "Rimshot")] {
            if ui.selectable_label(snare == m, name).clicked() {
                snare_pick = Some(m);
            }
        }
    });
    if let Some(m) = snare_pick {
        host.edit(&mut |s| s.params.snare = m);
    }
    y += 36.0;

    choice(ui, panel, y, "Toms", TOM_CHOICES.as_slice(), host.session().params.toms, host, &mut |s, v| s.params.toms = v);
    y += 32.0;
    choice(ui, panel, y, "Cymbals", CYMBAL_CHOICES.as_slice(), host.session().params.cymbal_choice, host, &mut |s, v| s.params.cymbal_choice = v);
    y += 32.0;
    choice(ui, panel, y, "Percussion", PERC_CHOICES.as_slice(), host.session().params.perc_choice, host, &mut |s, v| s.params.perc_choice = v);
    y += 36.0;

    let toms_row = Rect::from_min_size(pos2(panel.min.x + 8.0, y), vec2(panel.width() - 16.0, 36.0));
    if let Some(next) = kit_level_slider(ui, toms_row, "Toms", host.session().params.toms_level, "details-Toms") {
        host.edit(&mut |s| s.params.toms_level = next);
    }
    y += 40.0;
    let crash_row = Rect::from_min_size(pos2(panel.min.x + 8.0, y), vec2(panel.width() - 16.0, 36.0));
    if let Some(next) = kit_level_slider(ui, crash_row, "Crashes", host.session().params.crashes_level, "details-Crashes") {
        host.edit(&mut |s| s.params.crashes_level = next);
    }
    y += 40.0;
    if host.session().params.character().style.groove == lg_players::character::Groove::Brush {
        let taps = host.session().params.brush_taps;
        if button(ui, Rect::from_min_size(pos2(panel.min.x + 8.0, y), vec2(120.0, 24.0)), if taps { "Brush Taps" } else { "Brush Sweep" }) {
            host.edit(&mut |s| s.params.brush_taps = !s.params.brush_taps);
        }
    }
}

fn manual(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let cell = 22.0;
    for (row, (name, _)) in MANUAL_ROWS.iter().enumerate() {
        let y = panel.min.y + 8.0 + row as f32 * (cell + 6.0);
        ui.painter().text(pos2(panel.min.x + 8.0, y + cell / 2.0), Align2::LEFT_CENTER, *name, look::regular(12.0), look::text());
        let muted = host.session().manual.muted[row];
        let mr = Rect::from_min_size(pos2(panel.min.x + 90.0, y), vec2(28.0, cell));
        if button(ui, mr, if muted { "M" } else { "·" }) {
            host.edit(&mut |s| s.manual.muted[row] = !s.manual.muted[row]);
        }
        for step in 0..16 {
            let r = Rect::from_min_size(pos2(panel.min.x + 128.0 + step as f32 * (cell + 3.0), y), vec2(cell, cell));
            let on = host.session().manual.steps[row][step];
            let resp = ui.interact(r, ui.id().with(("step", row, step)), Sense::click());
            ui.painter().rect_filled(r, 3.0, if on { YELLOW } else { look::pick(0x3a3a3a, 0xd0d0d4) });
            if resp.clicked() {
                host.edit(&mut |s| s.manual.steps[row][step] = !s.manual.steps[row][step]);
            }
        }
    }
}

fn drummer_matches(c: &lg_players::character::Character, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    c.name.to_ascii_lowercase().contains(&q) || c.personality.to_ascii_lowercase().contains(&q) || c.genre.name().to_ascii_lowercase().contains(&q)
}

fn character_browser(ui: &mut egui::Ui, body: Rect, host: &mut dyn DrummerHost, drummer_query: &mut String, kit_query: &mut String, groove_query: &mut String) {
    ui.painter().rect_filled(body, 0.0, look::pane_bg());
    let gap = 12.0;
    let col_w = (body.width() - gap * 4.0) / 3.0;
    let left = Rect::from_min_size(pos2(body.min.x + gap, body.min.y + 8.0), vec2(col_w, body.height() - 16.0));
    let mid = Rect::from_min_size(pos2(left.max.x + gap, left.min.y), vec2(col_w, left.height()));
    let right = Rect::from_min_size(pos2(mid.max.x + gap, left.min.y), vec2(col_w, left.height()));

    ui.painter().text(pos2(left.min.x, left.min.y + 8.0), Align2::LEFT_CENTER, "Drummer", look::semibold(12.0), look::text_dim());
    ui.painter().text(pos2(mid.min.x, mid.min.y + 8.0), Align2::LEFT_CENTER, "Kit", look::semibold(12.0), look::text_dim());
    ui.painter().text(pos2(right.min.x, right.min.y + 8.0), Align2::LEFT_CENTER, "Grooves", look::semibold(12.0), look::text_dim());

    let drummer_id = ui.id().with("drummer-search");
    let kit_id = ui.id().with("kit-search");
    let groove_id = ui.id().with("groove-search");
    let opened = ui.data(|d| d.get_temp::<bool>(ui.id().with("browser-open")).unwrap_or(false));
    if !opened {
        ui.memory_mut(|m| m.request_focus(drummer_id));
    }
    ui.data_mut(|d| d.insert_temp(ui.id().with("browser-open"), true));

    let drummer_search = Rect::from_min_size(pos2(left.min.x, left.min.y + 22.0), vec2(left.width(), 24.0));
    let kit_search = Rect::from_min_size(pos2(mid.min.x, mid.min.y + 22.0), vec2(mid.width(), 24.0));
    let groove_search = Rect::from_min_size(pos2(right.min.x, right.min.y + 22.0), vec2(right.width(), 24.0));
    ui.put(drummer_search, egui::TextEdit::singleline(drummer_query).id(drummer_id).hint_text("Search drummers").desired_width(drummer_search.width()));
    ui.put(kit_search, egui::TextEdit::singleline(kit_query).id(kit_id).hint_text("Search kits").desired_width(kit_search.width()));
    ui.put(groove_search, egui::TextEdit::singleline(groove_query).id(groove_id).hint_text("Search grooves").desired_width(groove_search.width()));

    let drummer_list = Rect::from_min_max(pos2(left.min.x, drummer_search.max.y + 8.0), left.max);
    let kit_open = Rect::from_min_size(pos2(mid.min.x, kit_search.max.y + 6.0), vec2(mid.width(), 22.0));
    let kit_list = Rect::from_min_max(pos2(mid.min.x, kit_open.max.y + 8.0), mid.max);
    let groove_list = Rect::from_min_max(pos2(right.min.x, groove_search.max.y + 8.0), right.max);
    let open_label = egui::RichText::new("Open SoundFont").font(look::regular(13.0)).color(look::text());
    if ui.put(kit_open, egui::Button::new(open_label).fill(Color32::TRANSPARENT)).clicked() {
        if let Some(id) = host.open_soundfont() {
            host.edit(&mut |s| s.choose_kit(&id));
        }
    }

    let mut drummer_pick = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(drummer_list), |ui| {
        egui::ScrollArea::vertical().id_salt("drummer-list").auto_shrink([false, false]).show(ui, |ui| {
            let mut last = "";
            let q = drummer_query.as_str();
            for c in DRUMMERS {
                if !drummer_matches(&c, q) {
                    continue;
                }
                if q.trim().is_empty() {
                    let g = c.genre.name();
                    if g != last {
                        ui.label(egui::RichText::new(g).font(look::semibold(12.0)).color(look::text_dim()));
                        last = g;
                    }
                }
                let current = host.session().params.character().id == c.id;
                let label = format!("{}   {}   {}", c.personality, c.name, c.kit);
                let text = egui::RichText::new(label).font(look::regular(13.0)).color(if current { YELLOW } else { look::text() });
                if ui.add(egui::Button::new(text).fill(Color32::TRANSPARENT).min_size(vec2(ui.available_width(), 22.0))).clicked() {
                    drummer_pick = Some(c);
                }
            }
            if DRUMMERS.iter().all(|c| !drummer_matches(c, q)) {
                ui.label(egui::RichText::new("No drummers").font(look::regular(13.0)).color(look::text_dim()));
            }
        });
    });
    if let Some(c) = drummer_pick {
        host.edit(&mut |s| s.choose_character(&c));
    }

    let mut kit_pick = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(kit_list), |ui| {
        egui::ScrollArea::vertical().id_salt("kit-list").auto_shrink([false, false]).show(ui, |ui| {
            let mut last = String::new();
            let q = kit_query.as_str();
            let mut any = false;
            for kit in browser_kits() {
                if !browser_kit_matches(&kit, q) {
                    continue;
                }
                any = true;
                if kit.group != last {
                    ui.label(egui::RichText::new(&kit.group).font(look::semibold(12.0)).color(look::text_dim()));
                    last = kit.group.clone();
                }
                let current = host.session().browser_kit_is_current(&kit);
                let text = egui::RichText::new(&kit.name).font(look::regular(13.0)).color(if current { YELLOW } else { look::text() });
                if ui.add(egui::Button::new(text).fill(Color32::TRANSPARENT).min_size(vec2(ui.available_width(), 22.0))).clicked() {
                    kit_pick = Some(kit.id);
                }
            }
            if !any {
                ui.label(egui::RichText::new("No kits").font(look::regular(13.0)).color(look::text_dim()));
            }
        });
    });
    if let Some(id) = kit_pick {
        host.edit(&mut |s| s.choose_kit(&id));
    }

    let mut groove_pick = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(groove_list), |ui| {
        egui::ScrollArea::vertical().id_salt("groove-list").auto_shrink([false, false]).show(ui, |ui| {
            let mut last = "";
            let q = groove_query.as_str();
            let mut any = false;
            for groove in grooves::catalog() {
                if !grooves::matches(groove, q) {
                    continue;
                }
                any = true;
                if q.trim().is_empty() && groove.genre != last {
                    ui.label(egui::RichText::new(groove.genre).font(look::semibold(12.0)).color(look::text_dim()));
                    last = groove.genre;
                }
                let current = host.session().groove.as_deref() == Some(groove.id);
                let text = egui::RichText::new(groove.name.replace('_', " ")).font(look::regular(13.0)).color(if current { YELLOW } else { look::text() });
                if ui.add(egui::Button::new(text).fill(Color32::TRANSPARENT).min_size(vec2(ui.available_width(), 22.0))).clicked() {
                    groove_pick = Some(groove.id);
                }
            }
            if !any {
                ui.label(egui::RichText::new("No grooves").font(look::regular(13.0)).color(look::text_dim()));
            }
        });
    });
    if let Some(id) = groove_pick {
        host.edit(&mut |s| s.choose_groove(id));
    }
    let _ = Genre::Rock;
}

const XY_BALL: f32 = 7.0;

fn xy_travel(pad: Rect) -> Rect {
    pad.shrink(XY_BALL)
}

fn xy_ball_at(pad: Rect, complexity: f32, intensity: f32) -> egui::Pos2 {
    let travel = xy_travel(pad);
    let c = complexity.clamp(0.0, 1.0);
    let i = intensity.clamp(0.0, 1.0);
    pos2(travel.min.x + c * travel.width(), travel.max.y - i * travel.height())
}

fn xy_values(pad: Rect, pos: egui::Pos2) -> (f32, f32) {
    let travel = xy_travel(pad);
    let x = ((pos.x - travel.min.x) / travel.width()).clamp(0.0, 1.0);
    let y = (1.0 - (pos.y - travel.min.y) / travel.height()).clamp(0.0, 1.0);
    (x, y)
}

fn xy_pad(ui: &mut egui::Ui, pad: Rect, host: &mut dyn DrummerHost) {
    let resp = ui.interact(pad, ui.id().with("xy"), Sense::click_and_drag());
    ui.painter().rect_filled(pad, 6.0, look::pick(0x1c1c1c, 0xffffff));
    ui.painter().rect_stroke(pad, 6.0, Stroke::new(1.0, look::line()), egui::StrokeKind::Inside);
    ui.painter().text(pos2(pad.min.x + 8.0, pad.max.y - 10.0), Align2::LEFT_CENTER, "Simple", look::regular(11.0), look::text_dim());
    ui.painter().text(pos2(pad.max.x - 8.0, pad.max.y - 10.0), Align2::RIGHT_CENTER, "Complex", look::regular(11.0), look::text_dim());
    ui.painter().text(pos2(pad.center().x, pad.min.y + 10.0), Align2::CENTER_CENTER, "Loud", look::regular(11.0), look::text_dim());
    ui.painter().text(pos2(pad.center().x, pad.max.y - 24.0), Align2::CENTER_CENTER, "Soft", look::regular(11.0), look::text_dim());
    let at = xy_ball_at(pad, host.session().params.complexity, host.session().params.intensity);
    ui.painter().circle_filled(at, XY_BALL, YELLOW);
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let (x, y) = xy_values(pad, pos);
            host.edit(&mut |s| {
                s.params.complexity = x;
                s.params.intensity = y;
            });
        }
    }
}

fn knob_arc(p: &egui::Painter, c: egui::Pos2, rad: f32, a0: f32, a1: f32, w: f32, col: Color32) {
    let n = 32;
    let pts: Vec<egui::Pos2> = (0..=n)
        .map(|k| {
            let a = a0 + (a1 - a0) * k as f32 / n as f32;
            pos2(c.x + a.cos() * rad, c.y + a.sin() * rad)
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(w, col)));
}

fn knob(ui: &mut egui::Ui, r: Rect, name: &str, value: f32, origin: f32, set: &mut dyn FnMut(f32, &mut dyn DrummerHost), host: &mut dyn DrummerHost) {
    let resp = ui.interact(r, ui.id().with(name), Sense::click_and_drag());
    let c = pos2(r.center().x, r.min.y + 28.0);
    let start = std::f32::consts::PI * (0.5 + 1.0 / 6.0);
    let sweep = std::f32::consts::PI * 5.0 / 3.0;
    let frac = value.clamp(0.0, 1.0);
    let origin = origin.clamp(0.0, 1.0);
    let ring_r = 20.0;
    let p = ui.painter();
    knob_arc(p, c, ring_r, start, start + sweep, 4.0, Color32::from_gray(0x2a));
    let (a0, a1) = (start + sweep * origin.min(frac), start + sweep * origin.max(frac));
    if a1 > a0 + 0.01 {
        knob_arc(p, c, ring_r, a0, a1, 4.0, YELLOW);
    } else {
        let mid = (a0 + a1) * 0.5;
        knob_arc(p, c, ring_r, mid - 0.04, mid + 0.04, 4.0, YELLOW);
    }
    p.circle_filled(c, 16.0, Color32::from_gray(if resp.hovered() || resp.dragged() { 0x44 } else { 0x3a }));
    let ang = start + sweep * frac;
    let inner = pos2(c.x + ang.cos() * 8.0, c.y + ang.sin() * 8.0);
    let tip = pos2(c.x + ang.cos() * 14.0, c.y + ang.sin() * 14.0);
    p.line_segment([inner, tip], Stroke::new(2.0, YELLOW));
    p.text(pos2(r.center().x, r.max.y - 8.0), Align2::CENTER_CENTER, name, look::regular(11.0), look::text());
    if resp.dragged() {
        let v = (value - resp.drag_delta().y * 0.005).clamp(0.0, 1.0);
        set(v, host);
    }
}

fn kit_level_slider(ui: &mut egui::Ui, row: Rect, name: &str, level: KitLevel, id: &str) -> Option<KitLevel> {
    ui.painter().text(pos2(row.min.x + 8.0, row.min.y + 12.0), Align2::LEFT_CENTER, name, look::regular(13.0), look::text());
    let track = Rect::from_min_size(pos2(row.min.x + 150.0, row.min.y + 8.0), vec2((row.width() - 230.0).max(90.0), 8.0));
    let resp = ui.interact(track.expand(8.0), ui.id().with(("kit-level", id)), Sense::click_and_drag());
    ui.painter().rect_filled(track, 4.0, look::pick(0x3a3a3a, 0xd0d0d4));
    for (i, stop) in KitLevel::ALL.iter().enumerate() {
        let x = track.min.x + track.width() * (i as f32 / 3.0);
        ui.painter().circle_filled(pos2(x, track.center().y), 3.0, look::text_dim());
        ui.painter().text(pos2(x, row.max.y - 4.0), Align2::CENTER_BOTTOM, stop.name(), look::regular(10.0), look::text_dim());
    }
    let t = level as u8 as f32 / 3.0;
    ui.painter().circle_filled(pos2(track.min.x + t * track.width(), track.center().y), 7.0, YELLOW);
    ui.painter().text(pos2(row.max.x - 8.0, row.min.y + 12.0), Align2::RIGHT_CENTER, level.name(), look::regular(12.0), look::text());
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let x = resp.interact_pointer_pos().unwrap().x;
        let u = ((x - track.min.x) / track.width()).clamp(0.0, 1.0);
        let stop = (u * 3.0).round() as u8;
        let next = KitLevel::from_u8(stop);
        if next != level {
            return Some(next);
        }
    }
    None
}

fn slider(ui: &mut egui::Ui, panel: Rect, y: f32, name: &str, value: f32, lo: f32, hi: f32, host: &mut dyn DrummerHost, set: &mut dyn FnMut(&mut Session, f32)) {
    ui.painter().text(pos2(panel.min.x + 8.0, y + 10.0), Align2::LEFT_CENTER, name, look::regular(12.0), look::text());
    let track = Rect::from_min_size(pos2(panel.min.x + 150.0, y + 6.0), vec2(220.0, 8.0));
    let resp = ui.interact(track.expand(6.0), ui.id().with(name), Sense::click_and_drag());
    ui.painter().rect_filled(track, 4.0, look::pick(0x3a3a3a, 0xd0d0d4));
    let t = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
    ui.painter().circle_filled(pos2(track.min.x + t * track.width(), track.center().y), 7.0, YELLOW);
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let x = resp.interact_pointer_pos().unwrap().x;
        let v = lo + ((x - track.min.x) / track.width()).clamp(0.0, 1.0) * (hi - lo);
        host.edit(&mut |s| set(s, v));
    }
}

fn choice(ui: &mut egui::Ui, panel: Rect, y: f32, name: &str, names: &[&str], current: u8, host: &mut dyn DrummerHost, set: &mut dyn FnMut(&mut Session, u8)) {
    ui.painter().text(pos2(panel.min.x + 8.0, y + 12.0), Align2::LEFT_CENTER, name, look::regular(12.0), look::text());
    let mut pick = None;
    let r = Rect::from_min_size(pos2(panel.min.x + 150.0, y), vec2(180.0, 24.0));
    let shown = names.get(current as usize).copied().unwrap_or(names[0]);
    egui::ComboBox::from_id_salt(name).selected_text(shown).width(180.0).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)), |ui| {
        for (i, n) in names.iter().enumerate() {
            if ui.selectable_label(current as usize == i, *n).clicked() {
                pick = Some(i as u8);
            }
        }
    });
    if let Some(v) = pick {
        host.edit(&mut |s| set(s, v));
    }
}

fn button(ui: &mut egui::Ui, r: Rect, label: &str) -> bool {
    let resp = ui.interact(r, ui.id().with(label).with(r.min.x.to_bits()), Sense::click());
    ui.painter().rect_filled(r, 4.0, if resp.hovered() { look::pick(0x3c3c3e, 0xd8d8dc) } else { look::group_bg() });
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, look::regular(12.0), look::text());
    resp.clicked()
}

fn icon_button(ui: &mut egui::Ui, r: Rect, icon: &str) -> bool {
    let resp = ui.interact(r, ui.id().with(icon).with(r.min.x.to_bits()), Sense::click());
    ui.painter().rect_filled(r, 4.0, look::group_bg());
    glyphs::paint(ui.painter(), r, icon, 14.0, look::text());
    resp.clicked()
}

// Keep FontId in scope so a missing import is obvious if the panel grows.
#[allow(dead_code)]
fn _font() -> FontId {
    look::regular(12.0)
}

#[cfg(test)]
mod designer_slider_tests {
    use super::*;
    use crate::session::Session;

    struct TestHost {
        session: Session,
    }

    impl DrummerHost for TestHost {
        fn session(&mut self) -> &mut Session {
            &mut self.session
        }
        fn edit(&mut self, f: &mut dyn FnMut(&mut Session)) {
            f(&mut self.session);
        }
        fn regenerate(&mut self) {}
        fn undo(&mut self) {}
        fn set_preview(&mut self, _on: bool) {}
        fn preview(&self) -> bool {
            false
        }
        fn drag_phrase(&mut self) {}
        fn open_soundfont(&mut self) -> Option<String> {
            None
        }
        fn recent_hits(&mut self) -> Vec<(u8, u8, f32)> {
            Vec::new()
        }
        fn play_note(&mut self, _pitch: u8, _vel: u8) {}
    }

    fn frame(ctx: &egui::Context, host: &mut TestHost, events: Vec<egui::Event>) {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(W, H))),
            events,
            ..Default::default()
        };
        input.focused = true;
        let mut out = ctx.run_ui(input, |ui| {
            let mut picking = false;
            let mut drummer_query = String::new();
            let mut kit_query = String::new();
            let mut groove_query = String::new();
            show(ui, host, &mut picking, &mut drummer_query, &mut kit_query, &mut groove_query);
        });
        out.textures_delta.clear();
    }

    fn click(ctx: &egui::Context, host: &mut TestHost, pos: egui::Pos2) {
        frame(ctx, host, vec![egui::Event::PointerMoved(pos)]);
        frame(
            ctx,
            host,
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }],
        );
        frame(
            ctx,
            host,
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
        );
    }

    fn designer_layout() -> (Rect, Rect) {
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(W, H));
        let body = Rect::from_min_max(pos2(area.min.x, TITLE_H + BAR_H + RULER_H + REGION_H + 8.0), area.max);
        let panel = Rect::from_min_max(pos2(body.min.x + 8.0, body.min.y + 32.0), pos2(body.max.x - 8.0, body.max.y - 8.0));
        let left = Rect::from_min_max(panel.min, pos2(panel.min.x + 500.0, panel.max.y));
        let right = Rect::from_min_max(pos2(left.max.x + 12.0, panel.min.y), panel.max);
        (panel, right)
    }

    fn slider_pos(right: Rect, y: f32) -> egui::Pos2 {
        slider_pos_at(right, y, 0.85)
    }

    fn slider_pos_at(right: Rect, y: f32, t: f32) -> egui::Pos2 {
        let track_x = right.min.x + 110.0;
        let track_w = (right.width() - 150.0).max(80.0);
        pos2(track_x + track_w * t, y + 10.0)
    }

    fn open_designer(ctx: &egui::Context, host: &mut TestHost) {
        frame(ctx, host, Vec::new());
        frame(ctx, host, Vec::new());
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(W, H));
        let body_y = TITLE_H + BAR_H + RULER_H + REGION_H + 8.0;
        let mut tab_x = area.min.x + 12.0;
        for name in ["Main", "Mixer", "Details", "Manual", "Match"] {
            tab_x += if name == "Designer" { 84.0 } else { 72.0 } + 6.0;
        }
        click(ctx, host, pos2(tab_x + 42.0, body_y + 12.0));
        frame(ctx, host, Vec::new());
    }

    #[test]
    fn designer_sliders_update_the_session() {
        let ctx = egui::Context::default();
        look::apply_style(&ctx, true);
        let mut host = TestHost { session: Session::default() };
        host.session.choose_kit("dmd:0");
        open_designer(&ctx, &mut host);
        let (_, right) = designer_layout();

        let kit_y = right.min.y + 88.0 + 28.0;
        click(&ctx, &mut host, slider_pos(right, kit_y));
        assert!((host.session.dmd.volume - 0.0).abs() > 1.0, "Volume {}", host.session.dmd.volume);
        click(&ctx, &mut host, slider_pos(right, kit_y + 26.0));
        assert!((host.session.dmd.room - 0.15).abs() > 0.05, "Room {}", host.session.dmd.room);
        click(&ctx, &mut host, slider_pos(right, kit_y + 52.0));
        assert!((host.session.dmd.punch - 0.3).abs() > 0.05, "Punch {}", host.session.dmd.punch);
        click(&ctx, &mut host, slider_pos(right, kit_y + 78.0));
        assert!(host.session.dmd.hat_tone.abs() > 0.05, "Hi-Hat Tone {}", host.session.dmd.hat_tone);
        click(&ctx, &mut host, slider_pos(right, kit_y + 104.0));
        assert!((host.session.dmd.wires - 1.0).abs() > 0.05, "Snare Wires {}", host.session.dmd.wires);
        click(&ctx, &mut host, slider_pos(right, kit_y + 130.0));
        assert!((host.session.dmd.width - 0.6).abs() > 0.05, "Stereo Width {}", host.session.dmd.width);

        click(&ctx, &mut host, pos2(right.min.x + 8.0 + 92.0 + 43.0, right.min.y + 28.0 + 11.0));
        let pad_y = right.min.y + 88.0;
        let before_tune = host.session.dmd.pads[0].tune;
        click(&ctx, &mut host, slider_pos(right, pad_y));
        assert!((host.session.dmd.pads[0].tune - before_tune).abs() > 1.0, "Pad Tune {}", host.session.dmd.pads[0].tune);
        click(&ctx, &mut host, slider_pos(right, pad_y + 26.0));
        assert!(host.session.dmd.pads[0].level.abs() > 1.0, "Level {}", host.session.dmd.pads[0].level);
        click(&ctx, &mut host, slider_pos(right, pad_y + 52.0));
        assert!(host.session.dmd.pads[0].pan.abs() > 0.05, "Pan {}", host.session.dmd.pads[0].pan);
        click(&ctx, &mut host, slider_pos(right, pad_y + 78.0));
        assert!((host.session.dmd.pads[0].decay - 1.0).abs() > 0.05, "Decay {}", host.session.dmd.pads[0].decay);
        click(&ctx, &mut host, slider_pos(right, pad_y + 104.0));
        let choke = host.session.dmd.pads[0].choke;
        assert!(choke >= 5, "Exclusive {choke}");

        click(&ctx, &mut host, pos2(right.min.x + 8.0 + 184.0 + 43.0, right.min.y + 28.0 + 11.0));
        let synth_y = right.min.y + 88.0 + 28.0;
        let before_src = host.session.dmd.pads[0].src;
        click(&ctx, &mut host, slider_pos(right, synth_y));
        assert!(host.session.dmd.pads[0].src != before_src, "Sound {}", host.session.dmd.pads[0].src);
        let before_synth_tune = host.session.dmd.pads[0].tune;
        click(&ctx, &mut host, slider_pos_at(right, synth_y + 26.0, 0.2));
        assert!((host.session.dmd.pads[0].tune - before_synth_tune).abs() > 1.0, "Drum Synth Tune {}", host.session.dmd.pads[0].tune);
        click(&ctx, &mut host, slider_pos_at(right, synth_y + 52.0, 0.2));
        assert!((host.session.dmd.pads[0].decay - 1.0).abs() > 0.05, "Drum Synth Decay {}", host.session.dmd.pads[0].decay);
    }

    fn panel_rect() -> Rect {
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(W, H));
        let body = Rect::from_min_max(pos2(area.min.x, TITLE_H + BAR_H + RULER_H + REGION_H + 8.0), area.max);
        Rect::from_min_max(pos2(body.min.x + 8.0, body.min.y + 32.0), pos2(body.max.x - 8.0, body.max.y - 8.0))
    }

    fn kit_level_stop(row: Rect, stop: u8) -> egui::Pos2 {
        let track_x = row.min.x + 150.0;
        let track_w = (row.width() - 230.0).max(90.0);
        pos2(track_x + track_w * (stop as f32 / 3.0), row.min.y + 12.0)
    }

    fn click_tab(ctx: &egui::Context, host: &mut TestHost, name: &str) {
        frame(ctx, host, Vec::new());
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(W, H));
        let body_y = TITLE_H + BAR_H + RULER_H + REGION_H + 8.0;
        let mut tab_x = area.min.x + 12.0;
        for tab in ["Main", "Mixer", "Details", "Manual", "Match", "Designer"] {
            let w = if tab == "Designer" { 84.0 } else { 72.0 };
            if tab == name {
                click(ctx, host, pos2(tab_x + w * 0.5, body_y + 12.0));
                frame(ctx, host, Vec::new());
                return;
            }
            tab_x += w + 6.0;
        }
    }

    #[test]
    fn kit_level_sliders_update_the_session() {
        let ctx = egui::Context::default();
        look::apply_style(&ctx, true);
        let mut host = TestHost { session: Session::default() };
        frame(&ctx, &mut host, Vec::new());
        frame(&ctx, &mut host, Vec::new());

        let panel = panel_rect();
        let pad_bottom = panel.min.y + 8.0 + 220.0;
        let pads_top = panel.min.y + 16.0 + 84.0 + 8.0;
        let rows_h = 3.0 * 40.0 + 8.0;
        let pads_bottom = pads_top + (panel.max.y - rows_h - pads_top).max(40.0);
        let rows_top = pad_bottom.max(pads_bottom) + 8.0;
        let main_row = |i: usize| Rect::from_min_size(pos2(panel.min.x + 8.0, rows_top + i as f32 * 40.0), vec2(panel.width() - 16.0, 36.0));

        click(&ctx, &mut host, kit_level_stop(main_row(0), 1));
        assert_eq!(host.session.params.kick_snare.level, KitLevel::Low, "Main Kick & Snare");
        click(&ctx, &mut host, kit_level_stop(main_row(1), 0));
        assert_eq!(host.session.params.cymbals.level, KitLevel::Off, "Main Hi-Hat / Cymbal");
        click(&ctx, &mut host, kit_level_stop(main_row(2), 3));
        assert_eq!(host.session.params.percussion.level, KitLevel::High, "Main Percussion");
        click(&ctx, &mut host, kit_level_stop(main_row(0), 2));
        assert_eq!(host.session.params.kick_snare.level, KitLevel::Medium, "Main Kick Medium");

        click_tab(&ctx, &mut host, "Match");
        let right = Rect::from_min_max(pos2(panel.min.x + 520.0 + 12.0, panel.min.y), panel.max);
        let match_row = |i: usize| Rect::from_min_size(pos2(right.min.x + 8.0, right.min.y + 220.0 + i as f32 * 40.0), vec2(right.width() - 16.0, 36.0));
        click(&ctx, &mut host, kit_level_stop(match_row(0), 0));
        assert_eq!(host.session.params.kick_snare.level, KitLevel::Off, "Match Kick & Snare");
        click(&ctx, &mut host, kit_level_stop(match_row(1), 2));
        assert_eq!(host.session.params.cymbals.level, KitLevel::Medium, "Match Hi-Hat / Cymbal");
        click(&ctx, &mut host, kit_level_stop(match_row(2), 1));
        assert_eq!(host.session.params.percussion.level, KitLevel::Low, "Match Percussion");

        click_tab(&ctx, &mut host, "Details");
        let mut y = panel.min.y + 8.0;
        y += 36.0 + 36.0 + 44.0 + 36.0 + 32.0 + 32.0 + 36.0;
        let toms = Rect::from_min_size(pos2(panel.min.x + 8.0, y), vec2(panel.width() - 16.0, 36.0));
        click(&ctx, &mut host, kit_level_stop(toms, 0));
        assert_eq!(host.session.params.toms_level, KitLevel::Off, "Details Toms");
        let crashes = Rect::from_min_size(pos2(panel.min.x + 8.0, y + 40.0), vec2(panel.width() - 16.0, 36.0));
        click(&ctx, &mut host, kit_level_stop(crashes, 1));
        assert_eq!(host.session.params.crashes_level, KitLevel::Low, "Details Crashes");
        click(&ctx, &mut host, kit_level_stop(toms, 3));
        assert_eq!(host.session.params.toms_level, KitLevel::High, "Details Toms High");
    }

    #[test]
    fn mixer_mute_updates_the_session() {
        let ctx = egui::Context::default();
        look::apply_style(&ctx, true);
        let mut host = TestHost { session: Session::default() };
        click_tab(&ctx, &mut host, "Mixer");
        frame(&ctx, &mut host, Vec::new());
        let panel = panel_rect();
        let strip_w = ((panel.width() - 58.0 - 4.0) / CHANNEL_COUNT as f32).max(48.0);
        let kick = Rect::from_min_size(panel.min, vec2(strip_w - 2.0, panel.height()));
        click(&ctx, &mut host, pos2(kick.center().x, kick.min.y + 30.0));
        assert!(host.session.mixer.channels[0].mute, "Kick mute");
        assert!(!host.session.mixer.channels[1].mute, "Snare stays open");
    }

    #[test]
    fn xy_ball_stays_inside_the_pad() {
        let pad = Rect::from_min_size(pos2(8.0, 8.0), vec2(280.0, 220.0));
        let points = [
            (0.0, 0.0),
            (1.0, 0.0),
            (0.0, 1.0),
            (1.0, 1.0),
            (0.5, 0.0),
            (0.5, 1.0),
            (0.0, 0.5),
            (1.0, 0.5),
        ];
        for (complexity, intensity) in points {
            let at = xy_ball_at(pad, complexity, intensity);
            assert!(at.x - XY_BALL >= pad.min.x, "ball left of pad at {complexity},{intensity}");
            assert!(at.x + XY_BALL <= pad.max.x, "ball right of pad at {complexity},{intensity}");
            assert!(at.y - XY_BALL >= pad.min.y, "ball above pad at {complexity},{intensity}");
            assert!(at.y + XY_BALL <= pad.max.y, "ball below pad at {complexity},{intensity}");
            let (c, i) = xy_values(pad, at);
            assert!((c - complexity).abs() < 1e-5, "complexity {c} != {complexity}");
            assert!((i - intensity).abs() < 1e-5, "intensity {i} != {intensity}");
        }
        assert_eq!(xy_values(pad, pad.min), (0.0, 1.0));
        assert_eq!(xy_values(pad, pad.max), (1.0, 0.0));
        assert_eq!(xy_values(pad, pos2(pad.min.x, pad.max.y)), (0.0, 0.0));
        assert_eq!(xy_values(pad, pos2(pad.max.x, pad.min.y)), (1.0, 1.0));
    }
}
