//! The look: the text fonts, the colours the controls are drawn in, and the style egui's own widgets
//! get (on top of theme.rs).

use crate::theme;
use egui::{Color32, FontFamily, FontId};

/// Logic's blue for lit buttons (Browser's link / view buttons, the Event List's filter buttons,
/// Catch): #0666AF on win-tracks-1 and ui-event-list.png (dark).
pub const STUDIO_BLUE: u32 = 0x0666af;

/// The interface's text fonts (Sfera: SF Pro's metric match).
pub static REGULAR: &[u8] = include_bytes!("../assets/fonts/sfera/Sfera-Regular.ttf");
pub static BOLD: &[u8] = include_bytes!("../assets/fonts/sfera/Sfera-Bold.ttf");
static SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/sfera/Sfera-Semibold.ttf");

/// The colours, the text and icon fonts, and the changes to egui's style.
pub fn apply_style(ctx: &egui::Context, dark: bool) {
    theme::apply(ctx, dark);
    add_fonts(ctx);
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    ctx.all_styles_mut(|s| {
        s.visuals.window_shadow = egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: Color32::from_black_alpha(if dark { 120 } else { 50 }) };
        s.visuals.popup_shadow = egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 36 }) };
        for (style, font) in s.text_styles.iter_mut() {
            if *style == egui::TextStyle::Body || *style == egui::TextStyle::Button {
                font.size = 13.0;
            }
        }
        s.spacing.scroll = egui::style::ScrollStyle::floating();
    });
}

/// Sfera first in the interface's families, and the icons (Phosphor + Tabler, MIT: glyphs.rs).
fn add_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let at = |family: FontFamily| InsertFontFamily { family, priority: FontPriority::Highest };
    static GEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let g = GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ctx.add_font(FontInsert::new(&format!("lg-sfera-{g}"), egui::FontData::from_static(REGULAR), vec![at(FontFamily::Proportional)]));
    ctx.add_font(FontInsert::new(&format!("lg-sfera-bold-{g}"), egui::FontData::from_static(BOLD), vec![at(FontFamily::Name("bold".into()))]));
    ctx.add_font(FontInsert::new(&format!("lg-sfera-semibold-{g}"), egui::FontData::from_static(SEMIBOLD), vec![at(FontFamily::Name("semibold".into()))]));
    crate::glyphs::add(ctx, g);
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn dark() -> bool {
    !theme::is_light()
}

/// The dark look's colour or the light one's.
pub fn pick(d: u32, l: u32) -> Color32 {
    theme::rgb(if dark() { d } else { l })
}

/// A group of control bar buttons (rounded capsule behind them).
pub fn group_bg() -> Color32 {
    pick(0x363636, 0xc8c8cc)
}
/// The LCD's black display.
pub fn lcd_bg() -> Color32 {
    pick(0x101010, 0x1a1a1c)
}
pub fn line() -> Color32 {
    pick(0x363636, 0xc4c4c8)
}
/// Text: Logic's labels are white at 85 % (#DCDCDC on its lists, #DEDEDE on panes).
pub fn text() -> Color32 {
    pick(0xdedede, 0x1d1d1f)
}
/// Secondary text: column headers, search placeholder, footers (#989898 measured).
pub fn text_dim() -> Color32 {
    pick(0x989898, 0x6e6e73)
}
pub fn accent() -> Color32 {
    theme::accent()
}
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub fn pane_bg() -> Color32 {
    pick(0x262626, 0xf2f2f4)
}
pub fn header_bg() -> Color32 {
    pick(0x2c2c2e, 0xe2e2e4)
}
