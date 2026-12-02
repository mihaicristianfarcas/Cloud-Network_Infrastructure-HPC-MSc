use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eframe::egui;
use pcap::Linktype;

use crate::Event;
use crate::packet::{self, Decoded};
use crate::wlan::Radio;

pub const HOP_CHANNELS: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
pub const DWELL: Duration = Duration::from_millis(300);
const READ_TIMEOUT_MS: i32 = 250;

pub static WIFI_DISCONNECTED_BY_US: AtomicBool = AtomicBool::new(false);

pub fn restore_wifi() -> Result<(), String> {
    if !WIFI_DISCONNECTED_BY_US.swap(false, Ordering::SeqCst) {
        return Ok(());
    }
    Radio::open().ok_or_else(|| "no Wi-Fi interface".to_string())?.power_cycle()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    MonitorHopping,
    MonitorFixed(u8),
    Managed,
}

impl Mode {
    pub fn is_monitor(&self) -> bool {
        !matches!(self, Mode::Managed)
    }

    pub fn label(&self) -> String {
        match self {
            Mode::MonitorHopping => "Monitor (channel hopping 1-13)".into(),
            Mode::MonitorFixed(ch) => format!("Monitor (fixed channel {ch})"),
            Mode::Managed => "Managed".into(),
        }
    }
}

pub struct CapturedPacket {
    pub time: f64,
    pub wire_length: u32,
    pub data: Vec<u8>,
    pub decoded: Decoded,
}

pub struct Capture {
    pub mode: Mode,
    pub channel: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start(interface: String, mode: Mode, events: Sender<Event>, ctx: egui::Context) -> Capture {
        let stop = Arc::new(AtomicBool::new(false));
        let channel = Arc::new(AtomicU8::new(0));
        let (s, c) = (stop.clone(), channel.clone());
        let thread = thread::spawn(move || capture_loop(interface, mode, s, c, events, ctx));
        Capture { mode, channel, stop, thread: Some(thread) }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn capture_loop(interface: String, mode: Mode, stop: Arc<AtomicBool>, channel: Arc<AtomicU8>, events: Sender<Event>, ctx: egui::Context) {
    if mode.is_monitor()
        && let Some(r) = Radio::open()
    {
        WIFI_DISCONNECTED_BY_US.store(true, Ordering::SeqCst);
        r.disassociate();
    }
    run_capture(interface, mode, &stop, &channel, &events, &ctx);
    if let Err(e) = restore_wifi() {
        let _ = events.send(Event::CaptureError(format!("Could not turn Wi-Fi back on: {e}")));
        ctx.request_repaint();
    }
}

fn run_capture(interface: String, mode: Mode, stop: &Arc<AtomicBool>, channel: &Arc<AtomicU8>, events: &Sender<Event>, ctx: &egui::Context) {
    let fail = |message: String| {
        let _ = events.send(Event::CaptureError(message));
        ctx.request_repaint();
    };

    let monitor = mode.is_monitor();
    let opened = pcap::Capture::from_device(interface.as_str()).and_then(|c| {
        c.rfmon(monitor)
            .promisc(true)
            .immediate_mode(true)
            .snaplen(65535)
            .buffer_size(8 << 20)
            .timeout(READ_TIMEOUT_MS)
            .open()
    });
    let mut cap = match opened {
        Ok(c) => c,
        Err(e) => return fail(format!("Cannot open {interface}: {e}")),
    };
    if monitor && let Err(e) = cap.set_datalink(Linktype(packet::LINKTYPE_RADIOTAP)) {
        return fail(format!("Radiotap link type not available on {interface}: {e}"));
    }
    let linktype = cap.get_datalink().0;

    let hopper = match mode {
        Mode::MonitorHopping => {
            let (s, c, x) = (stop.clone(), channel.clone(), ctx.clone());
            Some(thread::spawn(move || hop_loop(s, c, x)))
        }
        Mode::MonitorFixed(ch) => {
            match Radio::open().map(|r| r.set_channel(ch)) {
                Some(Ok(())) => channel.store(ch, Ordering::Relaxed),
                Some(Err(e)) => fail(e),
                None => fail("No Wi-Fi interface found".into()),
            }
            None
        }
        Mode::Managed => None,
    };

    let _ = events.send(Event::CaptureStarted { linktype });
    ctx.request_repaint();

    while !stop.load(Ordering::Relaxed) {
        match cap.next_packet() {
            Ok(p) => {
                let data = p.data.to_vec();
                let decoded = packet::decode(linktype, &data);
                let time = p.header.ts.tv_sec as f64 + p.header.ts.tv_usec as f64 / 1e6;
                let packet = CapturedPacket { time, wire_length: p.header.len, data, decoded };
                if events.send(Event::Packet(Box::new(packet))).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
            Err(pcap::Error::TimeoutExpired) => {}
            Err(e) => {
                fail(format!("Capture error: {e}"));
                break;
            }
        }
    }

    stop.store(true, Ordering::Relaxed);
    if let Some(h) = hopper {
        let _ = h.join();
    }
}

fn hop_loop(stop: Arc<AtomicBool>, channel: Arc<AtomicU8>, ctx: egui::Context) {
    let Some(radio) = Radio::open() else { return };
    while !stop.load(Ordering::Relaxed) {
        for ch in HOP_CHANNELS {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if radio.set_channel(ch).is_ok() {
                channel.store(ch, Ordering::Relaxed);
                ctx.request_repaint();
            }
            thread::sleep(DWELL);
        }
    }
}
