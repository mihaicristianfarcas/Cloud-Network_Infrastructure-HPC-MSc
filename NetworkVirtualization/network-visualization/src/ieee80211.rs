use crate::bytes::{le16, le64, mac};
use crate::security::{self, CipherInfo};

pub const TYPE_MANAGEMENT: u8 = 0;
pub const TYPE_CONTROL: u8 = 1;
pub const TYPE_DATA: u8 = 2;

pub const SUBTYPE_PROBE_REQUEST: u8 = 4;
pub const SUBTYPE_PROBE_RESPONSE: u8 = 5;
pub const SUBTYPE_BEACON: u8 = 8;

#[derive(Clone, Debug, Default)]
pub struct MacHeader {
    pub version: u8,
    pub frame_type: u8,
    pub subtype: u8,
    pub flags: u8,
    pub duration: u16,
    pub addr1: [u8; 6],
    pub addr2: Option<[u8; 6]>,
    pub addr3: Option<[u8; 6]>,
    pub addr4: Option<[u8; 6]>,
    pub sequence: Option<u16>,
    pub qos: Option<u16>,
    pub length: usize,
}

impl MacHeader {
    pub fn is_to_ds(&self) -> bool {
        self.flags & 0x01 != 0
    }

    pub fn is_from_ds(&self) -> bool {
        self.flags & 0x02 != 0
    }

    pub fn protected(&self) -> bool {
        self.flags & 0x40 != 0
    }

    pub fn order(&self) -> bool {
        self.flags & 0x80 != 0
    }

    pub fn destination(&self) -> Option<[u8; 6]> {
        match (self.frame_type, self.is_to_ds(), self.is_from_ds()) {
            (TYPE_DATA, true, _) => self.addr3,
            _ => Some(self.addr1),
        }
    }

    pub fn source(&self) -> Option<[u8; 6]> {
        match (self.frame_type, self.is_to_ds(), self.is_from_ds()) {
            (TYPE_DATA, false, true) => self.addr3,
            (TYPE_DATA, true, true) => self.addr4,
            _ => self.addr2,
        }
    }

    pub fn bssid(&self) -> Option<[u8; 6]> {
        match (self.frame_type, self.is_to_ds(), self.is_from_ds()) {
            (TYPE_MANAGEMENT, _, _) => self.addr3,
            (TYPE_DATA, false, false) => self.addr3,
            (TYPE_DATA, true, false) => Some(self.addr1),
            (TYPE_DATA, false, true) => self.addr2,
            _ => None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match (self.frame_type, self.subtype) {
            (0, 0) => "Association Request",
            (0, 1) => "Association Response",
            (0, 2) => "Reassociation Request",
            (0, 3) => "Reassociation Response",
            (0, 4) => "Probe Request",
            (0, 5) => "Probe Response",
            (0, 6) => "Timing Advertisement",
            (0, 8) => "Beacon",
            (0, 9) => "ATIM",
            (0, 10) => "Disassociation",
            (0, 11) => "Authentication",
            (0, 12) => "Deauthentication",
            (0, 13) => "Action",
            (0, 14) => "Action No Ack",
            (0, _) => "Management (reserved)",
            (1, 4) => "Beamforming Report Poll",
            (1, 5) => "VHT NDP Announcement",
            (1, 7) => "Control Wrapper",
            (1, 8) => "Block Ack Request",
            (1, 9) => "Block Ack",
            (1, 10) => "PS-Poll",
            (1, 11) => "RTS",
            (1, 12) => "CTS",
            (1, 13) => "ACK",
            (1, 14) => "CF-End",
            (1, 15) => "CF-End + CF-Ack",
            (1, _) => "Control (other)",
            (2, 0) => "Data",
            (2, 4) => "Null (no data)",
            (2, 8) => "QoS Data",
            (2, 12) => "QoS Null (no data)",
            (2, _) => "Data (other)",
            _ => "Extension",
        }
    }
}

pub fn parse_header(d: &[u8]) -> Option<MacHeader> {
    let b0 = *d.first()?;
    let mut h = MacHeader {
        version: b0 & 0x03,
        frame_type: (b0 >> 2) & 0x03,
        subtype: b0 >> 4,
        flags: *d.get(1)?,
        duration: le16(d, 2)?,
        addr1: mac(d, 4)?,
        ..Default::default()
    };

    match h.frame_type {
        TYPE_MANAGEMENT => {
            h.addr2 = Some(mac(d, 10)?);
            h.addr3 = Some(mac(d, 16)?);
            h.sequence = Some(le16(d, 22)?);
            h.length = if h.order() { 28 } else { 24 };
        }
        TYPE_CONTROL => {
            h.length = 10;
            if h.subtype != 12 && h.subtype != 13 {
                h.addr2 = Some(mac(d, 10)?);
                h.length = 16;
            }
        }
        TYPE_DATA => {
            h.addr2 = Some(mac(d, 10)?);
            h.addr3 = Some(mac(d, 16)?);
            h.sequence = Some(le16(d, 22)?);
            h.length = 24;
            if h.is_to_ds() && h.is_from_ds() {
                h.addr4 = Some(mac(d, 24)?);
                h.length = 30;
            }
            if h.subtype & 0x08 != 0 {
                h.qos = Some(le16(d, h.length)?);
                h.length += 2;
                if h.order() {
                    h.length += 4;
                }
            }
        }
        _ => h.length = 10,
    }

    if h.length > d.len() {
        return None;
    }
    Some(h)
}

#[derive(Clone, Debug, Default)]
pub struct Elements {
    pub ssid: Option<Vec<u8>>,
    pub rates: Vec<u8>,
    pub ds_channel: Option<u8>,
    pub ht_primary: Option<u8>,
    pub country: Option<String>,
    pub rsn: Option<CipherInfo>,
    pub wpa: Option<CipherInfo>,
    pub wps: bool,
    pub ht_capabilities: bool,
    pub vht_capabilities: bool,
    pub he_capabilities: bool,
    pub eht_capabilities: bool,
    pub ht_forty_mhz: bool,
    pub vht_width: Option<u8>,
    pub list: Vec<(u8, u8)>,
}

const WPA_OUI_TYPE: [u8; 4] = [0x00, 0x50, 0xF2, 0x01];
const WPS_OUI_TYPE: [u8; 4] = [0x00, 0x50, 0xF2, 0x04];
const EXT_HE_CAPABILITIES: u8 = 35;
const EXT_EHT_CAPABILITIES: u8 = 108;

pub fn parse_elements(d: &[u8]) -> Elements {
    let mut e = Elements::default();
    let mut i = 0;
    while i + 2 <= d.len() {
        let id = d[i];
        let len = d[i + 1] as usize;
        let Some(value) = d.get(i + 2..i + 2 + len) else { break };
        e.list.push((id, len as u8));
        match id {
            0 => e.ssid = Some(value.to_vec()),
            1 | 50 => e.rates.extend(value.iter().map(|r| r & 0x7f)),
            3 if len >= 1 => e.ds_channel = Some(value[0]),
            7 if len >= 2 => e.country = Some(String::from_utf8_lossy(&value[..2]).into_owned()),
            45 => e.ht_capabilities = true,
            48 => e.rsn = security::parse_suites(value),
            61 if len >= 2 => {
                e.ht_primary = Some(value[0]);
                e.ht_forty_mhz = value[1] & 0x03 != 0 && value[1] & 0x04 != 0;
            }
            191 => e.vht_capabilities = true,
            192 if len >= 1 => e.vht_width = Some(value[0]),
            221 if len >= 4 && value[..4] == WPA_OUI_TYPE => e.wpa = security::parse_suites(&value[4..]),
            221 if len >= 4 && value[..4] == WPS_OUI_TYPE => e.wps = true,
            255 if len >= 1 && value[0] == EXT_HE_CAPABILITIES => e.he_capabilities = true,
            255 if len >= 1 && value[0] == EXT_EHT_CAPABILITIES => e.eht_capabilities = true,
            _ => {}
        }
        i += 2 + len;
    }
    e
}

#[derive(Clone, Debug, Default)]
pub struct Management {
    pub timestamp: Option<u64>,
    pub interval: Option<u16>,
    pub capability: Option<u16>,
    pub elements: Elements,
}

impl Management {
    pub fn privacy(&self) -> bool {
        self.capability.is_some_and(|c| c & 0x0010 != 0)
    }

