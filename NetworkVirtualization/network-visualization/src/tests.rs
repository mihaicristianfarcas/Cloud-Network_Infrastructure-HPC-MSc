use crate::describe;
use crate::dns::{self, DnsData};
use crate::geo;
use crate::ieee80211::{self, SUBTYPE_BEACON, TYPE_DATA, TYPE_MANAGEMENT};
use crate::oui;
use crate::packet::{self, LINKTYPE_ETHERNET, LINKTYPE_RADIOTAP, Network, Transport, internet_checksum};
use crate::radiotap;

const BSSID: [u8; 6] = [0x18, 0xd6, 0xc7, 0xbb, 0x9d, 0x24];

fn radiotap_header(frequency: u16, signal: i8, flags: u8) -> Vec<u8> {
    let mut v = vec![0, 0, 23, 0, 0x2f, 0, 0, 0];
    v.extend_from_slice(&548914103u64.to_le_bytes());
    v.push(flags);
    v.push(2);
    v.extend_from_slice(&frequency.to_le_bytes());
    v.extend_from_slice(&0x00a0u16.to_le_bytes());
    v.push(signal as u8);
    v
}

fn beacon_frame() -> Vec<u8> {
    let mut f = vec![0x80, 0x00, 0x00, 0x00];
    f.extend_from_slice(&[0xff; 6]);
    f.extend_from_slice(&BSSID);
    f.extend_from_slice(&BSSID);
    f.extend_from_slice(&[0x10, 0x00]);
    f.extend_from_slice(&[0; 8]);
    f.extend_from_slice(&[0x64, 0x00, 0x11, 0x04]);
    f.extend_from_slice(&[0, 7]);
    f.extend_from_slice(b"TestNet");
    f.extend_from_slice(&[1, 4, 0x82, 0x84, 0x8b, 0x96]);
    f.extend_from_slice(&[3, 1, 6]);
    f.extend_from_slice(&[
        48, 22, 1, 0, 0x00, 0x0f, 0xac, 4, 1, 0, 0x00, 0x0f, 0xac, 4, 2, 0, 0x00, 0x0f, 0xac, 2, 0x00, 0x0f, 0xac, 8,
    ]);
    f
}

#[test]
fn radiotap_fields_are_aligned() {
    let rt = radiotap::parse(&radiotap_header(2437, -42, 0x10)).unwrap();
    assert_eq!(rt.length, 23);
    assert_eq!(rt.tsft, Some(548914103));
    assert_eq!(rt.rate, Some(2));
    assert_eq!(rt.frequency, Some(2437));
    assert_eq!(rt.channel_flags, Some(0x00a0));
    assert_eq!(rt.signal, Some(-42));
    assert!(rt.has_flag(radiotap::FLAG_FCS_AT_END));
}

#[test]
fn beacon_is_fully_decoded() {
    let mut packet = radiotap_header(2437, -42, 0x00);
    packet.extend(beacon_frame());
    let d = packet::decode(LINKTYPE_RADIOTAP, &packet);
    let header = d.wifi.as_ref().unwrap();
    assert_eq!((header.frame_type, header.subtype), (TYPE_MANAGEMENT, SUBTYPE_BEACON));
    assert_eq!(header.bssid(), Some(BSSID));
    let body = d.management.as_ref().unwrap();
    assert_eq!(body.ssid().as_deref(), Some("TestNet"));
    assert_eq!(body.elements.ds_channel, Some(6));
    assert!(body.privacy());
    assert_eq!(body.security(), "WPA2/WPA3-Personal (CCMP-128)");
    assert_eq!(ieee80211::channel_to_freq(6, Some(2437)), 2437);
}

#[test]
fn fcs_is_stripped_and_bad_fcs_flagged() {
    let mut packet = radiotap_header(2412, -80, 0x10 | 0x40);
    packet.extend(beacon_frame());
    packet.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
    let d = packet::decode(LINKTYPE_RADIOTAP, &packet);
    assert_eq!(d.payload.end, packet.len() - 4);
    assert!(describe::summary(&d, &packet).info.starts_with("[bad FCS]"));
}

#[test]
fn hidden_ssid_and_security_variants() {
    let hidden = ieee80211::Management { elements: ieee80211::parse_elements(&[0, 3, 0, 0, 0]), ..Default::default() };
    assert_eq!(hidden.ssid(), None);
    assert_eq!(crate::security::summary(false, None, None), "Open");
    assert_eq!(crate::security::summary(true, None, None), "WEP");
}

