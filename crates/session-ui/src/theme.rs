//! The base style of egui's own widgets: colours, spacing, and the fonts behind the interface's own
//! (look.rs puts Sfera and the icons before them). In Echoes Pro Studio this comes from its suite's
//! shared crate (kn-ui), which also has colour themes and theme files; Alchemist has one look, in a
//! dark and a light version.

use egui::{Color32, CornerRadius, FontFamily, Stroke, Visuals};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

pub fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn pick(dark: u32, light: u32) -> Color32 {
    rgb(if is_light() { light } else { dark })
}

/// The highlight colour, lifted in the dark look, where the blue is too deep to stand out.
pub fn accent() -> Color32 {
    let c = rgb(crate::look::STUDIO_BLUE);
    if is_light() {
        return c;
    }
    let lum = 0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b());
    let t = ((90.0 - lum) / 90.0 * 0.55).clamp(0.0, 0.5);
    let lift = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * t) as u8;
    Color32::from_rgb(lift(c.r()), lift(c.g()), lift(c.b()))
}

fn text() -> Color32 {
    pick(0xe8e8ea, 0x1d1d1f)
}

/// Sets the dark or light appearance and styles the widgets for it.
pub fn apply(ctx: &egui::Context, dark: bool) {
    LIGHT.store(!dark, Ordering::Relaxed);
    ctx.set_fonts(fonts());
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let panel = pick(0x232323, 0xe8e8e8);
    v.panel_fill = panel;
    v.window_fill = panel;
    v.extreme_bg_color = pick(0x1a1a1a, 0xffffff);
    v.faint_bg_color = pick(0x2c2c2e, 0xeeeeee);
    v.selection.bg_fill = accent();
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = accent();
    v.override_text_color = Some(text());
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(6);
    }
    let control = pick(0x3a3a3c, 0xffffff);
    v.widgets.inactive.weak_bg_fill = control;
    v.widgets.inactive.bg_fill = control;
    let hover = pick(0x48484a, 0xe4e4e6);
    v.widgets.hovered.weak_bg_fill = hover;
    v.widgets.hovered.bg_fill = hover;
    v.widgets.noninteractive.bg_fill = panel;
    v.widgets.noninteractive.weak_bg_fill = panel;
    if !dark {
        // light controls: white with a hairline border, like macOS
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, rgb(0xcccccc));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, text());
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, text());
    }
    v.widgets.active.weak_bg_fill = accent();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pick(0x3a3a3a, 0xd4d4d4));
    v.window_corner_radius = CornerRadius::same(10);
    // our own light / dark choice, not the system's: where the system reports a theme (Windows,
    // macOS), egui would otherwise switch to its default style for that one
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.scroll.fade.strength = 0.0;
        // sliders: blue track up to a round white knob (macOS)
        s.visuals.slider_trailing_fill = true;
        s.visuals.handle_shape = egui::style::HandleShape::Circle;
        // tooltips: the first after 1.6 s, the next button's soon after
        s.interaction.tooltip_delay = 1.6;
        s.interaction.tooltip_grace_time = 0.45;
    });
}

/// The fonts behind Sfera, for the characters it hasn't got: egui's own, the system's colour emoji,
/// and DejaVu Sans for symbols (bundled, so they draw on every system).
fn fonts() -> egui::FontDefinitions {
    static DEJAVU: &[u8] = include_bytes!("../data/DejaVuSans.ttf");
    let mut f = egui::FontDefinitions::default();
    let bold = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    f.families.insert(FontFamily::Name("bold".into()), bold);
    f.font_data.insert("DejaVuSans".into(), Arc::new(egui::FontData::from_static(DEJAVU)));
    let emoji = color_emoji();
    let has_emoji = emoji.is_some();
    if let Some(bytes) = emoji {
        f.font_data.insert("color-emoji".into(), Arc::new(egui::FontData::from_owned(bytes)));
    }
    for fam in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name("bold".into())] {
        let list = f.families.entry(fam).or_default();
        // after a text font (it has glyphs for digits, '#' and '*'), before the one-colour symbols
        if has_emoji {
            list.insert(1.min(list.len()), "color-emoji".into());
        }
        list.push("DejaVuSans".into());
    }
    f
}

fn color_emoji() -> Option<Vec<u8>> {
    let win = std::env::var("SystemRoot").or_else(|_| std::env::var("WINDIR")).unwrap_or_else(|_| "C:\\Windows".into());
    [
        "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf".to_string(),
        "/usr/share/fonts/noto/NotoColorEmoji.ttf".into(),
        "/usr/share/fonts/google-noto-emoji/NotoColorEmoji.ttf".into(),
        "/usr/share/fonts/noto-color-emoji/NotoColorEmoji.ttf".into(),
        "/usr/share/fonts/TTF/NotoColorEmoji.ttf".into(),
        format!("{win}\\Fonts\\seguiemj.ttf"),
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
}
