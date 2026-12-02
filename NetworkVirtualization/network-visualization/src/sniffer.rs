use std::collections::VecDeque;

use eframe::egui::{self, Align, Color32, FontId, Layout, Margin, RichText, Sense, TextStyle, vec2};
use egui_extras::{Column, TableBuilder};

use crate::bytes::{ascii_text, hex_dump};
use crate::capture::CapturedPacket;
use crate::describe::{self, Summary};
use crate::ieee80211::TYPE_DATA;
use crate::packet::{Decoded, Transport};
use crate::theme::{MUTED, SURFACE, TEXT};
use crate::ui_util::{self, Icon, RED};

const MAX_ROWS: usize = 20_000;

pub struct PacketRow {
    number: u64,
    time: f64,
    length: u32,
    data: Vec<u8>,
    decoded: Decoded,
    summary: Summary,
}

#[derive(Default)]
pub struct Sniffer {
    rows: VecDeque<PacketRow>,
    next_number: u64,
    first_time: Option<f64>,
    selected: Option<u64>,
    paused: bool,
    hide_wifi_management: bool,
    tcp_only: bool,
    http_only: bool,
    follow: bool,
}

fn protocol_color(protocol: &str) -> Color32 {
    match protocol {
        "HTTP" => Color32::from_rgb(168, 224, 182),
        "TCP" => Color32::from_rgb(214, 190, 244),
        "UDP" => Color32::from_rgb(209, 223, 246),
        "DNS" => Color32::from_rgb(166, 222, 222),
        "ARP" => Color32::from_rgb(246, 222, 160),
        "ICMP" | "ICMPv6" => Color32::from_rgb(246, 196, 160),
        _ => MUTED,
    }
}

impl Sniffer {
    pub fn new() -> Self {
        Sniffer { follow: true, ..Default::default() }
    }

    pub fn push(&mut self, p: CapturedPacket) {
        if self.paused {
            return;
        }
        self.next_number += 1;
        self.first_time.get_or_insert(p.time);
        let summary = describe::summary(&p.decoded, &p.data);
        self.rows.push_back(PacketRow { number: self.next_number, time: p.time, length: p.wire_length, data: p.data, decoded: p.decoded, summary });
        if self.rows.len() > MAX_ROWS {
            self.rows.pop_front();
        }
    }

