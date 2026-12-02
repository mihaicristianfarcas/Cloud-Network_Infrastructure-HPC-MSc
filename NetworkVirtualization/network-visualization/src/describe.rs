use std::net::IpAddr;

use crate::bytes::{ascii_text, fmt_mac};
use crate::dns::{self, DnsData, DnsMessage};
use crate::ieee80211::{MacHeader, Management, TYPE_CONTROL, freq_to_channel};
use crate::oui;
use crate::packet::{Arp, Decoded, Ethernet, Icmp, Ipv4, Ipv6, LlcSnap, Network, Tcp, Transport, Udp};
use crate::ports;
use crate::radiotap::{FLAG_BAD_FCS, Radiotap};
use crate::security::{self, CipherInfo};

pub type Fields = Vec<(&'static str, String)>;

#[derive(Clone, Default)]
pub struct Summary {
    pub source: String,
    pub destination: String,
    pub protocol: String,
    pub info: String,
}

const RADIOTAP_FLAGS: [(u16, &str); 8] = [
    (0x01, "CFP"),
    (0x02, "short preamble"),
    (0x04, "WEP"),
    (0x08, "fragmented"),
    (0x10, "FCS at end"),
    (0x20, "data pad"),
    (0x40, "bad FCS"),
    (0x80, "short GI"),
];

const CHANNEL_FLAGS: [(u16, &str); 8] = [
    (0x0010, "turbo"),
    (0x0020, "CCK"),
    (0x0040, "OFDM"),
    (0x0080, "2 GHz"),
    (0x0100, "5 GHz"),
    (0x0200, "passive"),
    (0x0400, "dynamic CCK-OFDM"),
    (0x0800, "GFSK"),
];

const FRAME_CONTROL_FLAGS: [(u16, &str); 8] = [
    (0x01, "ToDS"),
    (0x02, "FromDS"),
    (0x04, "more fragments"),
    (0x08, "retry"),
    (0x10, "power management"),
    (0x20, "more data"),
    (0x40, "protected"),
    (0x80, "+HTC/order"),
];

const CAPABILITY_FLAGS: [(u16, &str); 8] = [
    (0x0001, "ESS"),
    (0x0002, "IBSS"),
    (0x0010, "privacy"),
    (0x0020, "short preamble"),
    (0x0100, "spectrum management"),
    (0x0200, "QoS"),
    (0x0400, "short slot time"),
    (0x1000, "radio measurement"),
];

const TCP_FLAGS: [(u16, &str); 9] = [
    (0x100, "NS"),
    (0x080, "CWR"),
    (0x040, "ECE"),
    (0x020, "URG"),
    (0x010, "ACK"),
    (0x008, "PSH"),
    (0x004, "RST"),
    (0x002, "SYN"),
    (0x001, "FIN"),
];

fn flag_names(value: u16, table: &[(u16, &str)]) -> String {
    let names: Vec<&str> = table.iter().filter(|(bit, _)| value & bit != 0).map(|(_, n)| *n).collect();
    names.join(", ")
}

fn with_flags(value: u16, width: usize, table: &[(u16, &str)]) -> String {
    let names = flag_names(value, table);
    if names.is_empty() { format!("0x{value:0width$x}") } else { format!("0x{value:0width$x} [{names}]") }
}

fn mac_with_vendor(m: &[u8; 6]) -> String {
    format!("{} ({})", fmt_mac(m), oui::vendor_short(m))
}

fn endpoint(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V6(_) => format!("[{ip}]:{port}"),
        IpAddr::V4(_) => format!("{ip}:{port}"),
    }
}

fn port_text(port: u16, protocol: u8) -> String {
    match ports::service(port, protocol) {
        Some(name) => format!("{port} ({name})"),
        None => port.to_string(),
    }
}

