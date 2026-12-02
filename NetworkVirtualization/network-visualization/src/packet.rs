use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::Range;

use crate::bytes::{be16, be32, ipv4, ipv6, mac};
use crate::dns::{self, DnsMessage};
use crate::ieee80211::{self, MacHeader, Management, TYPE_DATA, TYPE_MANAGEMENT};
use crate::radiotap::{self, Radiotap};

pub const LINKTYPE_ETHERNET: i32 = 1;
pub const LINKTYPE_RADIOTAP: i32 = 127;

#[derive(Clone, Debug)]
pub struct Ethernet {
    pub destination: [u8; 6],
    pub source: [u8; 6],
    pub vlan: Option<u16>,
    pub ethertype: u16,
}

#[derive(Clone, Debug)]
pub struct LlcSnap {
    pub dsap: u8,
    pub ssap: u8,
    pub control: u8,
    pub oui: [u8; 3],
    pub ethertype: u16,
}

#[derive(Clone, Debug)]
pub struct Ipv4 {
    pub header_length: usize,
    pub dscp: u8,
    pub ecn: u8,
    pub total_length: u16,
    pub identification: u16,
    pub flags: u8,
    pub fragment_offset: u16,
    pub ttl: u8,
    pub protocol: u8,
    pub checksum: u16,
    pub checksum_valid: bool,
    pub source: Ipv4Addr,
    pub destination: Ipv4Addr,
    pub options: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Ipv6 {
    pub traffic_class: u8,
    pub flow_label: u32,
    pub payload_length: u16,
    pub next_header: u8,
    pub hop_limit: u8,
    pub source: Ipv6Addr,
    pub destination: Ipv6Addr,
    pub extension_headers: Vec<u8>,
    pub protocol: u8,
}

#[derive(Clone, Debug)]
pub struct Arp {
    pub operation: u16,
    pub sender_mac: [u8; 6],
    pub sender_ip: Ipv4Addr,
    pub target_mac: [u8; 6],
    pub target_ip: Ipv4Addr,
}

#[derive(Clone, Debug)]
pub struct Tcp {
    pub source_port: u16,
    pub destination_port: u16,
    pub sequence: u32,
    pub acknowledgment: u32,
    pub data_offset: usize,
    pub flags: u16,
    pub window: u16,
    pub checksum: u16,
    pub urgent_pointer: u16,
    pub options: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Udp {
    pub source_port: u16,
    pub destination_port: u16,
    pub length: u16,
    pub checksum: u16,
}

#[derive(Clone, Debug)]
pub struct Icmp {
    pub icmp_type: u8,
    pub code: u8,
    pub checksum: u16,
    pub v6: bool,
}

#[derive(Clone, Debug)]
pub enum Network {
    Ipv4(Ipv4),
    Ipv6(Ipv6),
    Arp(Arp),
    Other(u16),
}

#[derive(Clone, Debug)]
pub enum Transport {
    Tcp(Tcp),
    Udp(Udp),
    Icmp(Icmp),
    Fragment,
    Other(u8),
}

#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub radiotap: Option<Radiotap>,
    pub wifi: Option<MacHeader>,
    pub management: Option<Management>,
    pub ethernet: Option<Ethernet>,
    pub llc: Option<LlcSnap>,
    pub network: Option<Network>,
    pub transport: Option<Transport>,
    pub dns: Option<DnsMessage>,
    pub payload: Range<usize>,
    pub note: Option<String>,
}

impl Decoded {
    pub fn ips(&self) -> Option<(IpAddr, IpAddr)> {
        match &self.network {
            Some(Network::Ipv4(h)) => Some((IpAddr::V4(h.source), IpAddr::V4(h.destination))),
            Some(Network::Ipv6(h)) => Some((IpAddr::V6(h.source), IpAddr::V6(h.destination))),
            _ => None,
        }
    }

    pub fn ports(&self) -> Option<(u8, u16, u16)> {
        match &self.transport {
            Some(Transport::Tcp(t)) => Some((6, t.source_port, t.destination_port)),
            Some(Transport::Udp(u)) => Some((17, u.source_port, u.destination_port)),
            _ => None,
        }
    }

