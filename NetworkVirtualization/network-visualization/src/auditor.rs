use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};

use crate::capture::CapturedPacket;
use crate::dns::DnsData;
use crate::geo::Geo;
use crate::lookup::{self, Lookups};
use crate::ports;
use crate::procnet::SocketEntry;
use crate::theme::{ACCENT, MUTED, TEXT};
use crate::ui_util::{self, GREEN, HISTORY_SECONDS, Icon};

const TICK: Duration = Duration::from_secs(1);
const FORGET_AFTER: Duration = Duration::from_secs(30);
const IDLE_AFTER: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ConnKey {
    pub protocol: u8,
    pub local: SocketAddr,
    pub remote: SocketAddr,
}

pub struct Connection {
    pub app: String,
    pub pid: i32,
    pub state: &'static str,
    window_bytes: u64,
    pub total_bytes: u64,
    pub history: VecDeque<f64>,
    pub last_packet: Option<Instant>,
    pub in_socket_table: bool,
}

impl Connection {
    fn new() -> Self {
        Connection {
            app: String::new(),
            pid: 0,
            state: "",
            window_bytes: 0,
            total_bytes: 0,
            history: VecDeque::with_capacity(HISTORY_SECONDS),
            last_packet: None,
            in_socket_table: false,
        }
    }

    pub fn rate(&self) -> f64 {
        self.history.back().copied().unwrap_or(0.0)
    }

    fn active(&self) -> bool {
        self.last_packet.is_some_and(|t| t.elapsed() < IDLE_AFTER)
    }
}

enum GeoState {
    Pending,
    Done(Geo),
    Failed(String),
    Local,
}

pub struct Auditor {
    connections: HashMap<ConnKey, Connection>,
    owner_by_port: HashMap<(u8, u16), (i32, String)>,
    local_ips: HashSet<IpAddr>,
    dns_names: HashMap<IpAddr, String>,
    reverse_names: HashMap<IpAddr, Option<String>>,
    geo: HashMap<IpAddr, GeoState>,
    lookups: Lookups,
    last_tick: Instant,
    total_history: VecDeque<f64>,
    selected: Option<ConnKey>,
    hide_idle: bool,
}

fn push_sample(history: &mut VecDeque<f64>, value: f64) {
    history.push_back(value);
    while history.len() > HISTORY_SECONDS {
        history.pop_front();
    }
}

impl Auditor {
    pub fn new(lookups: Lookups) -> Self {
        Auditor {
            connections: HashMap::new(),
            owner_by_port: HashMap::new(),
            local_ips: HashSet::new(),
            dns_names: HashMap::new(),
            reverse_names: HashMap::new(),
            geo: HashMap::new(),
            lookups,
            last_tick: Instant::now(),
            total_history: VecDeque::new(),
            selected: None,
            hide_idle: false,
        }
    }

    pub fn ingest(&mut self, p: &CapturedPacket) {
        let d = &p.decoded;
        if let Some(dns) = d.dns.as_ref().filter(|m| m.response)
            && let Some(question) = dns.questions.first()
        {
            for answer in &dns.answers {
                let ip = match answer.data {
                    DnsData::A(a) => IpAddr::V4(a),
                    DnsData::Aaaa(a) => IpAddr::V6(a),
                    _ => continue,
                };
                self.dns_names.insert(ip, question.name.clone());
            }
        }

        let (Some((src, dst)), Some((protocol, sport, dport))) = (d.ips(), d.ports()) else { return };
        let a = SocketAddr::new(src, sport);
        let b = SocketAddr::new(dst, dport);
        let outgoing = ConnKey { protocol, local: a, remote: b };
        let incoming = ConnKey { protocol, local: b, remote: a };
        let key = if self.connections.contains_key(&outgoing) {
            outgoing
        } else if self.connections.contains_key(&incoming) {
            incoming
        } else if self.local_ips.contains(&src) {
            outgoing
        } else if self.local_ips.contains(&dst) {
            incoming
        } else {
            return;
        };

        let owner = self.owner_by_port.get(&(protocol, key.local.port())).cloned();
        let length = d.ip_length().unwrap_or(p.wire_length as usize) as u64;
        let c = self.connections.entry(key).or_insert_with(Connection::new);
        if c.app.is_empty()
            && let Some((pid, app)) = owner
        {
            c.pid = pid;
            c.app = app;
        }
        c.window_bytes += length;
        c.total_bytes += length;
        c.last_packet = Some(Instant::now());
    }

