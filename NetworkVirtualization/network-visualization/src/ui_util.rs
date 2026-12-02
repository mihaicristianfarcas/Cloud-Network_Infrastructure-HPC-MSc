use std::collections::VecDeque;
use std::f32::consts::PI;

use eframe::egui::{self, Align, Align2, Color32, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, pos2, vec2};

use crate::theme::{ACCENT, BG, BORDER, HOVER, MUTED, RAISED, TEXT};

pub const GREEN: Color32 = Color32::from_rgb(168, 224, 182);
pub const YELLOW: Color32 = Color32::from_rgb(246, 222, 160);
pub const RED: Color32 = Color32::from_rgb(244, 172, 168);

pub const HISTORY_SECONDS: usize = 60;

const PALETTE: [Color32; 10] = [
    Color32::from_rgb(209, 223, 246),
    Color32::from_rgb(244, 172, 168),
    Color32::from_rgb(168, 224, 182),
    Color32::from_rgb(214, 190, 244),
    Color32::from_rgb(246, 222, 160),
    Color32::from_rgb(166, 222, 222),
    Color32::from_rgb(246, 196, 160),
    Color32::from_rgb(240, 180, 214),
    Color32::from_rgb(196, 206, 218),
    Color32::from_rgb(210, 232, 168),
];

pub fn network_color(index: usize) -> Color32 {
    PALETTE[index % PALETTE.len()]
}

pub fn signal_color(dbm: i8) -> Color32 {
    if dbm >= -60 {
        GREEN
    } else if dbm >= -75 {
        YELLOW
    } else {
        RED
    }
}

pub fn signal_level(dbm: i8) -> u8 {
    if dbm >= -60 {
        3
    } else if dbm >= -75 {
        2
    } else {
        1
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Wifi,
    List,
    Pulse,
    Play,
    Stop,
    Pause,
    Clear,
}

pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.height() / 2.0;
    let at = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);
    let stroke = Stroke::new(1.6, color);
    match icon {
        Icon::Wifi => {
            let base = at(0.0, 0.75);
            painter.circle_filled(base, 1.6, color);
            for radius in [0.6, 1.15, 1.7] {
                let points: Vec<Pos2> = (0..=12)
                    .map(|k| {
                        let angle = -0.75 * PI + 0.5 * PI * k as f32 / 12.0;
                        pos2(base.x + radius * s * angle.cos(), base.y + radius * s * angle.sin())
                    })
                    .collect();
                painter.add(Shape::line(points, stroke));
            }
        }
        Icon::List => {
            for y in [-0.6, 0.0, 0.6] {
                painter.line_segment([at(-0.8, y), at(0.8, y)], stroke);
            }
        }
        Icon::Pulse => {
            let points = [(-0.9, 0.0), (-0.45, 0.0), (-0.2, -0.75), (0.15, 0.75), (0.4, 0.0), (0.9, 0.0)];
            painter.add(Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), stroke));
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![at(-0.5, -0.7), at(0.7, 0.0), at(-0.5, 0.7)], color, Stroke::NONE));
        }
        Icon::Stop => {
            painter.rect_filled(Rect::from_center_size(c, vec2(1.2 * s, 1.2 * s)), 2.0, color);
        }
        Icon::Pause => {
            for x in [-0.35, 0.35] {
                painter.rect_filled(Rect::from_center_size(at(x, 0.0), vec2(0.35 * s, 1.4 * s)), 1.0, color);
            }
        }
        Icon::Clear => {
            painter.line_segment([at(-0.55, -0.55), at(0.55, 0.55)], stroke);
            painter.line_segment([at(-0.55, 0.55), at(0.55, -0.55)], stroke);
        }
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let blend = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(blend(a.r(), b.r()), blend(a.g(), b.g()), blend(a.b(), b.b()))
}

pub fn tab(ui: &mut egui::Ui, selected: bool, icon: Icon, label: &str) -> egui::Response {
    let color = if selected { TEXT } else { MUTED };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(14.0), color);
    let size = vec2(22.0 + galley.size().x, galley.size().y.max(16.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    paint_icon(painter, Rect::from_center_size(pos2(rect.left() + 7.0, rect.center().y), vec2(14.0, 14.0)), icon, color);
    painter.galley(pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0), galley, color);
    if selected {
        painter.hline(rect.x_range(), rect.bottom() + 6.0, Stroke::new(2.0, ACCENT));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str, fill: Option<Color32>) -> egui::Response {
    let text_color = if fill.is_some() { BG } else { TEXT };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.5), text_color);
    let size = vec2(12.0 + 12.0 + 7.0 + galley.size().x + 14.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let background = match (fill, response.hovered()) {
        (Some(f), true) => mix(f, Color32::WHITE, 0.25),
        (Some(f), false) => f,
        (None, true) => HOVER,
        (None, false) => RAISED,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, background);
    paint_icon(painter, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(12.0, 12.0)), icon, text_color);
    painter.galley(pos2(rect.left() + 31.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn header(ui: &mut egui::Ui, title: &str, detail: &str, controls: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).heading().color(TEXT));
        ui.label(RichText::new(detail).color(MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), controls);
    });
}

