use crate::bytes::le16;

#[derive(Clone, Debug, Default)]
pub struct CipherInfo {
    pub version: u16,
    pub group: Option<[u8; 4]>,
    pub pairwise: Vec<[u8; 4]>,
    pub akm: Vec<[u8; 4]>,
    pub capabilities: Option<u16>,
}

fn suite(d: &[u8], i: usize) -> Option<[u8; 4]> {
    let s = d.get(i..i + 4)?;
    Some([s[0], s[1], s[2], s[3]])
}

fn suite_list(d: &[u8], i: &mut usize, into: &mut Vec<[u8; 4]>) -> Option<()> {
    let count = le16(d, *i)?;
    *i += 2;
    for _ in 0..count {
        into.push(suite(d, *i)?);
        *i += 4;
    }
    Some(())
}

pub fn parse_suites(d: &[u8]) -> Option<CipherInfo> {
    let mut info = CipherInfo { version: le16(d, 0)?, ..Default::default() };
    let mut i = 2;
    info.group = suite(d, i);
    if info.group.is_none() {
        return Some(info);
    }
    i += 4;
    if suite_list(d, &mut i, &mut info.pairwise).is_none() {
        return Some(info);
    }
    if suite_list(d, &mut i, &mut info.akm).is_none() {
        return Some(info);
    }
    info.capabilities = le16(d, i);
    Some(info)
}

pub fn cipher_name(s: &[u8; 4]) -> String {
    match s[3] {
        1 => "WEP-40",
        2 => "TKIP",
        4 => "CCMP-128",
        5 => "WEP-104",
        6 => "BIP-CMAC-128",
        8 => "GCMP-128",
        9 => "GCMP-256",
        10 => "CCMP-256",
        11 => "BIP-GMAC-128",
        12 => "BIP-GMAC-256",
        13 => "BIP-CMAC-256",
        t => return format!("suite {t}"),
    }
    .to_string()
}

pub fn akm_name(s: &[u8; 4]) -> String {
    match s[3] {
        1 => "802.1X",
        2 => "PSK",
        3 => "FT-802.1X",
        4 => "FT-PSK",
        5 => "802.1X-SHA256",
        6 => "PSK-SHA256",
        8 => "SAE",
        9 => "FT-SAE",
        11 => "802.1X-Suite-B",
        12 => "802.1X-Suite-B-192",
        18 => "OWE",
        24 => "SAE-EXT-KEY",
        25 => "FT-SAE-EXT-KEY",
        t => return format!("AKM {t}"),
    }
    .to_string()
}

const PSK: [u8; 3] = [2, 4, 6];
const ENTERPRISE: [u8; 3] = [1, 3, 5];
const SAE: [u8; 4] = [8, 9, 24, 25];
const SUITE_B: [u8; 2] = [11, 12];
const OWE: u8 = 18;

pub fn summary(privacy: bool, rsn: Option<&CipherInfo>, wpa: Option<&CipherInfo>) -> String {
    if rsn.is_none() && wpa.is_none() {
        return if privacy { "WEP".into() } else { "Open".into() };
    }

    let rsn_akms: Vec<u8> = rsn.map(|r| r.akm.iter().map(|a| a[3]).collect()).unwrap_or_default();
    let all_akms: Vec<u8> = [rsn, wpa].into_iter().flatten().flat_map(|i| i.akm.iter().map(|a| a[3])).collect();
    let rsn_has = |set: &[u8]| rsn_akms.iter().any(|a| set.contains(a));
    let any_has = |set: &[u8]| all_akms.iter().any(|a| set.contains(a));

    let mut ciphers: Vec<String> = Vec::new();
    for info in [wpa, rsn].into_iter().flatten() {
        for c in &info.pairwise {
            let name = cipher_name(c);
            if !ciphers.contains(&name) {
                ciphers.push(name);
            }
        }
    }
    let cipher_text = if ciphers.is_empty() { String::new() } else { format!(" ({})", ciphers.join("+")) };

    if rsn_akms.contains(&OWE) && rsn_akms.len() == 1 {
        return format!("OWE (Enhanced Open){cipher_text}");
    }

    let mut generations = Vec::new();
    if wpa.is_some() {
        generations.push("WPA");
    }
    if rsn.is_some() && (rsn_has(&PSK) || rsn_has(&ENTERPRISE) || rsn_akms.is_empty()) {
        generations.push("WPA2");
    }
    if rsn_has(&SAE) || rsn_has(&SUITE_B) {
        generations.push("WPA3");
    }

    let kind = if any_has(&ENTERPRISE) || any_has(&SUITE_B) {
        "-Enterprise"
    } else if any_has(&PSK) || any_has(&SAE) {
        "-Personal"
    } else {
        ""
    };

    format!("{}{kind}{cipher_text}", generations.join("/"))
}