    pub fn apply_sockets(&mut self, entries: Vec<SocketEntry>) {
        for c in self.connections.values_mut() {
            c.in_socket_table = false;
        }
        self.owner_by_port.clear();
        for e in entries {
            let local_ip = e.local.ip();
            if !local_ip.is_unspecified() && !local_ip.is_loopback() {
                self.local_ips.insert(local_ip);
            }
            self.owner_by_port.insert((e.protocol, e.local.port()), (e.pid, e.app.clone()));
            let remote_ip = e.remote.ip();
            if e.remote.port() == 0 || remote_ip.is_unspecified() || remote_ip.is_loopback() || local_ip.is_unspecified() {
                continue;
            }
            let c = self.connections.entry(ConnKey { protocol: e.protocol, local: e.local, remote: e.remote }).or_insert_with(Connection::new);
            c.app = e.app;
            c.pid = e.pid;
            c.state = e.state;
            c.in_socket_table = true;
        }
    }

    pub fn apply_geo(&mut self, ip: IpAddr, result: Result<Geo, String>) {
        self.geo.insert(ip, match result {
            Ok(g) => GeoState::Done(g),
            Err(e) => GeoState::Failed(e),
        });
    }

    pub fn apply_reverse(&mut self, ip: IpAddr, name: Option<String>) {
        self.reverse_names.insert(ip, name);
    }

    fn tick(&mut self) {
        let elapsed = self.last_tick.elapsed();
        if elapsed < TICK {
            return;
        }
        self.last_tick = Instant::now();
        let seconds = elapsed.as_secs_f64();
        let mut total = 0.0;
        for c in self.connections.values_mut() {
            let rate = c.window_bytes as f64 * 8.0 / seconds;
            c.window_bytes = 0;
            push_sample(&mut c.history, rate);
            total += rate;
        }
        push_sample(&mut self.total_history, total);
        self.connections.retain(|_, c| c.in_socket_table || c.last_packet.is_some_and(|t| t.elapsed() < FORGET_AFTER));

        let remotes: HashSet<IpAddr> = self.connections.keys().map(|k| k.remote.ip()).collect();
        for ip in remotes {
            if let Entry::Vacant(slot) = self.geo.entry(ip) {
                if lookup::is_local_scope(ip) {
                    slot.insert(GeoState::Local);
                } else {
                    slot.insert(GeoState::Pending);
                    self.lookups.geolocate(ip);
                }
            }
            if !self.reverse_names.contains_key(&ip) && !self.dns_names.contains_key(&ip) {
                self.reverse_names.insert(ip, None);
                self.lookups.reverse_dns(ip);
            }
        }
    }

    fn host_name(&self, ip: IpAddr) -> String {
        if let Some(n) = self.dns_names.get(&ip) {
            return n.clone();
        }
        match self.reverse_names.get(&ip) {
            Some(Some(n)) => format!("{n} (PTR)"),
            Some(None) => "—".into(),
            None => "resolving…".into(),
        }
    }

