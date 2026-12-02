use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eframe::egui;
use libproc::libproc::bsd_info::BSDInfo;
use libproc::libproc::file_info::{ListFDs, ProcFDType, pidfdinfo};
use libproc::libproc::net_info::{InSIAddr, InSockInfo, SocketFDInfo, SocketInfoKind};
use libproc::libproc::proc_pid::{listpidinfo, name, pidinfo, pidpath};
use libproc::processes::{ProcFilter, pids_by_type};

use crate::Event;

const REFRESH: Duration = Duration::from_secs(1);
const INI_IPV4: u8 = 0x1;

#[derive(Clone, Debug)]
pub struct SocketEntry {
    pub protocol: u8,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub pid: i32,
    pub app: String,
    pub state: &'static str,
}

fn tcp_state(s: i32) -> &'static str {
    match s {
        0 => "CLOSED",
        1 => "LISTEN",
        2 => "SYN_SENT",
        3 => "SYN_RECEIVED",
        4 => "ESTABLISHED",
        5 => "CLOSE_WAIT",
        6 => "FIN_WAIT_1",
        7 => "CLOSING",
        8 => "LAST_ACK",
        9 => "FIN_WAIT_2",
        10 => "TIME_WAIT",
        _ => "?",
    }
}

fn address(a: &InSIAddr, v4: bool, port: i32) -> SocketAddr {
    let port = u16::from_be(port as u16);
    let ip = unsafe {
        if v4 {
            IpAddr::V4(Ipv4Addr::from(u32::from_be(a.ina_46.i46a_addr4.s_addr)))
        } else {
            let v6 = Ipv6Addr::from(a.ina_6.s6_addr);
            match v6.to_ipv4_mapped() {
                Some(v4) => IpAddr::V4(v4),
                None => IpAddr::V6(v6),
            }
        }
    };
    SocketAddr::new(ip, port)
}

fn parse_socket(s: &SocketFDInfo) -> Option<(u8, InSockInfo, &'static str)> {
    let kind = s.psi.soi_kind;
    unsafe {
        if kind == SocketInfoKind::Tcp as i32 {
            let tcp = s.psi.soi_proto.pri_tcp;
            Some((6, tcp.tcpsi_ini, tcp_state(tcp.tcpsi_state)))
        } else if kind == SocketInfoKind::In as i32 && s.psi.soi_protocol == 17 {
            Some((17, s.psi.soi_proto.pri_in, ""))
        } else {
            None
        }
    }
}

pub fn app_name(pid: i32) -> String {
    if let Ok(path) = pidpath(pid) {
        if let Some(end) = path.find(".app/") {
            let start = path[..end].rfind('/').map(|i| i + 1).unwrap_or(0);
            return path[start..end].to_string();
        }
        if let Some(last) = path.rsplit('/').next().filter(|s| !s.is_empty()) {
            return last.to_string();
        }
    }
    name(pid).unwrap_or_else(|_| format!("pid {pid}"))
}

pub fn snapshot() -> Vec<SocketEntry> {
    let mut out = Vec::new();
    let mut names: HashMap<i32, String> = HashMap::new();
    let Ok(pids) = pids_by_type(ProcFilter::All) else { return out };
    for pid in pids {
        let pid = pid as i32;
        let Ok(info) = pidinfo::<BSDInfo>(pid, 0) else { continue };
        let Ok(fds) = listpidinfo::<ListFDs>(pid, info.pbi_nfiles as usize) else { continue };
        for fd in fds {
            if !matches!(ProcFDType::from(fd.proc_fdtype), ProcFDType::Socket) {
                continue;
            }
            let Ok(socket) = pidfdinfo::<SocketFDInfo>(pid, fd.proc_fd) else { continue };
            let Some((protocol, ini, state)) = parse_socket(&socket) else { continue };
            let v4 = ini.insi_vflag & INI_IPV4 != 0;
            out.push(SocketEntry {
                protocol,
                local: address(&ini.insi_laddr, v4, ini.insi_lport),
                remote: address(&ini.insi_faddr, v4, ini.insi_fport),
                pid,
                app: names.entry(pid).or_insert_with(|| app_name(pid)).clone(),
                state,
            });
        }
    }
    out
}

pub struct SocketMonitor {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SocketMonitor {
    pub fn start(events: Sender<Event>, ctx: egui::Context) -> SocketMonitor {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                if events.send(Event::Sockets(snapshot())).is_err() {
                    break;
                }
                ctx.request_repaint();
                thread::park_timeout(REFRESH);
            }
        });
        SocketMonitor { stop, thread: Some(thread) }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
