use std::net::{Ipv4Addr, Ipv6Addr};

use crate::bytes::{be16, be32, ipv4, ipv6};

#[derive(Clone, Debug)]
pub struct DnsMessage {
    pub id: u16,
    pub response: bool,
    pub opcode: u8,
    pub rcode: u8,
    pub questions: Vec<DnsQuestion>,
    pub answers: Vec<DnsAnswer>,
}

#[derive(Clone, Debug)]
pub struct DnsQuestion {
    pub name: String,
    pub qtype: u16,
}

#[derive(Clone, Debug)]
pub struct DnsAnswer {
    pub name: String,
    pub rtype: u16,
    pub ttl: u32,
    pub data: DnsData,
}

#[derive(Clone, Debug)]
pub enum DnsData {
    A(Ipv4Addr),
    Aaaa(Ipv6Addr),
    Name(String),
    Raw(usize),
}

const MAX_RECORDS: u16 = 64;
const MAX_POINTER_JUMPS: usize = 16;

fn read_name(m: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut after: Option<usize> = None;
    let mut jumps = 0;
    loop {
        let len = *m.get(pos)?;
        if len == 0 {
            return Some((labels.join("."), after.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let pointer = (((len & 0x3F) as usize) << 8) | *m.get(pos + 1)? as usize;
            after.get_or_insert(pos + 2);
            jumps += 1;
            if jumps > MAX_POINTER_JUMPS {
                return None;
            }
            pos = pointer;
            continue;
        }
        if len & 0xC0 != 0 {
            return None;
        }
        let label = m.get(pos + 1..pos + 1 + len as usize)?;
        labels.push(String::from_utf8_lossy(label).into_owned());
        pos += 1 + len as usize;
    }
}

pub fn parse(m: &[u8]) -> Option<DnsMessage> {
    let flags = be16(m, 2)?;
    let mut msg = DnsMessage {
        id: be16(m, 0)?,
        response: flags & 0x8000 != 0,
        opcode: ((flags >> 11) & 0x0F) as u8,
        rcode: (flags & 0x0F) as u8,
        questions: Vec::new(),
        answers: Vec::new(),
    };
    let question_count = be16(m, 4)?;
    let answer_count = be16(m, 6)?;

    let mut pos = 12;
    for _ in 0..question_count.min(MAX_RECORDS) {
        let (name, next) = read_name(m, pos)?;
        msg.questions.push(DnsQuestion { name, qtype: be16(m, next)? });
        pos = next + 4;
    }

    for _ in 0..answer_count.min(MAX_RECORDS) {
        let Some((name, next)) = read_name(m, pos) else { break };
        let (Some(rtype), Some(ttl), Some(rdlength)) = (be16(m, next), be32(m, next + 4), be16(m, next + 8)) else { break };
        let rdata = next + 10;
        let rdlength = rdlength as usize;
        if rdata + rdlength > m.len() {
            break;
        }
        let data = match (rtype, rdlength) {
            (1, 4) => DnsData::A(ipv4(m, rdata)?),
            (28, 16) => DnsData::Aaaa(ipv6(m, rdata)?),
            (2 | 5 | 12, _) => DnsData::Name(read_name(m, rdata).map(|n| n.0).unwrap_or_default()),
            _ => DnsData::Raw(rdlength),
        };
        msg.answers.push(DnsAnswer { name, rtype, ttl, data });
        pos = rdata + rdlength;
    }
    Some(msg)
}

pub fn type_name(t: u16) -> String {
    match t {
        1 => "A",
        2 => "NS",
        5 => "CNAME",
        6 => "SOA",
        12 => "PTR",
        15 => "MX",
        16 => "TXT",
        28 => "AAAA",
        33 => "SRV",
        64 => "SVCB",
        65 => "HTTPS",
        _ => return format!("TYPE{t}"),
    }
    .to_string()
}
