mod analyzer;
mod auditor;
mod bytes;
mod capture;
mod describe;
mod dns;
mod geo;
mod ieee80211;
mod lookup;
mod oui;
mod packet;
mod ports;
mod procnet;
mod radiotap;
mod security;
mod sniffer;
mod theme;
mod ui_util;
mod wlan;

#[cfg(test)]
mod tests;

use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui::{self, Align, Layout, Margin, RichText};

use analyzer::Analyzer;
use auditor::Auditor;
use capture::{Capture, CapturedPacket, Mode};
use lookup::Lookups;
use procnet::{SocketEntry, SocketMonitor};
use sniffer::Sniffer;
use ui_util::Icon;

pub enum Event {
    Packet(Box<CapturedPacket>),
    CaptureStarted { linktype: i32 },
    CaptureError(String),
    Sockets(Vec<SocketEntry>),
    Geo(IpAddr, Result<geo::Geo, String>),
    Reverse(IpAddr, Option<String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Analyzer,
    Sniffer,
    Auditor,
}

#[derive(Clone, Copy, PartialEq)]
enum ModeChoice {
    Hopping,
    Fixed,
    Managed,
}

impl ModeChoice {
    fn label(self) -> &'static str {
        match self {
            ModeChoice::Hopping => "Monitor, hop channels",
            ModeChoice::Fixed => "Monitor, fixed channel",
            ModeChoice::Managed => "Managed, stay connected",
        }
    }
}

const FIXED_CHANNELS: [u8; 21] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 36, 40, 44, 48, 149, 153, 157, 161];

struct App {
    tab: Tab,
    choice: ModeChoice,
    fixed_channel: u8,
    interface: String,
    root: bool,
    capture: Option<Capture>,
    sockets: Option<SocketMonitor>,
    linktype: Option<i32>,
    status: String,
    events_tx: Sender<Event>,
    events_rx: Receiver<Event>,
    analyzer: Analyzer,
    sniffer: Sniffer,
    auditor: Auditor,
}

fn restore_wifi_on_termination_signals() {
    unsafe {
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaddset(&mut signals, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut());
        std::thread::spawn(move || {
            let mut received = 0;
            libc::sigwait(&signals, &mut received);
            let _ = capture::restore_wifi();
            std::process::exit(128 + received);
        });
    }
}

fn main() -> eframe::Result {
    restore_wifi_on_termination_signals();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1360.0, 880.0]).with_title("Wi-Fi Toolkit"),
        ..Default::default()
    };
    let result = eframe::run_native("network-visualization", options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
    let _ = capture::restore_wifi();
    result
}

