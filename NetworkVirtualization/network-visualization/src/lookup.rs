use std::ffi::CStr;
use std::mem::{size_of, zeroed};
use std::net::IpAddr;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui;

use crate::Event;
use crate::geo;

pub struct Lookups {
    geo: Sender<IpAddr>,
    reverse: Sender<IpAddr>,
}

impl Lookups {
    pub fn start(events: Sender<Event>, ctx: egui::Context) -> Lookups {
        let (geo_tx, geo_rx) = mpsc::channel();
        let (reverse_tx, reverse_rx) = mpsc::channel();
        let (e, c) = (events.clone(), ctx.clone());
        thread::spawn(move || geo_worker(geo_rx, e, c));
        thread::spawn(move || reverse_worker(reverse_rx, events, ctx));
        Lookups { geo: geo_tx, reverse: reverse_tx }
    }

    pub fn geolocate(&self, ip: IpAddr) {
        let _ = self.geo.send(ip);
    }

    pub fn reverse_dns(&self, ip: IpAddr) {
        let _ = self.reverse.send(ip);
    }
}

fn geo_worker(requests: Receiver<IpAddr>, events: Sender<Event>, ctx: egui::Context) {
    for ip in requests {
        let (result, wait) = geo::query(ip);
        if events.send(Event::Geo(ip, result)).is_err() {
            return;
        }
        ctx.request_repaint();
        if let Some(w) = wait {
            thread::sleep(w);
        }
    }
}

fn reverse_worker(requests: Receiver<IpAddr>, events: Sender<Event>, ctx: egui::Context) {
    for ip in requests {
        if events.send(Event::Reverse(ip, reverse(ip))).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

pub fn reverse(ip: IpAddr) -> Option<String> {
    let mut host = [0 as libc::c_char; 1025];
    let rc = unsafe {
        match ip {
            IpAddr::V4(a) => {
                let mut sa: libc::sockaddr_in = zeroed();
                sa.sin_len = size_of::<libc::sockaddr_in>() as u8;
                sa.sin_family = libc::AF_INET as u8;
                sa.sin_addr.s_addr = u32::from_ne_bytes(a.octets());
                libc::getnameinfo(
                    &sa as *const _ as *const libc::sockaddr,
                    size_of::<libc::sockaddr_in>() as libc::socklen_t,
                    host.as_mut_ptr(),
                    host.len() as libc::socklen_t,
                    std::ptr::null_mut(),
                    0,
                    libc::NI_NAMEREQD,
                )
            }
            IpAddr::V6(a) => {
                let mut sa: libc::sockaddr_in6 = zeroed();
                sa.sin6_len = size_of::<libc::sockaddr_in6>() as u8;
                sa.sin6_family = libc::AF_INET6 as u8;
                sa.sin6_addr.s6_addr = a.octets();
                libc::getnameinfo(
                    &sa as *const _ as *const libc::sockaddr,
                    size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                    host.as_mut_ptr(),
                    host.len() as libc::socklen_t,
                    std::ptr::null_mut(),
                    0,
                    libc::NI_NAMEREQD,
                )
            }
        }
    };
    if rc != 0 {
        return None;
    }
    Some(unsafe { CStr::from_ptr(host.as_ptr()) }.to_string_lossy().into_owned())
}

pub fn is_local_scope(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            o[0] == 0
                || o[0] == 10
                || o[0] == 127
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 169 && o[1] == 254)
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || o[0] >= 224
        }
        IpAddr::V6(a) => {
            let first = a.segments()[0];
            a.is_loopback() || a.is_unspecified() || first & 0xFFC0 == 0xFE80 || first & 0xFE00 == 0xFC00 || first & 0xFF00 == 0xFF00
        }
    }
}