    fn visible(&self, row: &PacketRow) -> bool {
        let d = &row.decoded;
        if self.hide_wifi_management && d.wifi.as_ref().is_some_and(|w| w.frame_type != TYPE_DATA) {
            return false;
        }
        if self.tcp_only && !matches!(d.transport, Some(Transport::Tcp(_))) {
            return false;
        }
        if self.http_only && !d.is_http() {
            return false;
        }
        true
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let detail = format!("{} captured", self.rows.len());
        ui_util::header(ui, "Packets", &detail, |ui| {
            if ui_util::icon_button(ui, Icon::Clear, "Clear", None).clicked() {
                self.rows.clear();
                self.selected = None;
                self.first_time = None;
            }
            let (icon, label) = if self.paused { (Icon::Play, "Resume") } else { (Icon::Pause, "Pause") };
            if ui_util::icon_button(ui, icon, label, None).clicked() {
                self.paused = !self.paused;
            }
            ui.add_space(12.0);
            ui_util::chip(ui, &mut self.follow, "Follow");
            ui_util::chip(ui, &mut self.http_only, "HTTP");
            ui_util::chip(ui, &mut self.tcp_only, "TCP");
            ui_util::chip(ui, &mut self.hide_wifi_management, "Data frames only");
        });
        if self.rows.is_empty() {
            ui_util::hint(ui, "Press Start. Managed mode decodes your own traffic down to HTTP; Monitor mode shows raw 802.11 frames from every nearby network.");
        }
        ui.add_space(6.0);

        let visible: Vec<usize> = (0..self.rows.len()).filter(|&i| self.visible(&self.rows[i])).collect();

        let details_frame = egui::Frame::new().fill(SURFACE).inner_margin(Margin::same(14)).corner_radius(8.0);
        egui::Panel::bottom("packet_details").resizable(true).default_size(340.0).frame(details_frame).show(ui, |ui| self.details(ui));

        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| self.packet_table(ui, &visible));
    }

    fn packet_table(&mut self, ui: &mut egui::Ui, visible: &[usize]) {
        let font = FontId::monospace(12.5);
        let char_width = ui.painter().layout_no_wrap("0".repeat(10), font.clone(), TEXT).size().x / 10.0;
        let line_height = ui.text_style_height(&TextStyle::Monospace);
        let fixed = [64.0, 76.0, 230.0, 230.0, 64.0, 48.0];
        let info_width = (ui.available_width() - fixed.iter().sum::<f32>() - 7.0 * ui.spacing().item_spacing.x - 24.0).max(120.0);
        let per_line = ((info_width / char_width).floor() as usize).max(10);
        let heights: Vec<f32> = visible
            .iter()
            .map(|&i| self.rows[i].summary.info.chars().count().div_ceil(per_line).max(1) as f32 * line_height + 4.0)
            .collect();
        let first = self.first_time.unwrap_or(0.0);
        let mono = |text: String, color: Color32| RichText::new(text).font(font.clone()).color(color);

        let mut builder = TableBuilder::new(ui)
            .id_salt("packets")
            .sense(Sense::click())
            .auto_shrink(false)
            .stick_to_bottom(self.follow)
            .cell_layout(Layout::left_to_right(Align::Min));
        for width in fixed {
            builder = builder.column(Column::exact(width).clip(true));
        }
        let mut clicked = None;
        builder
            .column(Column::remainder())
            .header(22.0, |mut header| {
                for h in ["No.", "Time", "Source", "Destination", "Proto", "Len", "Info"] {
                    header.col(|ui| ui_util::column_header(ui, h));
                }
            })
            .body(|body| {
                body.heterogeneous_rows(heights.into_iter(), |mut row| {
                    let r = &self.rows[visible[row.index()]];
                    let s = &r.summary;
                    let bad = s.info.starts_with("[bad FCS]");
                    row.set_selected(self.selected == Some(r.number));
                    row.col(|ui| {
                        ui.label(mono(r.number.to_string(), MUTED));
                    });
                    row.col(|ui| {
                        ui.label(mono(format!("{:.3}", r.time - first), MUTED));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(mono(s.source.clone(), TEXT)).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(mono(s.destination.clone(), TEXT)).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        ui.label(mono(s.protocol.clone(), protocol_color(&s.protocol)));
                    });
                    row.col(|ui| {
                        ui.label(mono(r.length.to_string(), MUTED));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(mono(s.info.clone(), if bad { RED } else { TEXT })).wrap().selectable(false));
                    });
                    if row.response().clicked() {
                        clicked = Some(r.number);
                    }
                });
            });
        if clicked.is_some() {
            self.selected = clicked;
            self.follow = false;
        }
    }

    fn details(&self, ui: &mut egui::Ui) {
        let row = self.selected.and_then(|n| self.rows.binary_search_by_key(&n, |r| r.number).ok()).map(|i| &self.rows[i]);
        let Some(row) = row else {
            ui_util::hint(ui, "Select a packet to see every header field and its raw bytes.");
            return;
        };

        let font = FontId::monospace(12.5);
        let hex_width = ui.painter().layout_no_wrap("0".repeat(76), font, TEXT).size().x + 24.0;
        egui::Panel::right("hex_dump").exact_size(hex_width).resizable(false).frame(egui::Frame::new().inner_margin(Margin { left: 16, ..Default::default() })).show(ui, |ui| {
            ui.label(RichText::new("Raw bytes").strong().color(TEXT));
            egui::ScrollArea::vertical().id_salt("hex").auto_shrink(false).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(hex_dump(&row.data)).monospace().color(MUTED)).extend());
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("fields").auto_shrink(false).show(ui, |ui| {
                for (index, (title, fields)) in describe::sections(&row.decoded, &row.data).into_iter().enumerate() {
                    egui::CollapsingHeader::new(RichText::new(&title).strong().color(TEXT)).id_salt(("section", index)).default_open(true).show(ui, |ui| {
                        for (name, value) in fields {
                            field_row(ui, name, value);
                        }
                    });
                }
                if row.decoded.is_http() {
                    egui::CollapsingHeader::new(RichText::new("HTTP payload").strong().color(TEXT)).default_open(true).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(ascii_text(&row.data[row.decoded.payload.clone()])).monospace().color(TEXT)).wrap());
                    });
                }
            });
        });
    }
}

fn field_row(ui: &mut egui::Ui, name: &str, value: String) {
    const KEY_WIDTH: f32 = 170.0;
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(KEY_WIDTH, 0.0), Layout::left_to_right(Align::Min), |ui| {
            ui.set_min_width(KEY_WIDTH);
            ui.add(egui::Label::new(RichText::new(name).color(MUTED)).truncate());
        });
        ui.add(egui::Label::new(RichText::new(value).monospace().color(TEXT)).wrap());
    });
}