    pub fn ip_length(&self) -> Option<usize> {
        match &self.network {
            Some(Network::Ipv4(h)) => Some(h.total_length as usize),
            Some(Network::Ipv6(h)) => Some(40 + h.payload_length as usize),
            _ => None,
        }
    }

    pub fn is_http(&self) -> bool {
        matches!(&self.transport, Some(Transport::Tcp(t)) if t.source_port == 80 || t.destination_port == 80)
            && !self.payload.is_empty()
    }
}

pub fn decode(linktype: i32, d: &[u8]) -> Decoded {
    let mut out = Decoded { payload: d.len()..d.len(), ..Default::default() };
    match linktype {
        LINKTYPE_RADIOTAP => decode_radio(d, &mut out),
        LINKTYPE_ETHERNET => decode_ethernet(d, &mut out),
        other => out.note = Some(format!("Unsupported link type {other}")),
    }
    out
}

fn decode_radio(d: &[u8], out: &mut Decoded) {
    let Some(rt) = radiotap::parse(d) else {
        out.note = Some("Malformed Radiotap header".into());
        return;
    };
    let start = rt.length;
    let mut end = d.len();
    if rt.has_flag(radiotap::FLAG_FCS_AT_END) && end >= start + 4 {
        end -= 4;
    }
    if rt.has_flag(radiotap::FLAG_BAD_FCS) {
        out.note = Some("Bad FCS: the frame was corrupted over the air".into());
    }
    let padded = rt.has_flag(radiotap::FLAG_DATA_PAD);
    out.radiotap = Some(rt);

    let Some(header) = ieee80211::parse_header(&d[start..end]) else {
        out.note = Some("Truncated 802.11 header".into());
        return;
    };
    let header_length = if padded { header.length.div_ceil(4) * 4 } else { header.length };
    let body = (start + header_length).min(end);
    out.payload = body..end;

    if header.frame_type == TYPE_MANAGEMENT {
        out.management = ieee80211::parse_management(header.subtype, &d[body..end]);
    } else if header.frame_type == TYPE_DATA && header.protected() {
        out.note.get_or_insert("Encrypted payload: IP/TCP are not visible without the network key".into());
    } else if header.frame_type == TYPE_DATA && header.subtype & 0x04 == 0 {
        decode_llc(d, body, end, out);
    }
    out.wifi = Some(header);
}

fn decode_llc(d: &[u8], o: usize, end: usize, out: &mut Decoded) {
    let Some(h) = d.get(o..o + 8) else { return };
    if o + 8 > end || h[0] != 0xAA || h[1] != 0xAA || h[2] != 0x03 {
        return;
    }
    let ethertype = ((h[6] as u16) << 8) | h[7] as u16;
    out.llc = Some(LlcSnap { dsap: h[0], ssap: h[1], control: h[2], oui: [h[3], h[4], h[5]], ethertype });
    decode_ethertype(ethertype, d, o + 8, end, out);
}

fn decode_ethernet(d: &[u8], out: &mut Decoded) {
    let (Some(destination), Some(source), Some(mut ethertype)) = (mac(d, 0), mac(d, 6), be16(d, 12)) else {
        out.note = Some("Truncated Ethernet header".into());
        return;
    };
    let mut offset = 14;
    let mut vlan = None;
    if ethertype == 0x8100 {
        let (Some(tag), Some(inner)) = (be16(d, 14), be16(d, 16)) else { return };
        vlan = Some(tag & 0x0FFF);
        ethertype = inner;
        offset = 18;
    }
    out.ethernet = Some(Ethernet { destination, source, vlan, ethertype });
    decode_ethertype(ethertype, d, offset, d.len(), out);
}

fn decode_ethertype(ethertype: u16, d: &[u8], o: usize, end: usize, out: &mut Decoded) {
    out.payload = o.min(end)..end;
    match ethertype {
        0x0800 => decode_ipv4(d, o, end, out),
        0x86DD => decode_ipv6(d, o, end, out),
        0x0806 => decode_arp(d, o, end, out),
        other => out.network = Some(Network::Other(other)),
    }
}

pub fn internet_checksum(d: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    for pair in d.chunks(2) {
        let word = ((pair[0] as u32) << 8) | *pair.get(1).unwrap_or(&0) as u32;
        sum += word;
    }
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

fn decode_ipv4(d: &[u8], o: usize, end: usize, out: &mut Decoded) {
    let Some(&first) = d.get(o) else { return };
    let header_length = (first & 0x0F) as usize * 4;
    if first >> 4 != 4 || header_length < 20 || o + header_length > end {
        return;
    }
    let total_length = be16(d, o + 2).unwrap_or(0);
    let flags_fragment = be16(d, o + 6).unwrap_or(0);
    let h = Ipv4 {
        header_length,
        dscp: d[o + 1] >> 2,
        ecn: d[o + 1] & 0x03,
        total_length,
        identification: be16(d, o + 4).unwrap_or(0),
        flags: (flags_fragment >> 13) as u8,
        fragment_offset: flags_fragment & 0x1FFF,
        ttl: d[o + 8],
        protocol: d[o + 9],
        checksum: be16(d, o + 10).unwrap_or(0),
        checksum_valid: internet_checksum(&d[o..o + header_length]) == 0,
        source: ipv4(d, o + 12).unwrap_or(Ipv4Addr::UNSPECIFIED),
        destination: ipv4(d, o + 16).unwrap_or(Ipv4Addr::UNSPECIFIED),
        options: d[o + 20..o + header_length].to_vec(),
    };
    let stop = if total_length as usize >= header_length { (o + total_length as usize).min(end) } else { end };
    let protocol = h.protocol;
    let first_fragment = h.fragment_offset == 0;
    out.network = Some(Network::Ipv4(h));
    out.payload = o + header_length..stop;
    if first_fragment {
        decode_transport(protocol, false, d, o + header_length, stop, out);
    } else {
        out.transport = Some(Transport::Fragment);
    }
}

fn decode_ipv6(d: &[u8], o: usize, end: usize, out: &mut Decoded) {
    let Some(word) = be32(d, o) else { return };
    if word >> 28 != 6 || o + 40 > end {
        return;
    }
    let payload_length = be16(d, o + 4).unwrap_or(0);
    let next_header = d[o + 6];
    let mut protocol = next_header;
    let mut position = o + 40;
    let mut extension_headers = Vec::new();
    let mut later_fragment = false;
    loop {
        let length = match protocol {
            0 | 43 | 60 => d.get(position + 1).map(|l| (*l as usize + 1) * 8),
            44 => {
                later_fragment = be16(d, position + 2).is_some_and(|v| v >> 3 != 0);
                Some(8)
            }
            51 => d.get(position + 1).map(|l| (*l as usize + 2) * 4),
            _ => None,
        };
        let (Some(length), Some(&next)) = (length, d.get(position)) else { break };
        extension_headers.push(protocol);
        protocol = next;
        position += length;
        if position > end {
            return;
        }
    }
    let h = Ipv6 {
        traffic_class: ((word >> 20) & 0xFF) as u8,
        flow_label: word & 0x000F_FFFF,
        payload_length,
        next_header,
        hop_limit: d[o + 7],
        source: ipv6(d, o + 8).unwrap_or(Ipv6Addr::UNSPECIFIED),
        destination: ipv6(d, o + 24).unwrap_or(Ipv6Addr::UNSPECIFIED),
        extension_headers,
        protocol,
    };
    let stop = if payload_length == 0 { end } else { (o + 40 + payload_length as usize).min(end) };
    out.network = Some(Network::Ipv6(h));
    out.payload = position.min(stop)..stop;
    if later_fragment {
        out.transport = Some(Transport::Fragment);
    } else {
        decode_transport(protocol, true, d, position, stop, out);
    }
}

fn decode_arp(d: &[u8], o: usize, end: usize, out: &mut Decoded) {
    let ethernet_ipv4 = be16(d, o) == Some(1) && be16(d, o + 2) == Some(0x0800) && d.get(o + 4) == Some(&6) && d.get(o + 5) == Some(&4);
    if o + 28 > end || !ethernet_ipv4 {
        out.network = Some(Network::Other(0x0806));
        return;
    }
    out.network = Some(Network::Arp(Arp {
        operation: be16(d, o + 6).unwrap_or(0),
        sender_mac: mac(d, o + 8).unwrap_or_default(),
        sender_ip: ipv4(d, o + 14).unwrap_or(Ipv4Addr::UNSPECIFIED),
        target_mac: mac(d, o + 18).unwrap_or_default(),
        target_ip: ipv4(d, o + 24).unwrap_or(Ipv4Addr::UNSPECIFIED),
    }));
    out.payload = end..end;
}

fn decode_transport(protocol: u8, v6: bool, d: &[u8], o: usize, end: usize, out: &mut Decoded) {
    if o > end {
        return;
    }
    out.payload = o..end;
    match protocol {
        6 => {
            if let Some(t) = parse_tcp(d, o, end) {
                out.payload = o + t.data_offset..end;
                out.transport = Some(Transport::Tcp(t));
            }
        }
        17 => {
            if let Some(u) = parse_udp(d, o, end) {
                let stop = if u.length >= 8 { (o + u.length as usize).min(end) } else { end };
                out.payload = o + 8..stop;
                if u.source_port == 53 || u.destination_port == 53 {
                    out.dns = dns::parse(&d[o + 8..stop]);
                }
                out.transport = Some(Transport::Udp(u));
            }
        }
        1 | 58 => {
            if o + 4 <= end {
                out.transport = Some(Transport::Icmp(Icmp {
                    icmp_type: d[o],
                    code: d[o + 1],
                    checksum: be16(d, o + 2).unwrap_or(0),
                    v6,
                }));
                out.payload = o + 4..end;
            }
        }
        other => out.transport = Some(Transport::Other(other)),
    }
}

fn parse_udp(d: &[u8], o: usize, end: usize) -> Option<Udp> {
    if o + 8 > end {
        return None;
    }
    Some(Udp {
        source_port: be16(d, o)?,
        destination_port: be16(d, o + 2)?,
        length: be16(d, o + 4)?,
        checksum: be16(d, o + 6)?,
    })
}

fn parse_tcp(d: &[u8], o: usize, end: usize) -> Option<Tcp> {
    if o + 20 > end {
        return None;
    }
    let data_offset = (d[o + 12] >> 4) as usize * 4;
    if data_offset < 20 || o + data_offset > end {
        return None;
    }
    Some(Tcp {
        source_port: be16(d, o)?,
        destination_port: be16(d, o + 2)?,
        sequence: be32(d, o + 4)?,
        acknowledgment: be32(d, o + 8)?,
        data_offset,
        flags: (((d[o + 12] & 0x01) as u16) << 8) | d[o + 13] as u16,
        window: be16(d, o + 14)?,
        checksum: be16(d, o + 16)?,
        urgent_pointer: be16(d, o + 18)?,
        options: tcp_options(&d[o + 20..o + data_offset]),
    })
}

fn tcp_options(d: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < d.len() {
        match d[i] {
            0 => {
                out.push("End of options".into());
                break;
            }
            1 => {
                out.push("NOP".into());
                i += 1;
            }
            kind => {
                let Some(&length) = d.get(i + 1) else { break };
                let length = length as usize;
                if length < 2 || i + length > d.len() {
                    break;
                }
                let v = &d[i + 2..i + length];
                out.push(match kind {
                    2 => format!("MSS = {}", be16(v, 0).unwrap_or(0)),
                    3 => format!("Window scale = {} (×{})", v.first().unwrap_or(&0), 1u32 << v.first().unwrap_or(&0).min(&14)),
                    4 => "SACK permitted".into(),
                    5 => format!("SACK ({} blocks)", (length - 2) / 8),
                    8 => format!("Timestamps val={} ecr={}", be32(v, 0).unwrap_or(0), be32(v, 4).unwrap_or(0)),
                    _ => format!("Option kind {kind}, {length} bytes"),
                });
                i += length;
            }
        }
    }
    out
}