pub fn protocol_name(p: u8) -> &'static str {
    match p {
        0 => "Hop-by-Hop options",
        1 => "ICMP",
        2 => "IGMP",
        6 => "TCP",
        17 => "UDP",
        41 => "IPv6 encapsulation",
        43 => "Routing header",
        44 => "Fragment header",
        47 => "GRE",
        50 => "ESP",
        51 => "AH",
        58 => "ICMPv6",
        59 => "No next header",
        60 => "Destination options",
        _ => "unknown",
    }
}

fn ethertype_name(t: u16) -> &'static str {
    match t {
        0x0800 => "IPv4",
        0x0806 => "ARP",
        0x86DD => "IPv6",
        0x8100 => "802.1Q VLAN",
        0x888E => "EAPOL (802.1X)",
        0x88CC => "LLDP",
        _ => "unknown",
    }
}

fn icmp_name(i: &Icmp) -> String {
    let name = match (i.v6, i.icmp_type) {
        (false, 0) => "Echo reply",
        (false, 3) => "Destination unreachable",
        (false, 5) => "Redirect",
        (false, 8) => "Echo request",
        (false, 11) => "Time exceeded",
        (true, 1) => "Destination unreachable",
        (true, 2) => "Packet too big",
        (true, 3) => "Time exceeded",
        (true, 128) => "Echo request",
        (true, 129) => "Echo reply",
        (true, 133) => "Router solicitation",
        (true, 134) => "Router advertisement",
        (true, 135) => "Neighbor solicitation",
        (true, 136) => "Neighbor advertisement",
        _ => "other",
    };
    format!("{name} (type {}, code {})", i.icmp_type, i.code)
}

fn dns_data(d: &DnsData) -> String {
    match d {
        DnsData::A(ip) => ip.to_string(),
        DnsData::Aaaa(ip) => ip.to_string(),
        DnsData::Name(n) => n.clone(),
        DnsData::Raw(n) => format!("{n} bytes"),
    }
}

fn dns_summary(d: &DnsMessage) -> String {
    let question = d.questions.first().map(|q| format!("{} {}", dns::type_name(q.qtype), q.name)).unwrap_or_default();
    if d.response {
        let answers: Vec<String> = d.answers.iter().map(|a| dns_data(&a.data)).collect();
        format!("Response {question} → {}", answers.join(", "))
    } else {
        format!("Query {question}")
    }
}

