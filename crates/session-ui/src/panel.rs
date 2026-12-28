//! The Session Drummer window. The host stands in for regenerate, undo and preview.

use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, pos2, vec2};
use lg_players::character::{DRUMMERS, Genre};
use lg_players::drummer::{CYMBAL_CHOICES, PERC_CHOICES, SnareMode, TOM_CHOICES, TempoFeel};
use lg_players::presets;

use crate::glyphs;
use crate::look;
use crate::manual::MANUAL_ROWS;
use crate::session::{BARS_MAX, BARS_MIN, Follow, SECTIONS, Session};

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
    fn regenerate(&mut self);
    fn undo(&mut self);
    fn set_preview(&mut self, on: bool);
    fn preview(&self) -> bool;
    /// Write the current phrase as a MIDI file and start an OS file drag.
    fn drag_phrase(&mut self);
}

/// Draw the drummer. `picking` is the character browser, kept by the host across frames.
pub fn show(ui: &mut egui::Ui, host: &mut dyn DrummerHost, picking: &mut bool) {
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
    p.text(pos2(title.min.x + 40.0, title.center().y), Align2::LEFT_CENTER, "Session Drummer", look::semibold(15.0), look::text());

    let ch = host.session().params.character();
    let who = format!("{}  ·  {}  ·  {}", ch.personality, ch.name, ch.kit);
    let who_r = Rect::from_min_size(pos2(title.min.x + 180.0, title.min.y + 6.0), vec2(360.0, 25.0));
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

    // Preset, section, follow, phrase length.
    let preset = host.session().preset.clone().unwrap_or_else(|| "Default".into());
    let preset_r = Rect::from_min_size(pos2(bar.min.x + 12.0, bar.min.y + 8.0), vec2(120.0, 24.0));
    let mut preset_pick = None;
    egui::ComboBox::from_id_salt("preset").selected_text(&preset).width(120.0).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(preset_r)), |ui| {
        if ui.selectable_label(host_preset(host).is_none(), "Default").clicked() {
            preset_pick = Some(String::new());
        }
        for pset in presets::LIST {
            if ui.selectable_label(host_preset(host).as_deref() == Some(pset.name), pset.name).clicked() {
                preset_pick = Some(pset.name.to_string());
            }
        }
    });
    if let Some(name) = preset_pick {
        host.edit(&mut |s| {
            if name.is_empty() {
                let c = s.params.character();
                let seed = s.params.seed;
                s.params = lg_players::drummer::DrummerParams::for_character(c);
                s.params.seed = seed;
                s.preset = None;
            } else {
                s.apply_preset(&name);
            }
        });
    }

    let section = host.session().section_name();
    let mut section_pick = None;
    let sec_r = Rect::from_min_size(pos2(bar.min.x + 150.0, bar.min.y + 8.0), vec2(130.0, 24.0));
    egui::ComboBox::from_id_salt("section").selected_text(section).width(130.0).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(sec_r)), |ui| {
        for (name, kind) in SECTIONS {
            if ui.selectable_label(*kind == host.session().section, *name).clicked() {
                section_pick = Some(*kind);
            }
        }
    });
    if let Some(kind) = section_pick {
        host.edit(&mut |s| s.section = kind);
    }

    let follow = host.session().follow;
    let mut follow_pick = None;
    let fol_r = Rect::from_min_size(pos2(bar.min.x + 300.0, bar.min.y + 8.0), vec2(150.0, 24.0));
    egui::ComboBox::from_id_salt("follow").selected_text(format!("Follow {}", follow.name())).width(150.0).show_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(fol_r)), |ui| {
        for f in [Follow::Off, Follow::Rhythm, Follow::Chords] {
            if ui.selectable_label(follow == f, f.name()).clicked() {
                follow_pick = Some(f);
            }
        }
    });
    if let Some(f) = follow_pick {
        host.edit(&mut |s| s.follow = f);
    }

    let bars = host.session().bars;
    p.text(pos2(bar.min.x + 470.0, bar.center().y), Align2::LEFT_CENTER, format!("{bars} bars"), look::regular(13.0), look::text());
    let minus = Rect::from_min_size(pos2(bar.min.x + 540.0, bar.min.y + 8.0), vec2(24.0, 24.0));
    let plus = Rect::from_min_size(pos2(bar.min.x + 568.0, bar.min.y + 8.0), vec2(24.0, 24.0));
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
        character_browser(ui, body, host, picking);
        return;
    }

    // Tabs.
    let tab = ui.data(|d| d.get_temp::<usize>(ui.id().with("tab")).unwrap_or(0));
    let mut tab_now = tab;
    for (i, name) in ["Main", "Details", "Manual"].iter().enumerate() {
        let r = Rect::from_min_size(pos2(body.min.x + 12.0 + i as f32 * 78.0, body.min.y), vec2(72.0, 24.0));
        if button(ui, r, name) {
            tab_now = i;
        }
        if tab_now == i {
            p.rect_filled(Rect::from_min_size(pos2(r.min.x, r.max.y - 2.0), vec2(r.width(), 2.0)), 0.0, YELLOW);
        }
    }
    ui.data_mut(|d| d.insert_temp(ui.id().with("tab"), tab_now));

    let panel = Rect::from_min_max(pos2(body.min.x + 8.0, body.min.y + 32.0), pos2(body.max.x - 8.0, body.max.y - 8.0));
    match tab_now {
        1 => details(ui, panel, host),
        2 => manual(ui, panel, host),
        _ => main_tab(ui, panel, host),
    }
}

