use std::net::{Ipv4Addr, Ipv6Addr};

pub fn be16(d: &[u8], i: usize) -> Option<u16> {
    Some(((*d.get(i)? as u16) << 8) | *d.get(i + 1)? as u16)
}

pub fn be32(d: &[u8], i: usize) -> Option<u32> {
    Some(((be16(d, i)? as u32) << 16) | be16(d, i + 2)? as u32)
}

pub fn le16(d: &[u8], i: usize) -> Option<u16> {
    Some((*d.get(i)? as u16) | ((*d.get(i + 1)? as u16) << 8))
}

pub fn le32(d: &[u8], i: usize) -> Option<u32> {
    Some((le16(d, i)? as u32) | ((le16(d, i + 2)? as u32) << 16))
}

pub fn le64(d: &[u8], i: usize) -> Option<u64> {
    Some((le32(d, i)? as u64) | ((le32(d, i + 4)? as u64) << 32))
}

pub fn mac(d: &[u8], i: usize) -> Option<[u8; 6]> {
    let s = d.get(i..i + 6)?;
    Some([s[0], s[1], s[2], s[3], s[4], s[5]])
}

pub fn ipv4(d: &[u8], i: usize) -> Option<Ipv4Addr> {
    let s = d.get(i..i + 4)?;
    Some(Ipv4Addr::new(s[0], s[1], s[2], s[3]))
}

pub fn ipv6(d: &[u8], i: usize) -> Option<Ipv6Addr> {
    let s = d.get(i..i + 16)?;
    let mut octets = [0u8; 16];
    octets.copy_from_slice(s);
    Some(Ipv6Addr::from(octets))
}

pub fn fmt_mac(m: &[u8; 6]) -> String {
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        m[0], m[1], m[2], m[3], m[4], m[5]
    )
}

pub fn printable(b: u8) -> char {
    if (0x20..0x7f).contains(&b) { b as char } else { '.' }
}

pub fn ascii_text(d: &[u8]) -> String {
    d.iter()
        .filter(|&&b| b != b'\r')
        .map(|&b| if b == b'\n' || b == b'\t' { b as char } else { printable(b) })
        .collect()
}

pub fn hex_dump(d: &[u8]) -> String {
    let mut out = String::new();
    for (row, chunk) in d.chunks(16).enumerate() {
        out.push_str(&format!("{:04x}  ", row * 16));
        for i in 0..16 {
            match chunk.get(i) {
                Some(b) => out.push_str(&format!("{b:02x} ")),
                None => out.push_str("   "),
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        out.extend(chunk.iter().map(|&b| printable(b)));
        out.push('\n');
    }
    out
}