pub fn summary(p: &Decoded, data: &[u8]) -> Summary {
    let mut s = Summary::default();

    if let Some(w) = &p.wifi {
        s.source = w.source().map(|m| fmt_mac(&m)).unwrap_or_default();
        s.destination = w.destination().map(|m| fmt_mac(&m)).unwrap_or_default();
        s.protocol = "802.11".into();
        s.info = w.kind().to_string();
        if let Some(m) = &p.management {
            s.info = format!("{} SSID={}", w.kind(), m.ssid().unwrap_or_else(|| "<hidden>".into()));
            if let Some(ch) = m.elements.ds_channel {
                s.info.push_str(&format!(" ch={ch}"));
            }
        }
        if w.protected() {
            s.info.push_str(" [encrypted]");
        }
    }

    if let Some(e) = &p.ethernet {
        s.source = fmt_mac(&e.source);
        s.destination = fmt_mac(&e.destination);
        s.protocol = "Ethernet".into();
        s.info = format!("EtherType 0x{:04x}", e.ethertype);
    }

    match &p.network {
        Some(Network::Ipv4(h)) => {
            s.source = h.source.to_string();
            s.destination = h.destination.to_string();
            s.protocol = "IPv4".into();
            s.info = format!("protocol {} ({})", h.protocol, protocol_name(h.protocol));
        }
        Some(Network::Ipv6(h)) => {
            s.source = h.source.to_string();
            s.destination = h.destination.to_string();
            s.protocol = "IPv6".into();
            s.info = format!("next header {} ({})", h.protocol, protocol_name(h.protocol));
        }
        Some(Network::Arp(a)) => {
            s.protocol = "ARP".into();
            s.info = if a.operation == 1 {
                format!("Who has {}? Tell {}", a.target_ip, a.sender_ip)
            } else {
                format!("{} is at {}", a.sender_ip, fmt_mac(&a.sender_mac))
            };
        }
        Some(Network::Other(t)) => s.protocol = ethertype_name(*t).into(),
        None => {}
    }

    if let Some((src, dst)) = p.ips() {
        match &p.transport {
            Some(Transport::Tcp(t)) => {
                s.source = endpoint(src, t.source_port);
                s.destination = endpoint(dst, t.destination_port);
                s.protocol = "TCP".into();
                s.info = format!(
                    "{} → {} [{}] Seq={} Ack={} Win={} Len={}",
                    t.source_port,
                    t.destination_port,
                    flag_names(t.flags, &TCP_FLAGS),
                    t.sequence,
                    t.acknowledgment,
                    t.window,
                    p.payload.len()
                );
                if p.is_http() {
                    s.protocol = "HTTP".into();
                    s.info = ascii_text(&data[p.payload.clone()]).lines().next().unwrap_or("").to_string();
                }
            }
            Some(Transport::Udp(u)) => {
                s.source = endpoint(src, u.source_port);
                s.destination = endpoint(dst, u.destination_port);
                s.protocol = "UDP".into();
                s.info = format!("{} → {} Len={}", u.source_port, u.destination_port, u.length);
                if let Some(d) = &p.dns {
                    s.protocol = "DNS".into();
                    s.info = dns_summary(d);
                }
            }
            Some(Transport::Icmp(i)) => {
                s.protocol = if i.v6 { "ICMPv6".into() } else { "ICMP".into() };
                s.info = icmp_name(i);
            }
            Some(Transport::Fragment) => s.info = "IP fragment (no transport header)".into(),
            Some(Transport::Other(_)) | None => {}
        }
    }

    if s.info.is_empty()
        && let Some(n) = &p.note
    {
        s.info = n.clone();
    }
    if p.radiotap.as_ref().is_some_and(|r| r.has_flag(FLAG_BAD_FCS)) {
        s.info = format!("[bad FCS] {}", s.info);
    }
    s
}

pub fn sections(p: &Decoded, data: &[u8]) -> Vec<(String, Fields)> {
    let mut v: Vec<(String, Fields)> = vec![("Frame".into(), vec![("Captured length", format!("{} bytes", data.len()))])];
    if let Some(r) = &p.radiotap {
        v.push(("Radiotap header".into(), radiotap_fields(r)));
    }
    if let Some(w) = &p.wifi {
        v.push(("IEEE 802.11 MAC header".into(), mac_fields(w)));
    }
    if let Some(m) = &p.management {
        v.push(("802.11 management frame body".into(), management_fields(m)));
    }
    if let Some(e) = &p.ethernet {
        v.push(("Ethernet II header".into(), ethernet_fields(e)));
    }
    if let Some(l) = &p.llc {
        v.push(("LLC / SNAP header".into(), llc_fields(l)));
    }
    match &p.network {
        Some(Network::Ipv4(h)) => v.push(("IPv4 header".into(), ipv4_fields(h))),
        Some(Network::Ipv6(h)) => v.push(("IPv6 header".into(), ipv6_fields(h))),
        Some(Network::Arp(a)) => v.push(("ARP".into(), arp_fields(a))),
        Some(Network::Other(t)) => v.push(("Network layer".into(), vec![("EtherType", format!("0x{t:04x} ({})", ethertype_name(*t)))])),
        None => {}
    }
    match &p.transport {
        Some(Transport::Tcp(t)) => v.push(("TCP header".into(), tcp_fields(t, p.payload.len()))),
        Some(Transport::Udp(u)) => v.push(("UDP header".into(), udp_fields(u))),
        Some(Transport::Icmp(i)) => v.push(("ICMP header".into(), icmp_fields(i))),
        _ => {}
    }
    if let Some(d) = &p.dns {
        v.push(("DNS message".into(), dns_fields(d)));
    }
    if let Some(n) = &p.note {
        v.push(("Note".into(), vec![("", n.clone())]));
    }
    v
}