fn host_preset(host: &mut dyn DrummerHost) -> Option<String> {
    host.session().preset.clone()
}

fn main_tab(ui: &mut egui::Ui, panel: Rect, host: &mut dyn DrummerHost) {
    let pad = Rect::from_min_size(pos2(panel.min.x + 8.0, panel.min.y + 8.0), vec2(280.0, 220.0));
    xy_pad(ui, pad, host);
    let mut x = pad.max.x + 24.0;
    let y = panel.min.y + 16.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Fills", host.session().params.fills, &mut |v, host| host.edit(&mut |s| s.params.fills = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Swing", host.session().params.swing, &mut |v, host| host.edit(&mut |s| s.params.swing = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Feel", (host.session().params.feel + 1.0) * 0.5, &mut |v, host| host.edit(&mut |s| s.params.feel = v * 2.0 - 1.0), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Ghost", host.session().params.ghost_notes, &mut |v, host| host.edit(&mut |s| s.params.ghost_notes = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Humanize", host.session().params.humanize, &mut |v, host| host.edit(&mut |s| s.params.humanize = v), host);
    x += 80.0;
    knob(ui, Rect::from_min_size(pos2(x, y), vec2(64.0, 84.0)), "Hi-Hat", host.session().params.hihat, &mut |v, host| host.edit(&mut |s| s.params.hihat = v), host);

    // Kit sections.
    let rows = [
        ("Kick & Snare", 0usize),
        ("Hi-Hat / Cymbal", 1),
        ("Percussion", 2),
    ];
    for (i, (name, _)) in rows.iter().enumerate() {
        let r = Rect::from_min_size(pos2(panel.min.x + 8.0, pad.max.y + 16.0 + i as f32 * 32.0), vec2(panel.width() - 16.0, 28.0));
        let on = match i {
            0 => host.session().params.kick_snare.enabled,
            1 => host.session().params.cymbals.enabled,
            _ => host.session().params.percussion.enabled,
        };
        ui.painter().text(pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, *name, look::regular(13.0), look::text());
        let tog = Rect::from_min_size(pos2(r.max.x - 64.0, r.min.y + 2.0), vec2(56.0, 24.0));
        if button(ui, tog, if on { "On" } else { "Off" }) {
            host.edit(&mut |s| match i {
                0 => s.params.kick_snare.enabled = !s.params.kick_snare.enabled,
                1 => s.params.cymbals.enabled = !s.params.cymbals.enabled,
                _ => s.params.percussion.enabled = !s.params.percussion.enabled,
            });
        }
    }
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

    let toms = host.session().params.toms_on;
    let crashes = host.session().params.crashes_on;
    if button(ui, Rect::from_min_size(pos2(panel.min.x + 8.0, y), vec2(100.0, 24.0)), if toms { "Toms On" } else { "Toms Off" }) {
        host.edit(&mut |s| s.params.toms_on = !s.params.toms_on);
    }
    if button(ui, Rect::from_min_size(pos2(panel.min.x + 116.0, y), vec2(120.0, 24.0)), if crashes { "Crashes On" } else { "Crashes Off" }) {
        host.edit(&mut |s| s.params.crashes_on = !s.params.crashes_on);
    }
    if host.session().params.character().style.groove == lg_players::character::Groove::Brush {
        let taps = host.session().params.brush_taps;
        if button(ui, Rect::from_min_size(pos2(panel.min.x + 248.0, y), vec2(120.0, 24.0)), if taps { "Brush Taps" } else { "Brush Sweep" }) {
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

fn character_browser(ui: &mut egui::Ui, body: Rect, host: &mut dyn DrummerHost, picking: &mut bool) {
    ui.painter().rect_filled(body, 0.0, look::pane_bg());
    let mut y = body.min.y + 8.0;
    let mut last = "";
    for c in DRUMMERS {
        let g = c.genre.name();
        if g != last {
            ui.painter().text(pos2(body.min.x + 16.0, y + 8.0), Align2::LEFT_CENTER, g, look::semibold(12.0), look::text_dim());
            y += 22.0;
            last = g;
        }
        let r = Rect::from_min_size(pos2(body.min.x + 16.0, y), vec2(body.width() - 32.0, 22.0));
        let current = host.session().params.character().id == c.id;
        let label = format!("{}   {}   {}", c.personality, c.name, c.kit);
        if ui.interact(r, ui.id().with(c.id), Sense::click()).clicked() {
            host.edit(&mut |s| s.choose_character(&c));
            *picking = false;
        }
        ui.painter().text(pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, label, look::regular(13.0), if current { YELLOW } else { look::text() });
        y += 22.0;
        if y > body.max.y - 8.0 {
            break;
        }
    }
    let _ = Genre::Rock;
}

fn xy_pad(ui: &mut egui::Ui, pad: Rect, host: &mut dyn DrummerHost) {
    let resp = ui.interact(pad, ui.id().with("xy"), Sense::click_and_drag());
    ui.painter().rect_filled(pad, 6.0, look::pick(0x1c1c1c, 0xffffff));
    ui.painter().rect_stroke(pad, 6.0, Stroke::new(1.0, look::line()), egui::StrokeKind::Inside);
    ui.painter().text(pos2(pad.min.x + 8.0, pad.max.y - 10.0), Align2::LEFT_CENTER, "Simple", look::regular(11.0), look::text_dim());
    ui.painter().text(pos2(pad.max.x - 8.0, pad.max.y - 10.0), Align2::RIGHT_CENTER, "Complex", look::regular(11.0), look::text_dim());
    ui.painter().text(pos2(pad.center().x, pad.min.y + 10.0), Align2::CENTER_CENTER, "Loud", look::regular(11.0), look::text_dim());
    ui.painter().text(pos2(pad.center().x, pad.max.y - 24.0), Align2::CENTER_CENTER, "Soft", look::regular(11.0), look::text_dim());
    let c = host.session().params.complexity.clamp(0.0, 1.0);
    let i = host.session().params.intensity.clamp(0.0, 1.0);
    let at = pos2(pad.min.x + c * pad.width(), pad.max.y - i * pad.height());
    ui.painter().circle_filled(at, 7.0, YELLOW);
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let x = ((pos.x - pad.min.x) / pad.width()).clamp(0.0, 1.0);
            let y = (1.0 - (pos.y - pad.min.y) / pad.height()).clamp(0.0, 1.0);
            host.edit(&mut |s| {
                s.params.complexity = x;
                s.params.intensity = y;
            });
        }
    }
}

fn knob(ui: &mut egui::Ui, r: Rect, name: &str, value: f32, set: &mut dyn FnMut(f32, &mut dyn DrummerHost), host: &mut dyn DrummerHost) {
    let resp = ui.interact(r, ui.id().with(name), Sense::click_and_drag());
    let c = pos2(r.center().x, r.min.y + 28.0);
    ui.painter().circle_stroke(c, 18.0, Stroke::new(2.0, look::line()));
    let ang = -std::f32::consts::FRAC_PI_2 * 0.2 + value.clamp(0.0, 1.0) * std::f32::consts::PI * 1.4;
    let tip = pos2(c.x + ang.cos() * 14.0, c.y + ang.sin() * 14.0);
    ui.painter().line_segment([c, tip], Stroke::new(2.0, YELLOW));
    ui.painter().text(pos2(r.center().x, r.max.y - 8.0), Align2::CENTER_CENTER, name, look::regular(11.0), look::text());
    if resp.dragged() {
        let v = (value - resp.drag_delta().y * 0.005).clamp(0.0, 1.0);
        set(v, host);
    }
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