fn ipv4_tcp_http() -> Vec<u8> {
    let payload = b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
    let mut ip = vec![0x45, 0x00, 0, 0, 0x12, 0x34, 0x40, 0x00, 64, 6, 0, 0, 192, 168, 0, 115, 93, 184, 216, 34];
    let total = (20 + 20 + payload.len()) as u16;
    ip[2..4].copy_from_slice(&total.to_be_bytes());
    let checksum = internet_checksum(&ip);
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());
    let mut tcp = vec![0xc3, 0x50, 0x00, 0x50];
    tcp.extend_from_slice(&1000u32.to_be_bytes());
    tcp.extend_from_slice(&2000u32.to_be_bytes());
    tcp.extend_from_slice(&[0x50, 0x18, 0x08, 0x00, 0, 0, 0, 0]);
    let mut frame = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
    frame.extend_from_slice(&BSSID);
    frame.extend_from_slice(&[0x08, 0x00]);
    frame.extend(ip);
    frame.extend(tcp);
    frame.extend_from_slice(payload);
    frame
}

#[test]
fn ethernet_ipv4_tcp_http() {
    let frame = ipv4_tcp_http();
    let d = packet::decode(LINKTYPE_ETHERNET, &frame);
    let Some(Network::Ipv4(ip)) = &d.network else { panic!("no IPv4") };
    assert!(ip.checksum_valid);
    assert_eq!(ip.ttl, 64);
    assert_eq!(ip.flags, 0b010);
    let Some(Transport::Tcp(tcp)) = &d.transport else { panic!("no TCP") };
    assert_eq!((tcp.source_port, tcp.destination_port), (50000, 80));
    assert_eq!(tcp.flags, 0x018);
    assert!(d.is_http());
    assert_eq!(describe::summary(&d, &frame).info, "GET / HTTP/1.1");
}

#[test]
fn wifi_data_frame_with_llc_snap() {
    let ethernet = ipv4_tcp_http();
    let mut frame = radiotap_header(2412, -50, 0x00);
    frame.extend_from_slice(&[0x08, 0x01, 0, 0]);
    frame.extend_from_slice(&BSSID);
    frame.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
    frame.extend_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x00]);
    frame.extend_from_slice(&ethernet[14..]);
    let d = packet::decode(LINKTYPE_RADIOTAP, &frame);
    let header = d.wifi.as_ref().unwrap();
    assert_eq!(header.frame_type, TYPE_DATA);
    assert_eq!(header.bssid(), Some(BSSID));
    assert_eq!(header.destination(), Some([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]));
    assert!(d.llc.is_some());
    assert!(d.is_http());
}

#[test]
fn dns_response_with_compression() {
    let mut m = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
    m.extend_from_slice(b"\x07example\x03com\x00");
    m.extend_from_slice(&[0, 1, 0, 1]);
    m.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0x01, 0x2c, 0, 4, 93, 184, 216, 34]);
    let msg = dns::parse(&m).unwrap();
    assert!(msg.response);
    assert_eq!(msg.questions[0].name, "example.com");
    assert_eq!(msg.answers[0].name, "example.com");
    assert_eq!(msg.answers[0].ttl, 300);
    assert!(matches!(msg.answers[0].data, DnsData::A(ip) if ip.octets() == [93, 184, 216, 34]));
}

#[test]
fn json_and_http_parsing() {
    let raw = b"HTTP/1.0 200 OK\r\nX-Rl: 44\r\nX-Ttl: 60\r\n\r\n{\"status\":\"success\",\"country\":\"Romania\",\"city\":\"Cluj-Napoca\"}";
    let r = geo::parse_http(raw).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(geo::json_string(&r.body, "city").as_deref(), Some("Cluj-Napoca"));
    assert_eq!(geo::json_string(r#"{"city":"São Paulo"}"#, "city").as_deref(), Some("São Paulo"));
}

#[test]
fn oui_lookup() {
    assert!(oui::vendor(&BSSID).contains("Tp-Link"));
    assert_eq!(oui::vendor(&[0xf2, 0x9e, 0x28, 0xd9, 0xe5, 0x50]), "Locally administered (randomized)");
    assert_eq!(oui::vendor(&[0xff; 6]), "Broadcast");
}

#[test]
#[ignore]
fn live_smoke() {
    let sockets = crate::procnet::snapshot();
    println!("sockets visible without root: {}", sockets.len());
    for s in sockets.iter().filter(|s| s.remote.port() != 0).take(5) {
        println!("  {} {} -> {} [{}] {}", s.protocol, s.local, s.remote, s.app, s.state);
    }
    println!("reverse 8.8.8.8 = {:?}", crate::lookup::reverse("8.8.8.8".parse().unwrap()));
    let (geo, wait) = crate::geo::query("8.8.8.8".parse().unwrap());
    println!("geo 8.8.8.8 = {:?}, wait {:?}", geo, wait);
}