fn radiotap_fields(r: &Radiotap) -> Fields {
    let mut f: Fields = vec![
        ("Version", r.version.to_string()),
        ("Header length", format!("{} bytes", r.length)),
        ("Present bitmasks", r.present.iter().map(|w| format!("0x{w:08x}")).collect::<Vec<_>>().join(" ")),
    ];
    if let Some(t) = r.tsft {
        f.push(("TSFT (MAC timestamp)", format!("{t} µs")));
    }
    if let Some(flags) = r.flags {
        f.push(("Flags", with_flags(flags as u16, 2, &RADIOTAP_FLAGS)));
    }
    if let Some(rate) = r.rate {
        f.push(("Data rate", format!("{:.1} Mb/s", rate as f32 / 2.0)));
    }
    if let Some(freq) = r.frequency {
        let channel = freq_to_channel(freq).map(|c| c.to_string()).unwrap_or_else(|| "?".into());
        f.push(("Channel frequency", format!("{freq} MHz (channel {channel})")));
    }
    if let Some(cf) = r.channel_flags {
        f.push(("Channel flags", with_flags(cf, 4, &CHANNEL_FLAGS)));
    }
    if let Some(s) = r.signal {
        f.push(("Antenna signal", format!("{s} dBm")));
    }
    if let Some(n) = r.noise {
        f.push(("Antenna noise", format!("{n} dBm")));
    }
    if let Some(a) = r.antenna {
        f.push(("Antenna index", a.to_string()));
    }
    f
}

fn mac_fields(w: &MacHeader) -> Fields {
    let mut f: Fields = vec![
        ("Protocol version", w.version.to_string()),
        ("Type / subtype", format!("{} / {} = {}", w.frame_type, w.subtype, w.kind())),
        ("Flags", with_flags(w.flags as u16, 2, &FRAME_CONTROL_FLAGS)),
        ("Duration / ID", w.duration.to_string()),
        ("Address 1", mac_with_vendor(&w.addr1)),
    ];
    if let Some(a) = w.addr2 {
        f.push(("Address 2", mac_with_vendor(&a)));
    }
    if let Some(a) = w.addr3 {
        f.push(("Address 3", mac_with_vendor(&a)));
    }
    if let Some(a) = w.addr4 {
        f.push(("Address 4", mac_with_vendor(&a)));
    }
    if w.frame_type == TYPE_CONTROL {
        f.push(("Receiver (RA)", mac_with_vendor(&w.addr1)));
        if let Some(a) = w.addr2 {
            f.push(("Transmitter (TA)", mac_with_vendor(&a)));
        }
    } else {
        if let Some(a) = w.destination() {
            f.push(("Destination (DA)", mac_with_vendor(&a)));
        }
        if let Some(a) = w.source() {
            f.push(("Source (SA)", mac_with_vendor(&a)));
        }
        if let Some(a) = w.bssid() {
            f.push(("BSSID", mac_with_vendor(&a)));
        }
    }
    if let Some(s) = w.sequence {
        f.push(("Sequence number", (s >> 4).to_string()));
        f.push(("Fragment number", (s & 0x0F).to_string()));
    }
    if let Some(q) = w.qos {
        f.push(("QoS control", format!("0x{q:04x} (TID {})", q & 0x0F)));
    }
    f.push(("Header length", format!("{} bytes", w.length)));
    f
}

fn cipher_text(c: &CipherInfo) -> String {
    let pairwise: Vec<String> = c.pairwise.iter().map(security::cipher_name).collect();
    let akm: Vec<String> = c.akm.iter().map(security::akm_name).collect();
    let mut text = format!(
        "version {}, group {}, pairwise {}, AKM {}",
        c.version,
        c.group.map(|g| security::cipher_name(&g)).unwrap_or_else(|| "-".into()),
        pairwise.join("+"),
        akm.join("+")
    );
    if let Some(cap) = c.capabilities {
        text.push_str(&format!(", capabilities 0x{cap:04x}"));
    }
    text
}