    pub fn ssid(&self) -> Option<String> {
        let raw = self.elements.ssid.as_ref()?;
        if raw.is_empty() || raw.iter().all(|&b| b == 0) {
            return None;
        }
        Some(String::from_utf8_lossy(raw).chars().map(|c| if c.is_control() { '.' } else { c }).collect())
    }

    pub fn standard(&self) -> &'static str {
        let e = &self.elements;
        if e.eht_capabilities {
            "Wi-Fi 7 (be)"
        } else if e.he_capabilities {
            "Wi-Fi 6 (ax)"
        } else if e.vht_capabilities {
            "Wi-Fi 5 (ac)"
        } else if e.ht_capabilities {
            "Wi-Fi 4 (n)"
        } else if e.rates.iter().any(|&r| r > 22) {
            "802.11g"
        } else {
            "802.11b"
        }
    }

    pub fn channel_width(&self) -> u16 {
        match self.elements.vht_width {
            Some(1) => 80,
            Some(2 | 3) => 160,
            _ if self.elements.ht_forty_mhz => 40,
            _ => 20,
        }
    }

    pub fn security(&self) -> String {
        let summary = security::summary(self.privacy(), self.elements.rsn.as_ref(), self.elements.wpa.as_ref());
        if self.elements.wps { format!("{summary}, WPS") } else { summary }
    }
}

pub fn parse_management(subtype: u8, body: &[u8]) -> Option<Management> {
    match subtype {
        SUBTYPE_BEACON | SUBTYPE_PROBE_RESPONSE => {
            if body.len() < 12 {
                return None;
            }
            Some(Management {
                timestamp: le64(body, 0),
                interval: le16(body, 8),
                capability: le16(body, 10),
                elements: parse_elements(&body[12..]),
            })
        }
        SUBTYPE_PROBE_REQUEST => Some(Management { elements: parse_elements(body), ..Default::default() }),
        _ => None,
    }
}

pub fn freq_to_channel(f: u16) -> Option<u8> {
    match f {
        2412..=2472 => Some(((f - 2407) / 5) as u8),
        2484 => Some(14),
        5000..=5895 => Some(((f - 5000) / 5) as u8),
        5955..=7115 => Some(((f - 5950) / 5) as u8),
        _ => None,
    }
}

pub fn channel_to_freq(channel: u8, heard_on: Option<u16>) -> u16 {
    let six_ghz = heard_on.is_some_and(|f| f >= 5925);
    let ch = channel as u16;
    match channel {
        _ if six_ghz => 5950 + 5 * ch,
        14 => 2484,
        1..=13 => 2407 + 5 * ch,
        _ => 5000 + 5 * ch,
    }
}
