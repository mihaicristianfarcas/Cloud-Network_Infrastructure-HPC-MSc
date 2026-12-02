use std::collections::HashMap;
use std::sync::OnceLock;

static MANUF: &str = include_str!("../data/manuf");

struct Entry {
    short: String,
    long: String,
}

struct Registry {
    blocks: HashMap<(u8, u64), Entry>,
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| parse(MANUF))
}

fn mask(bits: u8) -> u64 {
    (!0u64 << (48 - bits as u32)) & 0xFFFF_FFFF_FFFF
}

fn parse(text: &str) -> Registry {
    let mut blocks = HashMap::new();
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut columns = line.split('\t');
        let (Some(prefix), Some(short)) = (columns.next(), columns.next()) else { continue };
        let short = short.trim();
        let long = columns.next().map(str::trim).unwrap_or(short);
        let prefix = prefix.trim();
        let (hex, declared_bits) = match prefix.split_once('/') {
            Some((h, b)) => (h, b.parse::<u8>().ok()),
            None => (prefix, None),
        };
        let bytes: Vec<u8> = hex.split(':').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect();
        if bytes.is_empty() || bytes.len() > 6 {
            continue;
        }
        let bits = declared_bits.unwrap_or((bytes.len() * 8) as u8);
        let value = bytes.iter().enumerate().fold(0u64, |acc, (i, b)| acc | ((*b as u64) << (40 - 8 * i)));
        blocks.insert((bits, value & mask(bits)), Entry { short: short.to_string(), long: long.to_string() });
    }
    Registry { blocks }
}

fn lookup(m: &[u8; 6]) -> Option<&'static Entry> {
    let value = m.iter().fold(0u64, |acc, b| (acc << 8) | *b as u64);
    [36u8, 28, 24].iter().find_map(|&bits| registry().blocks.get(&(bits, value & mask(bits))))
}

fn special(m: &[u8; 6]) -> Option<&'static str> {
    if m.iter().all(|&b| b == 0xff) {
        Some("Broadcast")
    } else if m[0] & 0x01 != 0 {
        Some("Multicast")
    } else {
        None
    }
}

pub fn vendor(m: &[u8; 6]) -> String {
    if let Some(s) = special(m) {
        return s.into();
    }
    match lookup(m) {
        Some(e) => e.long.clone(),
        None if m[0] & 0x02 != 0 => "Locally administered (randomized)".into(),
        None => "Unknown".into(),
    }
}

pub fn vendor_short(m: &[u8; 6]) -> String {
    if let Some(s) = special(m) {
        return s.into();
    }
    match lookup(m) {
        Some(e) => e.short.clone(),
        None if m[0] & 0x02 != 0 => "Randomized".into(),
        None => "Unknown".into(),
    }
}