fn management_fields(m: &Management) -> Fields {
    let mut f = Fields::new();
    if let Some(t) = m.timestamp {
        f.push(("Timestamp", format!("{t} µs")));
    }
    if let Some(i) = m.interval {
        f.push(("Beacon interval", format!("{i} TU ({:.1} ms)", i as f32 * 1.024)));
    }
    if let Some(c) = m.capability {
        f.push(("Capability information", with_flags(c, 4, &CAPABILITY_FLAGS)));
    }
    f.push(("SSID", m.ssid().unwrap_or_else(|| "<hidden>".into())));
    let e = &m.elements;
    if !e.rates.is_empty() {
        let rates: Vec<String> = e.rates.iter().map(|r| format!("{}", *r as f32 / 2.0)).collect();
        f.push(("Supported rates", format!("{} Mb/s", rates.join(" "))));
    }
    if let Some(c) = e.ds_channel {
        f.push(("DS parameter set", format!("channel {c}")));
    }
    if let Some(c) = e.ht_primary {
        f.push(("HT operation", format!("primary channel {c}")));
    }
    if let Some(c) = &e.country {
        f.push(("Country", c.clone()));
    }
    if let Some(r) = &e.rsn {
        f.push(("RSN element (48)", cipher_text(r)));
    }
    if let Some(w) = &e.wpa {
        f.push(("WPA vendor element (221)", cipher_text(w)));
    }
    if m.capability.is_some() {
        f.push(("Security", m.security()));
        f.push(("Wi-Fi standard", m.standard().to_string()));
        f.push(("Channel width", format!("{} MHz", m.channel_width())));
    }
    let list: Vec<String> = e.list.iter().map(|(id, len)| format!("{id}({len})")).collect();
    f.push(("Information elements id(len)", list.join(" ")));
    f
}

fn ethernet_fields(e: &Ethernet) -> Fields {
    let mut f: Fields = vec![("Destination", mac_with_vendor(&e.destination)), ("Source", mac_with_vendor(&e.source))];
    if let Some(v) = e.vlan {
        f.push(("VLAN ID", v.to_string()));
    }
    f.push(("EtherType", format!("0x{:04x} ({})", e.ethertype, ethertype_name(e.ethertype))));
    f.push(("Why Ethernet?", "in Managed mode macOS hands Wi-Fi frames to BPF already converted to Ethernet II".into()));
    f
}

fn llc_fields(l: &LlcSnap) -> Fields {
    vec![
        ("DSAP", format!("0x{:02x}", l.dsap)),
        ("SSAP", format!("0x{:02x}", l.ssap)),
        ("Control", format!("0x{:02x}", l.control)),
        ("OUI", format!("{:02x}:{:02x}:{:02x}", l.oui[0], l.oui[1], l.oui[2])),
        ("EtherType", format!("0x{:04x} ({})", l.ethertype, ethertype_name(l.ethertype))),
    ]
}

fn ipv4_fields(h: &Ipv4) -> Fields {
    let mut flags = Vec::new();
    if h.flags & 0b010 != 0 {
        flags.push("DF");
    }
    if h.flags & 0b001 != 0 {
        flags.push("MF");
    }
    vec![
        ("Version", "4".into()),
        ("Header length", format!("{} bytes (IHL {})", h.header_length, h.header_length / 4)),
        ("DSCP", h.dscp.to_string()),
        ("ECN", h.ecn.to_string()),
        ("Total length", format!("{} bytes", h.total_length)),
        ("Identification", format!("0x{:04x} ({})", h.identification, h.identification)),
        ("Flags", format!("0b{:03b} [{}]", h.flags, flags.join(", "))),
        ("Fragment offset", format!("{} ({} bytes)", h.fragment_offset, h.fragment_offset as u32 * 8)),
        ("Time to live", h.ttl.to_string()),
        ("Protocol", format!("{} ({})", h.protocol, protocol_name(h.protocol))),
        ("Header checksum", format!("0x{:04x} [{}]", h.checksum, if h.checksum_valid { "valid" } else { "invalid" })),
        ("Source address", h.source.to_string()),
        ("Destination address", h.destination.to_string()),
        ("Options", if h.options.is_empty() { "none".into() } else { format!("{} bytes", h.options.len()) }),
    ]
}

