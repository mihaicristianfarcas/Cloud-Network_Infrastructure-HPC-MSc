use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, pos2, vec2};
use egui_extras::{Column, TableBuilder};

use crate::bytes::fmt_mac;
use crate::capture::CapturedPacket;
use crate::ieee80211::{self, SUBTYPE_BEACON, SUBTYPE_PROBE_RESPONSE, TYPE_MANAGEMENT};
use crate::oui;
use crate::radiotap::FLAG_BAD_FCS;
use crate::theme::{BORDER, MUTED, TEXT};
use crate::ui_util::{self, GREEN, Icon, RED, YELLOW};

const EXPIRY: Duration = Duration::from_secs(30);
const NON_OVERLAPPING: [u8; 3] = [1, 6, 11];
const FLOOR_DBM: f32 = -100.0;
const TOP_DBM: f32 = -20.0;
const HALF_WIDTH: f32 = 2.0;

pub struct Network {
    pub bssid: [u8; 6],
    pub ssid: String,
    pub hidden: bool,
    pub channel: u8,
    pub frequency: u16,
    pub signal: i8,
    pub security: String,
    pub standard: &'static str,
    pub width: u16,
    pub country: String,
    pub vendor: String,
    pub beacons: u64,
    pub last_seen: Instant,
    pub color: Color32,
}

impl Network {
    fn display_ssid(&self) -> String {
        match (self.ssid.is_empty(), self.hidden) {
            (true, _) => "<hidden>".into(),
            (false, true) => format!("{} (hidden)", self.ssid),
            (false, false) => self.ssid.clone(),
        }
    }

    fn peak(&self) -> f32 {
        (self.signal as f32).clamp(FLOOR_DBM + 1.0, TOP_DBM)
    }

