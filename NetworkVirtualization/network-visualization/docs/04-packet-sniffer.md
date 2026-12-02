# 4. Packet Sniffer (Project 2)

The sniffer shows every captured frame as a row (like Wireshark's packet list). Selecting a row shows every parsed field of every layer, plus the raw bytes as a hex dump. It works in both capture modes because `packet::decode` starts from whatever link type libpcap reports.

## 4.1 Decoding pipeline (`packet.rs`)

```
decode(linktype, bytes)
 ├─ 127 Radiotap ─► decode_radio
 │                   ├─ radiotap::parse           (strip FCS if flagged, note bad FCS)
 │                   ├─ ieee80211::parse_header
 │                   ├─ management → parse_management (beacon / probe)
 │                   ├─ data + Protected bit → stop, note "Encrypted payload"
 │                   └─ data (not Null) → decode_llc ─► decode_ethertype
 └─ 1 Ethernet  ─► decode_ethernet ─────────────────► decode_ethertype
                                                        ├─ 0x0800 decode_ipv4 ─┐
                                                        ├─ 0x86DD decode_ipv6 ─┼─► decode_transport
                                                        ├─ 0x0806 decode_arp   │     ├─ 6  parse_tcp
                                                        └─ other  Network::Other     ├─ 17 parse_udp ─► dns::parse (port 53)
                                                                                     └─ 1/58 ICMP / ICMPv6
```

Each function receives the full byte slice plus `o` (where its header starts) and `end` (where valid data ends). It never copies the packet. `end` shrinks as we go: the FCS is cut off, and the IPv4 total length or UDP length can end the packet before Ethernet padding.

## 4.2 IEEE 802.11 header

See document 3, §3.2. In the sniffer it shows: version, type/subtype, every frame-control flag, duration, the 4 raw addresses with manufacturer, the meaning of each address (DA, SA, BSSID or RA, TA), sequence and fragment numbers, QoS TID, and header length.

## 4.3 Ethernet II (Managed mode)

```
0   6  destination MAC
6   6  source MAC
12  2  EtherType (0x0800 IPv4, 0x86DD IPv6, 0x0806 ARP, 0x888E EAPOL)
       if 0x8100: 2-byte VLAN tag (low 12 bits = VLAN id) + real EtherType, header = 18 bytes
```

## 4.4 LLC / SNAP (802.11 data frames)

802.11 doesn't carry an EtherType directly. Its body starts with an 8-byte LLC/SNAP header:

```
AA AA 03 | 00 00 00 | 08 00
DSAP SSAP Control | OUI (RFC 1042) | EtherType
```

`decode_llc` checks `AA AA 03`, reads the EtherType from bytes 6–7, and continues exactly like Ethernet.

## 4.5 IPv4 (`decode_ipv4`)

```
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-------+-------+-----------+---+-------------------------------+
|Version|  IHL  |   DSCP    |ECN|          Total Length         |
+-------+-------+-----------+---+-----+-------------------------+
|         Identification        |Flags|     Fragment Offset     |
+---------------+---------------+-----+-------------------------+
|  Time to Live |    Protocol   |        Header Checksum        |
+---------------+---------------+-------------------------------+
|                       Source Address                          |
+---------------------------------------------------------------+
|                    Destination Address                        |
+---------------------------------------------------------------+
|                    Options (if IHL > 5)                       |
```

| field | extraction in code |
|---|---|
| Version | `byte0 >> 4` (must be 4) |
| IHL | `(byte0 & 0x0F) * 4` bytes, at least 20 |
| DSCP / ECN | `byte1 >> 2` / `byte1 & 0x03` |
| Total length | `be16(o+2)`. Also bounds the payload (removes Ethernet padding) |
| Identification | `be16(o+4)` |
| Flags | `be16(o+6) >> 13`: bit 1 = DF (don't fragment), bit 0 = MF (more fragments) |
| Fragment offset | `be16(o+6) & 0x1FFF`, in 8-byte units. If it is not 0, there is no transport header, so we mark `Fragment` |
| TTL, Protocol | `o+8`, `o+9` (1 ICMP, 6 TCP, 17 UDP) |
| Header checksum | `be16(o+10)`, **verified** |
| Source, destination | 4 bytes each at `o+12`, `o+16` |
| Options | bytes `o+20 .. o+IHL` |

**Checksum verification** (`internet_checksum`): add all 16-bit big-endian words of the header (checksum field included), fold the carries back in (`sum = (sum & 0xFFFF) + (sum >> 16)` until it fits in 16 bits), and invert. A correct header gives **0**. The same algorithm is used to build valid packets in the unit tests.

## 4.6 IPv6 (`decode_ipv6`)

```
0   4  version (4 bits = 6) | traffic class (8 bits) | flow label (20 bits)
4   2  payload length
6   1  next header
7   1  hop limit
8   16 source address
24  16 destination address
40  …  extension headers, then upper-layer header
```

From the first 32-bit word: `version = w >> 28`, `traffic class = (w >> 20) & 0xFF`, `flow label = w & 0xFFFFF`.

**Extension header chain.** While `next header` is Hop-by-Hop (0), Routing (43) or Destination Options (60), the header length is `(byte1 + 1) * 8`. Fragment (44) is always 8 bytes, and a non-zero offset means a later fragment. AH (51) is `(byte1 + 2) * 4`. Each extension's first byte is the next `next header`. The loop ends at TCP, UDP, ICMPv6 or anything else.

## 4.7 ARP (`decode_arp`)

For Ethernet/IPv4 ARP (hardware type 1, protocol 0x0800, sizes 6 and 4): operation (1 = request, 2 = reply), sender MAC, sender IP, target MAC, target IP. Summary: "Who has 192.168.0.1? Tell 192.168.0.115" or "192.168.0.1 is at xx:xx:…".

## 4.8 TCP (`parse_tcp`)

```
0   2  source port
2   2  destination port
4   4  sequence number
8   4  acknowledgment number
12  1  data offset (high 4 bits, ×4 bytes) | reserved | NS
13  1  CWR ECE URG ACK PSH RST SYN FIN
14  2  window
16  2  checksum
18  2  urgent pointer
20  …  options (data offset − 20 bytes)
```

- `data offset = (byte12 >> 4) * 4`, at least 20. The payload starts there.
- `flags = (byte12 & 1) << 8 | byte13`. That's 9 bits, named NS, CWR, ECE, URG, ACK, PSH, RST, SYN, FIN.
- **Options** (`tcp_options`): kind 0 = end, 1 = NOP (1 byte), otherwise `kind | length | data`: 2 MSS, 3 window scale (shift count), 4 SACK permitted, 5 SACK blocks, 8 timestamps (value and echo reply).
- Source and destination ports are also shown with their service name from `ports.rs` (e.g. `443 (HTTPS)`).

Note about checksums: macOS offloads TCP checksum computation to the network hardware, so outgoing packets captured on the Mac often carry an incomplete TCP checksum. We display the TCP checksum but only verify the IPv4 header checksum.

## 4.9 UDP, ICMP

UDP: source port, destination port, length (header + data), checksum, 8 bytes in total. The length also bounds the payload.

ICMP / ICMPv6: type, code, checksum, with names for common types (echo request/reply, unreachable, time exceeded, router/neighbor solicitation/advertisement).

## 4.10 DNS (`dns.rs`), parsed for UDP port 53

```
0   2  ID
2   2  flags (bit 15 QR = response, bits 11-14 opcode, bits 0-3 rcode)
4   2  question count
6   2  answer count
8   2  authority count
10  2  additional count
12  …  questions: NAME, TYPE(2), CLASS(2)
       answers:   NAME, TYPE(2), CLASS(2), TTL(4), RDLENGTH(2), RDATA
```

**Names** are sequences of length-prefixed labels: `07 example 03 com 00`. **Compression**: if a length byte has its two top bits set (`0xC0`), it and the next byte form a 14-bit **pointer** to an earlier position in the message where the name continues. `read_name` follows pointers (at most 16 jumps, to defeat malicious loops) and returns the position right after the *first* pointer, so parsing continues correctly. A records (type 1, 4 bytes) and AAAA records (type 28, 16 bytes) become IP addresses. CNAME, NS and PTR become names.

## 4.11 HTTP payload

`Decoded::is_http()` is true for TCP with source or destination port 80 and a non-empty payload. Responses (source port 80) are included too, so both directions of a page load are visible. The payload is `bytes[payload range]`, shown through `ascii_text`: printable bytes (0x20–0x7E) as characters, newline and tab kept, carriage returns dropped, everything else shown as `.`. The packet list shows the first line (`GET / HTTP/1.1`, `HTTP/1.1 200 OK`).

Try it: Managed mode, then `curl http://example.com` or open `http://neverssl.com`, then turn on the **HTTP** filter chip.

## 4.12 The user interface (`sniffer.rs`)

- **Packet list**: a table with fixed-width columns (number, time since the first packet, source, destination, protocol, length on the wire) and an **Info** column that takes the rest of the width and **wraps inside itself**. Only the protocol name is coloured (pastel: HTTP green, TCP lavender, UDP blue, DNS teal, ARP yellow, ICMP peach); bad-FCS rows have red info text. Rows can have different heights because of wrapping, yet the table still only lays out the visible rows: since the font is monospace, each row's height is computed up front as `ceil(characters / characters-per-line) × line height` (`packet_table`). 20 000 rows are kept, and the oldest are dropped.
- **Filter chips**: **Data frames only** (hides 802.11 management and control frames, which flood Monitor mode), **TCP**, **HTTP**. **Pause** stops adding packets. **Follow** keeps the list scrolled to the newest packet and turns off when you click a row.
- **Details pane** (bottom, resizable): the hex dump (offset, 16 bytes in hex, ASCII) has its own fixed-width panel on the right, sized exactly to one 16-byte row. The left side has one collapsible section per layer (`describe::sections`), then the HTTP payload. Every field is a fixed-width name followed by a value that wraps, so long values (the information-element list, DNS answers) never run into the hex dump. Each side scrolls separately and is clipped to its own panel.