fn ipv6_fields(h: &Ipv6) -> Fields {
    let extensions: Vec<String> = h.extension_headers.iter().map(|e| format!("{e} ({})", protocol_name(*e))).collect();
    vec![
        ("Version", "6".into()),
        ("Traffic class", format!("0x{:02x} (DSCP {}, ECN {})", h.traffic_class, h.traffic_class >> 2, h.traffic_class & 0x03)),
        ("Flow label", format!("0x{:05x}", h.flow_label)),
        ("Payload length", format!("{} bytes", h.payload_length)),
        ("Next header", format!("{} ({})", h.next_header, protocol_name(h.next_header))),
        ("Hop limit", h.hop_limit.to_string()),
        ("Source address", h.source.to_string()),
        ("Destination address", h.destination.to_string()),
        ("Extension headers", if extensions.is_empty() { "none".into() } else { extensions.join(", ") }),
        ("Upper-layer protocol", format!("{} ({})", h.protocol, protocol_name(h.protocol))),
    ]
}

fn arp_fields(a: &Arp) -> Fields {
    vec![
        ("Operation", format!("{} ({})", a.operation, if a.operation == 1 { "request" } else { "reply" })),
        ("Sender MAC", mac_with_vendor(&a.sender_mac)),
        ("Sender IP", a.sender_ip.to_string()),
        ("Target MAC", mac_with_vendor(&a.target_mac)),
        ("Target IP", a.target_ip.to_string()),
    ]
}

fn tcp_fields(t: &Tcp, payload: usize) -> Fields {
    vec![
        ("Source port", port_text(t.source_port, 6)),
        ("Destination port", port_text(t.destination_port, 6)),
        ("Sequence number", t.sequence.to_string()),
        ("Acknowledgment number", t.acknowledgment.to_string()),
        ("Data offset", format!("{} bytes ({} words)", t.data_offset, t.data_offset / 4)),
        ("Flags", with_flags(t.flags, 3, &TCP_FLAGS)),
        ("Window", t.window.to_string()),
        ("Checksum", format!("0x{:04x}", t.checksum)),
        ("Urgent pointer", t.urgent_pointer.to_string()),
        ("Options", if t.options.is_empty() { "none".into() } else { t.options.join(", ") }),
        ("Payload length", format!("{payload} bytes")),
    ]
}

fn udp_fields(u: &Udp) -> Fields {
    vec![
        ("Source port", port_text(u.source_port, 17)),
        ("Destination port", port_text(u.destination_port, 17)),
        ("Length", format!("{} bytes", u.length)),
        ("Checksum", format!("0x{:04x}", u.checksum)),
    ]
}

fn icmp_fields(i: &Icmp) -> Fields {
    vec![("Type", icmp_name(i)), ("Checksum", format!("0x{:04x}", i.checksum))]
}

fn dns_fields(d: &DnsMessage) -> Fields {
    let mut f: Fields = vec![
        ("Transaction ID", format!("0x{:04x}", d.id)),
        ("Type", if d.response { "Response".into() } else { "Query".into() }),
        ("Opcode", d.opcode.to_string()),
        ("Response code", d.rcode.to_string()),
    ];
    for q in &d.questions {
        f.push(("Question", format!("{} ({})", q.name, dns::type_name(q.qtype))));
    }
    for a in &d.answers {
        f.push(("Answer", format!("{} {} → {} (TTL {} s)", a.name, dns::type_name(a.rtype), dns_data(&a.data), a.ttl)));
    }
    f
}