    fn location(&self, ip: IpAddr) -> String {
        match self.geo.get(&ip) {
            Some(GeoState::Done(g)) if g.city.is_empty() => g.country.clone(),
            Some(GeoState::Done(g)) => format!("{}, {}", g.city, g.country),
            Some(GeoState::Failed(e)) => format!("— ({e})"),
            Some(GeoState::Local) => "Local network".into(),
            Some(GeoState::Pending) | None => "locating…".into(),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, managed: bool) {
        self.tick();
        ui.ctx().request_repaint_after(TICK.saturating_sub(self.last_tick.elapsed()));

        let mut rows: Vec<(&ConnKey, &Connection)> = self.connections.iter().filter(|(_, c)| !self.hide_idle || c.active()).collect();
        rows.sort_by(|a, b| b.1.rate().total_cmp(&a.1.rate()).then(b.1.total_bytes.cmp(&a.1.total_bytes)));

        let total_now = self.total_history.back().copied().unwrap_or(0.0);
        let detail = format!("{} open, {}", self.connections.len(), ui_util::format_bps(total_now));
        let mut show_total = false;
        let has_selection = self.selected.is_some();
        ui_util::header(ui, "Connections", &detail, |ui| {
            if has_selection && ui_util::icon_button(ui, Icon::Pulse, "Show total", None).clicked() {
                show_total = true;
            }
            ui_util::chip(ui, &mut self.hide_idle, "Active only");
        });
        if show_total {
            self.selected = None;
        }
        if !managed {
            ui_util::hint(ui, "Choose “Managed, stay connected” and press Start to watch live connections.");
        }
        ui.add_space(8.0);

        let selected = self.selected.and_then(|k| self.connections.get(&k).map(|c| (k, c)));
        let (title, history) = match selected {
            Some((k, c)) => (format!("{}, {} → {}", c.app, k.local, k.remote), &c.history),
            None => ("All traffic".to_string(), &self.total_history),
        };
        ui.label(RichText::new(title).color(MUTED));
        ui_util::rate_chart(ui, history, 150.0, ACCENT);
        ui.add_space(14.0);

        let mut clicked = None;
        let muted = |text: String| RichText::new(text).color(MUTED);
        TableBuilder::new(ui)
            .id_salt("connections")
            .sense(Sense::click())
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::auto().at_least(150.0).clip(true))
            .column(Column::exact(44.0))
            .column(Column::auto().at_least(300.0).clip(true))
            .column(Column::remainder().at_least(180.0).clip(true))
            .column(Column::auto().at_least(120.0))
            .column(Column::auto().at_least(150.0).clip(true))
            .column(Column::exact(86.0))
            .column(Column::exact(96.0))
            .column(Column::exact(76.0))
            .header(24.0, |mut header| {
                for h in ["Application", "Proto", "Local → remote", "Remote host", "Service", "Location", "Rate", "Last 60 s", "Total"] {
                    header.col(|ui| ui_util::column_header(ui, h));
                }
            })
            .body(|body| {
                body.rows(28.0, rows.len(), |mut row| {
                    let (key, c) = rows[row.index()];
                    row.set_selected(self.selected == Some(*key));
                    row.col(|ui| {
                        let app = if c.app.is_empty() { "unknown".to_string() } else { c.app.clone() };
                        ui.add(egui::Label::new(app).truncate().selectable(false)).on_hover_text(format!("PID {}", c.pid));
                    });
                    row.col(|ui| {
                        ui.label(muted(if key.protocol == 6 { "TCP".into() } else { "UDP".into() }));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(muted(format!("{} → {}", key.local, key.remote)).monospace()).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(self.host_name(key.remote.ip())).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        let service = ports::service(key.remote.port(), key.protocol)
                            .map(|s| format!("{s} ({})", key.remote.port()))
                            .or_else(|| ports::service(key.local.port(), key.protocol).map(|s| format!("{s} (local {})", key.local.port())))
                            .unwrap_or_else(|| key.remote.port().to_string());
                        ui.label(muted(service));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(muted(self.location(key.remote.ip()))).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(ui_util::format_bps(c.rate())).monospace().color(if c.active() { TEXT } else { MUTED }));
                    });
                    row.col(|ui| ui_util::sparkline(ui, &c.history, if c.active() { GREEN } else { MUTED }));
                    row.col(|ui| {
                        ui.label(muted(ui_util::format_bytes(c.total_bytes)).monospace());
                    });
                    if row.response().clicked() {
                        clicked = Some(*key);
                    }
                });
            });
        if clicked.is_some() {
            self.selected = clicked;
        }
    }
}
