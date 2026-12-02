use eframe::egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontFamily, FontId, Stroke, TextStyle, Visuals, vec2};

pub const BG: Color32 = Color32::from_rgb(17, 18, 21);
pub const SURFACE: Color32 = Color32::from_rgb(23, 25, 29);
pub const RAISED: Color32 = Color32::from_rgb(33, 36, 41);
pub const HOVER: Color32 = Color32::from_rgb(43, 47, 54);
pub const BORDER: Color32 = Color32::from_rgb(36, 39, 45);
pub const TEXT: Color32 = Color32::from_rgb(226, 228, 232);
pub const MUTED: Color32 = Color32::from_rgb(125, 131, 141);
pub const ACCENT: Color32 = Color32::from_rgb(209, 223, 246);

fn load_font(ctx: &egui::Context, name: &str, path: &str, family: FontFamily) {
    if let Ok(bytes) = std::fs::read(path) {
        ctx.add_font(FontInsert::new(
            name,
            FontData::from_owned(bytes),
            vec![InsertFontFamily { family, priority: FontPriority::Highest }],
        ));
    }
}

pub fn apply(ctx: &egui::Context) {
    load_font(ctx, "SF Pro", "/System/Library/Fonts/SFNS.ttf", FontFamily::Proportional);
    load_font(ctx, "SF Mono", "/System/Library/Fonts/SFNSMono.ttf", FontFamily::Monospace);

    ctx.global_style_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(17.0)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();

        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.slider_width = 140.0;

        let mut v = Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.extreme_bg_color = SURFACE;
        v.faint_bg_color = SURFACE;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.weak_text_color = Some(MUTED);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = Color32::from_rgb(44, 50, 62);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.collapsing_header_frame = false;

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = BG;
        w.noninteractive.weak_bg_fill = BG;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        for (state, fill) in [(&mut w.inactive, RAISED), (&mut w.hovered, HOVER), (&mut w.active, HOVER), (&mut w.open, RAISED)] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, TEXT);
            state.expansion = 0.0;
        }
        for state in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            state.corner_radius = CornerRadius::same(6);
        }
        style.visuals = v;
    });
}
