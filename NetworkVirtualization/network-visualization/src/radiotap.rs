use crate::bytes::{le16, le32, le64};

pub const FLAG_FCS_AT_END: u8 = 0x10;
pub const FLAG_DATA_PAD: u8 = 0x20;
pub const FLAG_BAD_FCS: u8 = 0x40;

const FIELD_ALIGN_SIZE: [(usize, usize); 28] = [
    (8, 8),
    (1, 1),
    (1, 1),
    (2, 4),
    (1, 2),
    (1, 1),
    (1, 1),
    (2, 2),
    (2, 2),
    (2, 2),
    (1, 1),
    (1, 1),
    (1, 1),
    (1, 1),
    (2, 2),
    (2, 2),
    (1, 1),
    (1, 1),
    (4, 8),
    (1, 3),
    (4, 8),
    (2, 12),
    (8, 12),
    (2, 12),
    (2, 12),
    (2, 6),
    (1, 1),
    (2, 4),
];

#[derive(Clone, Debug, Default)]
pub struct Radiotap {
    pub version: u8,
    pub length: usize,
    pub present: Vec<u32>,
    pub tsft: Option<u64>,
    pub flags: Option<u8>,
    pub rate: Option<u8>,
    pub frequency: Option<u16>,
    pub channel_flags: Option<u16>,
    pub signal: Option<i8>,
    pub noise: Option<i8>,
    pub antenna: Option<u8>,
}

impl Radiotap {
    pub fn has_flag(&self, flag: u8) -> bool {
        self.flags.is_some_and(|f| f & flag != 0)
    }
}

pub fn parse(d: &[u8]) -> Option<Radiotap> {
    let version = *d.first()?;
    let length = le16(d, 2)? as usize;
    if version != 0 || length < 8 || length > d.len() {
        return None;
    }

    let mut present = Vec::new();
    let mut offset = 4;
    loop {
        let word = le32(d, offset)?;
        present.push(word);
        offset += 4;
        if word & (1 << 31) == 0 {
            break;
        }
    }
    if offset > length {
        return None;
    }

    let mut rt = Radiotap { version, length, present, ..Default::default() };
    let first = rt.present[0];
    for (bit, &(align, size)) in FIELD_ALIGN_SIZE.iter().enumerate() {
        if first & (1 << bit) == 0 {
            continue;
        }
        offset = offset.div_ceil(align) * align;
        if offset + size > length {
            break;
        }
        match bit {
            0 => rt.tsft = le64(d, offset),
            1 => rt.flags = Some(d[offset]),
            2 => rt.rate = Some(d[offset]),
            3 => {
                rt.frequency = le16(d, offset);
                rt.channel_flags = le16(d, offset + 2);
            }
            5 => rt.signal = Some(d[offset] as i8),
            6 => rt.noise = Some(d[offset] as i8),
            11 => rt.antenna = Some(d[offset]),
            _ => {}
        }
        offset += size;
    }
    Some(rt)
}