fn linktype_name(linktype: i32) -> String {
    match linktype {
        packet::LINKTYPE_RADIOTAP => "802.11 + Radiotap".into(),
        packet::LINKTYPE_ETHERNET => "Ethernet".into(),
        other => format!("DLT {other}"),
    }
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let (events_tx, events_rx) = mpsc::channel();
        let lookups = Lookups::start(events_tx.clone(), cc.egui_ctx.clone());
        App {
            tab: Tab::Analyzer,
            choice: ModeChoice::Hopping,
            fixed_channel: 1,
            interface: wlan::Radio::open().and_then(|r| r.name()).unwrap_or_else(|| "en0".into()),
            root: unsafe { libc::geteuid() } == 0,
            capture: None,
            sockets: None,
            linktype: None,
            status: "Idle".into(),
            events_tx,
            events_rx,
            analyzer: Analyzer::default(),
            sniffer: Sniffer::new(),
            auditor: Auditor::new(lookups),
        }
    }

    fn selected_mode(&self) -> Mode {
        match self.choice {
            ModeChoice::Hopping => Mode::MonitorHopping,
            ModeChoice::Fixed => Mode::MonitorFixed(self.fixed_channel),
            ModeChoice::Managed => Mode::Managed,
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        self.stop();
        let mode = self.selected_mode();
        self.capture = Some(Capture::start(self.interface.clone(), mode, self.events_tx.clone(), ctx.clone()));
        if mode == Mode::Managed {
            self.sockets = Some(SocketMonitor::start(self.events_tx.clone(), ctx.clone()));
        }
        self.status = format!("Opening {}…", self.interface);
    }

    fn stop(&mut self) {
        if let Some(c) = self.capture.take() {
            c.stop();
        }
        if let Some(s) = self.sockets.take() {
            s.stop();
        }
        self.linktype = None;
        self.status = "Idle".into();
    }

    fn drain_events(&mut self) {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                Event::Packet(p) => {
                    self.analyzer.ingest(&p);
                    self.auditor.ingest(&p);
                    self.sniffer.push(*p);
                }
                Event::CaptureStarted { linktype } => self.linktype = Some(linktype),
                Event::CaptureError(message) => {
                    self.stop();
                    self.status = message;
                }
                Event::Sockets(entries) => self.auditor.apply_sockets(entries),
                Event::Geo(ip, result) => self.auditor.apply_geo(ip, result),
                Event::Reverse(ip, name) => self.auditor.apply_reverse(ip, name),
            }
        }
    }

    fn status_line(&self) -> String {
        let Some(c) = &self.capture else { return self.status.clone() };
        let mut s = format!("Capturing on {}, {}", self.interface, c.mode.label());
        if let Some(l) = self.linktype {
            s.push_str(&format!(", {}", linktype_name(l)));
        }
        let channel = c.channel.load(Ordering::Relaxed);
        if channel > 0 {
            s.push_str(&format!(", channel {channel}"));
        }
        s
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Wi-Fi Toolkit").size(15.0).strong().color(theme::TEXT));
            ui.add_space(24.0);
            let tabs = [(Tab::Analyzer, Icon::Wifi, "Analyzer"), (Tab::Sniffer, Icon::List, "Sniffer"), (Tab::Auditor, Icon::Pulse, "Auditor")];
            for (tab, icon, name) in tabs {
                if ui_util::tab(ui, self.tab == tab, icon, name).clicked() && self.tab != tab {
                    self.tab = tab;
                    if self.capture.is_none() {
                        match tab {
                            Tab::Analyzer => self.choice = ModeChoice::Hopping,
                            Tab::Auditor => self.choice = ModeChoice::Managed,
                            Tab::Sniffer => {}
                        }
                    }
                }
                ui.add_space(8.0);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let running = self.capture.is_some();
                let (icon, label, fill) = if running { (Icon::Stop, "Stop", ui_util::RED) } else { (Icon::Play, "Start", theme::ACCENT) };
                if ui_util::icon_button(ui, icon, label, Some(fill)).clicked() {
                    if running { self.stop() } else { self.start(ctx) }
                }
                ui.add_enabled_ui(!running, |ui| {
                    if self.choice == ModeChoice::Fixed {
                        egui::ComboBox::from_id_salt("channel").width(70.0).selected_text(format!("ch {}", self.fixed_channel)).show_ui(ui, |ui| {
                            for ch in FIXED_CHANNELS {
                                ui.selectable_value(&mut self.fixed_channel, ch, format!("ch {ch}"));
                            }
                        });
                    }
                    egui::ComboBox::from_id_salt("mode").width(190.0).selected_text(self.choice.label()).show_ui(ui, |ui| {
                        for choice in [ModeChoice::Hopping, ModeChoice::Fixed, ModeChoice::Managed] {
                            ui.selectable_value(&mut self.choice, choice, choice.label());
                        }
                    });
                });
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
            let dot = if self.capture.is_some() { ui_util::GREEN } else { theme::MUTED };
            ui.painter().circle_filled(rect.center(), 3.5, dot);
            ui.label(RichText::new(self.status_line()).small().color(theme::MUTED));
            if !self.root {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("Not running as root — start with  sudo ./target/release/network-visualization").small().color(ui_util::RED));
                });
            }
        });
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.shutdown();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_events();
        let ctx = ui.ctx().clone();
        let bar = |y: i8| egui::Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(20, y));

        egui::Panel::top("toolbar").frame(bar(12)).show(ui, |ui| self.toolbar(ui, &ctx));
        egui::Panel::bottom("status").frame(bar(6)).show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().frame(bar(16)).show(ui, |ui| {
            let mode = self.capture.as_ref().map(|c| c.mode);
            let monitor = mode.is_some_and(|m| m.is_monitor());
            match self.tab {
                Tab::Analyzer => {
                    let channel = self.capture.as_ref().map(|c| c.channel.load(Ordering::Relaxed)).unwrap_or(0);
                    self.analyzer.ui(ui, monitor, channel);
                }
                Tab::Sniffer => self.sniffer.ui(ui),
                Tab::Auditor => self.auditor.ui(ui, mode == Some(Mode::Managed)),
            }
        });
    }
}

impl App {
    fn shutdown(&mut self) {
        self.stop();
        let _ = capture::restore_wifi();
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.shutdown();
    }
}