pub fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(MUTED));
}

pub fn chip(ui: &mut egui::Ui, value: &mut bool, label: &str) {
    if ui.selectable_label(*value, label).clicked() {
        *value = !*value;
    }
}

pub fn column_header(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(MUTED));
}

pub fn color_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

pub fn wifi_icon(ui: &mut egui::Ui, dbm: i8) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 12.0), Sense::hover());
    let painter = ui.painter();
    let color = signal_color(dbm);
    let lit = signal_level(dbm);
    let base = pos2(rect.center().x, rect.bottom() - 1.0);
    painter.circle_filled(base, 1.3, color);
    for arc in 1..=3u8 {
        let radius = 3.4 * arc as f32;
        let points: Vec<Pos2> = (0..=10)
            .map(|k| {
                let angle = -0.75 * PI + 0.5 * PI * k as f32 / 10.0;
                pos2(base.x + radius * angle.cos(), base.y + radius * angle.sin())
            })
            .collect();
        painter.add(Shape::line(points, Stroke::new(1.4, if arc <= lit { color } else { BORDER })));
    }
}

pub fn ago(seconds: u64) -> String {
    if seconds < 2 { "now".into() } else { format!("{seconds} s ago") }
}

pub fn format_bps(bps: f64) -> String {
    if bps >= 1e9 {
        format!("{:.2} Gb/s", bps / 1e9)
    } else if bps >= 1e6 {
        format!("{:.2} Mb/s", bps / 1e6)
    } else if bps >= 1e3 {
        format!("{:.1} kb/s", bps / 1e3)
    } else {
        format!("{bps:.0} b/s")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.2} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.1} kB", b / 1e3)
    } else {
        format!("{bytes} B")
    }
}

fn series_points(values: &VecDeque<f64>, plot: Rect, max: f64) -> Vec<Pos2> {
    let step = plot.width() / (HISTORY_SECONDS - 1) as f32;
    let count = values.len();
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = plot.right() - (count - 1 - i) as f32 * step;
            let y = plot.bottom() - (*v / max) as f32 * plot.height();
            pos2(x, y)
        })
        .collect()
}

pub fn sparkline(ui: &mut egui::Ui, values: &VecDeque<f64>, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(90.0, 16.0), Sense::hover());
    let painter = ui.painter();
    painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
    let max = values.iter().cloned().fold(0.0, f64::max);
    if max <= 0.0 || values.len() < 2 {
        return;
    }
    painter.line(series_points(values, rect.shrink(1.0), max * 1.1), Stroke::new(1.5, color));
}

pub fn rate_chart(ui: &mut egui::Ui, values: &VecDeque<f64>, height: f32, color: Color32) {
    let (response, painter) = ui.allocate_painter(vec2(ui.available_width(), height), Sense::hover());
    let full = response.rect;
    let plot = Rect::from_min_max(full.min + vec2(70.0, 6.0), full.max - vec2(4.0, 18.0));
    let max = values.iter().cloned().fold(0.0, f64::max).max(8_000.0) * 1.15;
    let grid = Stroke::new(1.0, BORDER);
    for i in 0..=2 {
        let fraction = i as f32 / 2.0;
        let y = plot.bottom() - fraction * plot.height();
        painter.hline(plot.x_range(), y, grid);
        painter.text(pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, format_bps(max * fraction as f64), FontId::proportional(11.0), MUTED);
    }
    for (label, fraction) in [("60 s ago", 0.0), ("now", 1.0)] {
        let x = plot.left() + fraction * plot.width();
        let anchor = if fraction == 0.0 { Align2::LEFT_TOP } else { Align2::RIGHT_TOP };
        painter.text(pos2(x, plot.bottom() + 4.0), anchor, label, FontId::proportional(11.0), MUTED);
    }
    if values.len() >= 2 {
        let points = series_points(values, plot, max);
        let [r, g, b, _] = color.to_array();
        let fill = Color32::from_rgba_unmultiplied(r, g, b, 28);
        for pair in points.windows(2) {
            let quad = vec![pair[0], pair[1], pos2(pair[1].x, plot.bottom()), pos2(pair[0].x, plot.bottom())];
            painter.add(Shape::convex_polygon(quad, fill, Stroke::NONE));
        }
        painter.line(points, Stroke::new(2.0, color));
    }
}