    fn level_at(&self, channel: f32) -> f32 {
        let t = (channel - self.channel as f32) / HALF_WIDTH;
        if t.abs() >= 1.0 { FLOOR_DBM } else { FLOOR_DBM + (self.peak() - FLOOR_DBM) * (1.0 - t * t) }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Signal,
    Channel,
    Ssid,
}

pub struct Analyzer {
    networks: HashMap<[u8; 6], Network>,
    sort: SortBy,
    discovered: usize,
    min_signal: i8,
    selected: Option<[u8; 6]>,
}

impl Default for Analyzer {
    fn default() -> Self {
        Analyzer { networks: HashMap::new(), sort: SortBy::Signal, discovered: 0, min_signal: -85, selected: None }
    }
}

fn congestion_color(count: usize) -> Color32 {
    match count {
        0..=2 => GREEN,
        3..=5 => YELLOW,
        _ => RED,
    }
}

fn faded(c: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = c.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

impl Analyzer {
    pub fn ingest(&mut self, p: &CapturedPacket) {
        let d = &p.decoded;
        let (Some(rt), Some(header), Some(body)) = (&d.radiotap, &d.wifi, &d.management) else { return };
        let beacon_like = header.subtype == SUBTYPE_BEACON || header.subtype == SUBTYPE_PROBE_RESPONSE;
        if rt.has_flag(FLAG_BAD_FCS) || header.frame_type != TYPE_MANAGEMENT || !beacon_like {
            return;
        }
        let Some(bssid) = header.addr3 else { return };
        let channel = body
            .elements
            .ds_channel
            .or(body.elements.ht_primary)
            .or_else(|| rt.frequency.and_then(ieee80211::freq_to_channel));
        let Some(channel) = channel else { return };
        let frequency = ieee80211::channel_to_freq(channel, rt.frequency);
        let heard_on_own_channel = rt.frequency == Some(frequency);
        let signal = rt.signal.filter(|s| *s < 0);

        let color = ui_util::network_color(self.discovered);
        let is_new = !self.networks.contains_key(&bssid);
        let net = self.networks.entry(bssid).or_insert_with(|| Network {
            bssid,
            ssid: String::new(),
            hidden: false,
            channel,
            frequency,
            signal: -100,
            security: String::new(),
            standard: "",
            width: 20,
            country: String::new(),
            vendor: oui::vendor(&bssid),
            beacons: 0,
            last_seen: Instant::now(),
            color,
        });
        if is_new {
            self.discovered += 1;
        }

        match body.ssid() {
            Some(name) => net.ssid = name,
            None => net.hidden = true,
        }
        net.channel = channel;
        net.frequency = frequency;
        net.security = body.security();
        net.standard = body.standard();
        net.width = body.channel_width();
        if let Some(c) = &body.elements.country {
            net.country = c.clone();
        }
        net.beacons += 1;
        net.last_seen = Instant::now();
        if let Some(s) = signal
            && (heard_on_own_channel || net.signal == -100)
        {
            net.signal = s;
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, capturing: bool, scanning_channel: u8) {
        if capturing {
            self.networks.retain(|_, n| n.last_seen.elapsed() < EXPIRY);
        }
        let shown = self.networks.values().filter(|n| n.signal >= self.min_signal).count();

        let detail = format!("{shown} of {} networks", self.networks.len());
        ui_util::header(ui, "Nearby networks", &detail, |ui| {
            if ui_util::icon_button(ui, Icon::Clear, "Clear", None).clicked() {
                self.networks.clear();
                self.selected = None;
            }
            egui::ComboBox::from_id_salt("sort")
                .width(110.0)
                .selected_text(match self.sort {
                    SortBy::Signal => "Sort: signal",
                    SortBy::Channel => "Sort: channel",
                    SortBy::Ssid => "Sort: name",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.sort, SortBy::Signal, "Signal");
                    ui.selectable_value(&mut self.sort, SortBy::Channel, "Channel");
                    ui.selectable_value(&mut self.sort, SortBy::Ssid, "Name");
                });
            ui.add(egui::Slider::new(&mut self.min_signal, -100..=-40).show_value(false));
            ui.label(RichText::new(format!("Hide weaker than {} dBm", self.min_signal)).color(MUTED));
        });
        if !capturing {
            ui_util::hint(ui, "Choose “Monitor, hop channels” and press Start. Wi-Fi disconnects while scanning and reconnects when you stop.");
        } else if scanning_channel > 0 {
            ui_util::hint(ui, &format!("Scanning channel {scanning_channel}"));
        }
        ui.add_space(8.0);
        self.channel_graph(ui);
        ui_util::hint(ui, "Each hump is a network: centre = channel, height = signal strength, overlap = interference. Hover or click one to highlight it.");
        ui.add_space(12.0);
        self.network_table(ui);
    }

    fn channel_graph(&mut self, ui: &mut egui::Ui) {
        let (response, painter) = ui.allocate_painter(vec2(ui.available_width(), 300.0), Sense::click());
        let full = response.rect;
        let plot = Rect::from_min_max(full.min + vec2(44.0, 28.0), full.max - vec2(4.0, 46.0));
        let (text, weak) = (TEXT, MUTED);
        let grid = Stroke::new(1.0, BORDER);

        let x_of = |ch: f32| plot.left() + (ch + 1.0) / 16.0 * plot.width();
        let y_of = |dbm: f32| plot.bottom() - (dbm - FLOOR_DBM) / (TOP_DBM - FLOOR_DBM) * plot.height();
        let channel_at = |x: f32| (x - plot.left()) / plot.width() * 16.0 - 1.0;
        let dbm_at = |y: f32| FLOOR_DBM + (plot.bottom() - y) / plot.height() * (TOP_DBM - FLOOR_DBM);

        for dbm in (-100..=-20).step_by(20) {
            let y = y_of(dbm as f32);
            painter.hline(plot.x_range(), y, grid);
            painter.text(pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, dbm.to_string(), FontId::proportional(11.0), weak);
        }
        painter.text(pos2(plot.left() - 8.0, plot.top() - 14.0), Align2::RIGHT_BOTTOM, "dBm", FontId::proportional(11.0), weak);

        let mut nets: Vec<&Network> =
            self.networks.values().filter(|n| (1..=14).contains(&n.channel) && n.signal >= self.min_signal).collect();
        nets.sort_by_key(|n| n.signal);

        let audible_on = |c: u8| nets.iter().filter(|n| n.level_at(c as f32) > FLOOR_DBM).count();
        for ch in 1..=13u8 {
            let x = x_of(ch as f32);
            painter.text(pos2(x, plot.bottom() + 8.0), Align2::CENTER_TOP, ch.to_string(), FontId::proportional(12.0), text);
            let count = audible_on(ch);
            painter.text(pos2(x, plot.bottom() + 26.0), Align2::CENTER_TOP, count.to_string(), FontId::proportional(10.5), congestion_color(count));
        }
        painter.text(pos2(plot.left() - 8.0, plot.bottom() + 8.0), Align2::RIGHT_TOP, "ch", FontId::proportional(11.0), weak);
        painter.text(pos2(plot.left() - 8.0, plot.bottom() + 26.0), Align2::RIGHT_TOP, "nets", FontId::proportional(10.5), weak);

        if !nets.is_empty() {
            let best = NON_OVERLAPPING.iter().min_by_key(|c| audible_on(**c)).copied().unwrap_or(1);
            painter.text(
                pos2(plot.right(), full.top() + 4.0),
                Align2::RIGHT_TOP,
                format!("Best free channel: {best}"),
                FontId::proportional(12.0),
                weak,
            );
        }

        let hovered = response.hover_pos().filter(|p| plot.contains(*p)).and_then(|p| {
            let (ch, dbm) = (channel_at(p.x), dbm_at(p.y));
            nets.iter().filter(|n| n.level_at(ch) >= dbm).min_by_key(|n| n.signal).map(|n| n.bssid)
        });
        if response.clicked() {
            self.selected = if hovered == self.selected { None } else { hovered };
        }
        let focus = hovered.or(self.selected).filter(|b| nets.iter().any(|n| n.bssid == *b));

        let clipped = painter.with_clip_rect(plot);
        let curve = |n: &Network| -> Vec<Pos2> {
            (0..=48)
                .map(|k| {
                    let x = n.channel as f32 - HALF_WIDTH + 2.0 * HALF_WIDTH * k as f32 / 48.0;
                    pos2(x_of(x), y_of(n.level_at(x)))
                })
                .collect()
        };
        for n in nets.iter().filter(|n| Some(n.bssid) != focus) {
            let (fill, stroke) = match focus {
                Some(_) => (faded(n.color, 10), Stroke::new(1.0, faded(n.color, 60))),
                None => (faded(n.color, 35), Stroke::new(1.5, n.color)),
            };
            clipped.add(Shape::convex_polygon(curve(n), fill, stroke));
        }
        if let Some(n) = nets.iter().find(|n| Some(n.bssid) == focus) {
            clipped.add(Shape::convex_polygon(curve(n), faded(n.color, 110), Stroke::new(3.0, n.color)));
        }

        let mut order: Vec<&&Network> = nets.iter().collect();
        order.sort_by_key(|n| (Some(n.bssid) != focus, std::cmp::Reverse(n.signal)));
        let mut placed: Vec<Rect> = Vec::new();
        for n in order {
            let color = if focus.is_some() && Some(n.bssid) != focus { faded(n.color, 90) } else { n.color };
            let galley = painter.layout_no_wrap(n.display_ssid(), FontId::proportional(11.0), color);
            let rect = Align2::CENTER_BOTTOM.anchor_size(pos2(x_of(n.channel as f32), y_of(n.peak()) - 3.0), galley.size());
            if placed.iter().any(|r| r.intersects(rect.expand(2.0))) {
                continue;
            }
            placed.push(rect);
            clipped.galley(rect.min, galley, color);
        }

        if let Some(n) = nets.iter().find(|n| Some(n.bssid) == focus) {
            painter.text(
                pos2(plot.left(), full.top() + 4.0),
                Align2::LEFT_TOP,
                format!("{}, {}, channel {}, {} dBm, {}", n.display_ssid(), fmt_mac(&n.bssid), n.channel, n.signal, n.security),
                FontId::proportional(13.0),
                n.color,
            );
        }
    }

    fn network_table(&mut self, ui: &mut egui::Ui) {
        let mut rows: Vec<&Network> = self.networks.values().filter(|n| n.signal >= self.min_signal).collect();
        match self.sort {
            SortBy::Signal => rows.sort_by_key(|n| std::cmp::Reverse(n.signal)),
            SortBy::Channel => rows.sort_by(|a, b| a.channel.cmp(&b.channel).then(b.signal.cmp(&a.signal))),
            SortBy::Ssid => rows.sort_by_key(|n| n.ssid.to_lowercase()),
        }

        let mut clicked = None;
        let muted = |text: String| RichText::new(text).color(MUTED);
        TableBuilder::new(ui)
            .id_salt("networks")
            .sense(Sense::click())
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(24.0))
            .column(Column::auto().at_least(170.0).clip(true))
            .column(Column::exact(70.0))
            .column(Column::exact(60.0))
            .column(Column::exact(56.0))
            .column(Column::exact(82.0))
            .column(Column::exact(96.0))
            .column(Column::auto().at_least(190.0))
            .column(Column::exact(60.0))
            .column(Column::exact(140.0))
            .column(Column::remainder().at_least(160.0).clip(true))
            .column(Column::exact(64.0))
            .column(Column::exact(64.0))
            .header(24.0, |mut header| {
                for h in ["", "Network", "Signal", "Channel", "Width", "Frequency", "Standard", "Security", "Country", "AP MAC address", "Manufacturer", "Beacons", "Seen"] {
                    header.col(|ui| ui_util::column_header(ui, h));
                }
            })
            .body(|body| {
                body.rows(30.0, rows.len(), |mut row| {
                    let n = rows[row.index()];
                    row.set_selected(self.selected == Some(n.bssid));
                    row.col(|ui| ui_util::wifi_icon(ui, n.signal));
                    row.col(|ui| {
                        ui_util::color_dot(ui, n.color);
                        ui.add(egui::Label::new(n.display_ssid()).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(format!("{} dBm", n.signal)).color(ui_util::signal_color(n.signal)));
                    });
                    row.col(|ui| {
                        ui.label(n.channel.to_string());
                    });
                    row.col(|ui| {
                        ui.label(muted(format!("{} MHz", n.width)));
                    });
                    row.col(|ui| {
                        ui.label(muted(format!("{} MHz", n.frequency)));
                    });
                    row.col(|ui| {
                        ui.label(muted(n.standard.to_string()));
                    });
                    row.col(|ui| {
                        ui.label(&n.security);
                    });
                    row.col(|ui| {
                        ui.label(muted(if n.country.is_empty() { "—".into() } else { n.country.clone() }));
                    });
                    row.col(|ui| {
                        ui.label(muted(fmt_mac(&n.bssid)).monospace());
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(muted(n.vendor.clone())).truncate().selectable(false)).on_hover_text(&n.vendor);
                    });
                    row.col(|ui| {
                        ui.label(muted(n.beacons.to_string()));
                    });
                    row.col(|ui| {
                        ui.label(muted(ui_util::ago(n.last_seen.elapsed().as_secs())));
                    });
                    if row.response().clicked() {
                        clicked = Some(n.bssid);
                    }
                });
            });
        if let Some(b) = clicked {
            self.selected = if self.selected == Some(b) { None } else { Some(b) };
        }
    }
}
