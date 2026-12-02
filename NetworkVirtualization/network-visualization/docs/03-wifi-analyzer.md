# 3. WiFi Analyzer (Project 1)

The analyzer turns raw monitor-mode frames into a list of networks. The full path of one beacon:

```
raw bytes ──► radiotap::parse ──► ieee80211::parse_header ──► ieee80211::parse_management
              (signal, freq,      (type=0 mgmt, subtype=8,     (timestamp, interval,
               flags, FCS)         BSSID = address 3)           capability, elements)
                                                                    │
         analyzer::ingest ◄── security::summary ◄── parse_elements ◄┘
         (one row per BSSID)   (RSN / WPA)          (SSID, channel, RSN, WPA, …)
```

All multi-byte numbers in Radiotap and 802.11 are **little-endian**. Network protocols (IP, TCP, DNS) are **big-endian**. `bytes.rs` has both kinds of readers, written with explicit shifts:

```rust
le16(d, i) = d[i] | d[i+1] << 8
be16(d, i) = d[i] << 8 | d[i+1]
```

Every reader returns `Option`, so a truncated frame makes the parser stop cleanly instead of panicking.

---

## 3.1 Radiotap header (`radiotap.rs`)

Radiotap is metadata the **driver** adds in front of each frame: how strong it was, on which frequency, at which rate.

```
offset  size  field
0       1     it_version  (always 0)
1       1     it_pad
2       2     it_len      total Radiotap length (LE) → where the 802.11 frame starts
4       4     it_present  bitmask of which fields follow (LE)
8       4     it_present  (more bitmasks while bit 31 of the previous one is set)
…             fields, in bit order, each aligned to its natural size
```

### Present bits we interpret

| bit | field | align | size | we store |
|---|---|---|---|---|
| 0 | TSFT | 8 | 8 | `tsft` (µs MAC timestamp) |
| 1 | Flags | 1 | 1 | `flags` |
| 2 | Rate | 1 | 1 | `rate` (units of 500 kb/s) |
| 3 | Channel | 2 | 4 | `frequency` (MHz) + `channel_flags` |
| 5 | dBm antenna signal | 1 | 1 | `signal` (signed i8) |
| 6 | dBm antenna noise | 1 | 1 | `noise` |
| 11 | Antenna | 1 | 1 | `antenna` |

The other bits (FHSS, lock quality, TX power, RX flags, MCS, A-MPDU, VHT, HE, …) are in the `FIELD_ALIGN_SIZE` table only so we know **how many bytes to skip** and how to align.

### The alignment rule

Each field starts at an offset that is a multiple of its alignment, measured from the start of the Radiotap header. The parser does:

```rust
offset = offset.div_ceil(align) * align;   // round up
read field at offset
offset += size;
```

**Worked example** with Apple's fields and a single present word `0x0000086F` (bits 0,1,2,3,5,6,11):

```
0..8    header (version, pad, len, present)
8..16   TSFT       (align 8: 8 is already a multiple of 8)
16      Flags
17      Rate
18..22  Channel    (align 2: 18 is even) → freq u16, flags u16
22      Signal     (e.g. 0xA7 = -89 dBm as i8)
23      Noise
24      Antenna
it_len = 25
```

If there are **two** present words, fields start at 12, and TSFT has to move to 16: four padding bytes are skipped. That is the reason for the alignment logic. Without it, every field after TSFT would be read from the wrong place.

**Extended bitmaps.** While bit 31 of a present word is set, another 32-bit word follows (`loop` in `parse`). Fields described by the first word come first in the data, so the parser reads the first word's fields in order and ignores fields of later words. It needs nothing from them.

### Flags we act on

| bit | meaning | effect |
|---|---|---|
| 0x10 | FCS at end | last 4 bytes of the frame are the CRC-32 → removed before parsing (`decode_radio`) |
| 0x20 | data pad | padding between the 802.11 header and the body to a multiple of 4 |
| 0x40 | bad FCS | the frame was corrupted in the air → **the analyzer ignores it**, the sniffer marks it `[bad FCS]` in red |

In the first capture log, a bad-FCS beacon showed the SSID `1edM-~dbec`. That garbage is exactly why we drop these frames.

---

## 3.2 IEEE 802.11 MAC header (`ieee80211.rs`, `parse_header`)

```
offset  size  field
0       2     Frame Control
2       2     Duration / ID
4       6     Address 1
10      6     Address 2          (absent in ACK and CTS)
16      6     Address 3          (management and data)
22      2     Sequence Control   (management and data)
24      6     Address 4          (data, only when ToDS=1 and FromDS=1)
+0/2    2     QoS Control        (QoS data subtypes, subtype bit 3 set)
+0/4    4     HT Control         (when the Order bit is set)
```

### Frame Control, the first two bytes

```
byte 0:  b7 b6 b5 b4 | b3 b2 | b1 b0
          subtype    | type  | version
byte 1:  0x01 ToDS  0x02 FromDS  0x04 MoreFrag  0x08 Retry
         0x10 PwrMgt  0x20 MoreData  0x40 Protected  0x80 Order(+HTC)
```

Code: `version = b0 & 0x03`, `type = (b0 >> 2) & 0x03`, `subtype = b0 >> 4`, `flags = b1`.

Types: 0 = management, 1 = control, 2 = data, 3 = extension. Beacon = type 0 / subtype 8, so the first byte is `0x80`. You can see it in any beacon's hex dump.

### Which address is which

Management frames: A1 = destination, A2 = source, A3 = **BSSID**. For data frames it depends on ToDS/FromDS (`destination()`, `source()`, `bssid()`):

| ToDS | FromDS | A1 | A2 | A3 | A4 | meaning |
|---|---|---|---|---|---|---|
| 0 | 0 | DA | SA | BSSID | – | ad-hoc / direct |
| 1 | 0 | BSSID | SA | DA | – | station → AP |
| 0 | 1 | DA | BSSID | SA | – | AP → station |
| 1 | 1 | RA | TA | DA | SA | mesh / WDS bridge |

Control frames (ACK, CTS, RTS, Block Ack) only have a receiver (A1) and, for most of them, a transmitter (A2).

**Header length.** Computed while parsing (24 for management and data, +6 for A4, +2 for QoS, +4 for HT control; 10 for ACK/CTS; 16 for other control frames). The body starts there, rounded up to 4 if the Radiotap data-pad flag is set.

---

## 3.3 Beacon and probe response body (`parse_management`)

```
offset  size  field
0       8     Timestamp          AP's TSF clock, µs (LE)
8       2     Beacon interval    in Time Units, 1 TU = 1024 µs (usually 100 → 102.4 ms)
10      2     Capability info    bit 0 ESS, bit 1 IBSS, bit 4 PRIVACY, bit 5 short preamble, bit 10 short slot …
12      …     Information elements (tag, length, value)*
```

Probe requests have no fixed part, only elements. They are parsed too, so the sniffer can show which SSIDs phones are looking for.

### Information elements (`parse_elements`)

Every element is `id (1 byte) | length (1 byte) | value (length bytes)`. The loop reads `id` and `len`, slices the value, and moves `i += 2 + len`. If an element claims more bytes than remain, the loop stops. Elements we decode:

| id | name | what we take |
|---|---|---|
| 0 | SSID | network name, 0–32 bytes. Empty or all zero bytes means **hidden network** |
| 1, 50 | Supported / Extended rates | rates in 500 kb/s units, bit 7 = "basic rate" (masked off) |
| 3 | DS Parameter Set | **current channel** (1 byte) |
| 7 | Country | 2-letter country code |
| 48 | RSN | WPA2/WPA3 security (below) |
| 45 | HT Capabilities | present → the AP supports 802.11n (Wi-Fi 4) |
| 61 | HT Operation | byte 0: primary channel (fallback when there is no DS element, e.g. 5 GHz). Byte 1: bits 0–1 secondary channel offset (1 = above, 3 = below), bit 2 "any channel width". Both set → **40 MHz** |
| 191 | VHT Capabilities | present → 802.11ac (Wi-Fi 5) |
| 192 | VHT Operation | byte 0 channel width: 1 → **80 MHz**, 2/3 → **160 MHz** |
| 221 | Vendor specific | `00:50:F2` type `01` = legacy **WPA** element; `00:50:F2` type `04` = **WPS** (Wi-Fi Protected Setup, shown as ", WPS" after the security) |
| 255 | Element ID Extension | the first value byte is the extension id: 35 = HE Capabilities → 802.11ax (**Wi-Fi 6**), 108 = EHT Capabilities → 802.11be (**Wi-Fi 7**) |

**Wi-Fi standard** (`Management::standard`): the newest capability element present wins (EHT > HE > VHT > HT). Without any of them, a rate above 11 Mb/s means 802.11g (OFDM), otherwise 802.11b.

**Channel width** (`Management::channel_width`): VHT operation width if present, else 40 MHz when the HT operation element says so, else 20 MHz.

**SSID cleaning**: corrupted frames and some odd APs put control bytes (newline, tab, etc.) in the SSID. `Management::ssid` replaces every control character with `.` so a name can never break a table row.

The id and length of every element are also kept (`list`) and shown in the sniffer's detail pane.

---

## 3.4 Security (`security.rs`)

### RSN element layout (id 48), shared by the WPA element after its 4-byte OUI+type

```
2   version (1)
4   group cipher suite           OUI(3) + type(1)
2   pairwise suite count n
4n  pairwise cipher suites
2   AKM suite count m
4m  AKM suites
2   RSN capabilities (optional)
```

`parse_suites` reads these in order. Any field may be missing (the standard allows truncation), and the function returns what it got.

Suite types (OUI `00-0F-AC` for RSN, `00-50-F2` for WPA):

| cipher type | name | AKM type | name |
|---|---|---|---|
| 1 | WEP-40 | 1 | 802.1X (Enterprise) |
| 2 | TKIP | 2 | PSK (Personal) |
| 4 | CCMP-128 (AES) | 3/4 | FT-802.1X / FT-PSK |
| 5 | WEP-104 | 5/6 | 802.1X-SHA256 / PSK-SHA256 |
| 8/9 | GCMP-128/256 | 8/9 | SAE / FT-SAE (WPA3-Personal) |
| 10 | CCMP-256 | 11/12 | Suite-B (WPA3-Enterprise) |
| | | 18 | OWE (Enhanced Open) |
| | | 24/25 | SAE-EXT-KEY |

### From elements to a label (`summary`)

1. No RSN and no WPA element: Privacy bit set → **WEP**, otherwise **Open**.
2. WPA element present → generation "WPA".
3. RSN has PSK or 802.1X AKM → "WPA2". RSN has SAE or Suite-B → "WPA3". Both → "WPA2/WPA3" (transition mode).
4. Any 802.1X / Suite-B AKM → "-Enterprise". PSK / SAE → "-Personal".
5. Only OWE → "OWE (Enhanced Open)".
6. Pairwise ciphers are appended: `WPA2-Personal (CCMP-128)`, `WPA/WPA2-Personal (TKIP+CCMP-128)`.

---

## 3.5 Manufacturer (`oui.rs`)

The first 3 bytes of a MAC address are the **OUI**, assigned by the IEEE to a manufacturer. The registry is bundled as `data/manuf` (Wireshark's tab-separated export of the IEEE MA-L/MA-M/MA-S registries; IEEE's own site refuses automated downloads). It is compiled into the binary with `include_str!`.

Parsing (`parse`): for each non-comment line, split on tabs → `prefix`, `short name`, `long name`. The prefix is `18:D6:C7` (24 bits) or `00:55:DA:10/28` (28 bits) or `/36`. The hex bytes are folded into a 48-bit integer and stored in a `HashMap` keyed by `(bits, prefix & mask)`.

Lookup (`lookup`): turn the MAC into a 48-bit integer, then try the most specific block size first: 36, 28, then 24 bits. Before that:
- all `ff` → "Broadcast"; bit 0 of byte 0 set → "Multicast";
- not found and **bit 1 of byte 0** (locally administered) set → "Locally administered (randomized)". Modern phones and many APs' secondary SSIDs use such random MACs. Example from the log: `f2:9e:28:…` (0xf2 = 1111 0010, bit 1 set).

---

## 3.6 Channel and frequency (`freq_to_channel`, `channel_to_freq`)

| band | formula | range |
|---|---|---|
| 2.4 GHz | f = 2407 + 5 × ch | ch 1–13 → 2412–2472 MHz; ch 14 = 2484 MHz (special case) |
| 5 GHz | f = 5000 + 5 × ch | ch 36 → 5180 MHz … ch 165 → 5825 MHz |
| 6 GHz | f = 5950 + 5 × ch | when the radio frequency is ≥ 5925 MHz |

Channel priority in `analyzer::ingest`: DS Parameter Set → HT Operation primary channel → derived from the Radiotap frequency. The displayed frequency is computed from that channel, not from the Radiotap frequency, because of adjacent-channel leakage (see document 2).

---

## 3.7 Building the network table (`analyzer.rs`, `ingest`)

Accepted frames: valid FCS, type management, subtype Beacon (8) or Probe Response (5). Key = BSSID (address 3). For each frame:
- **SSID**: if the beacon carries a name, store it. If it is hidden, mark `hidden`. A hidden network's name is often revealed later by a probe response, so we keep the name if we learned it once ("Name (hidden)").
- **Signal**: the Radiotap dBm signal is updated **only when the radio was tuned to the AP's own channel** (or when we have no reading yet). A beacon heard from the neighbouring channel is attenuated by the filter and would show an artificially low value. A reading of **0 dBm is discarded**: Apple's driver occasionally reports 0 when it has no measurement (seen live on two networks), and a real received signal is always far below 0 dBm.
- **Security**, **channel**, **frequency** recomputed from the latest beacon. **Beacon count** incremented. **Last seen** updated.
- **Manufacturer** looked up once when the BSSID is first seen.
- **Standard**, **channel width** and **country** are refreshed from every beacon (§3.3).
- **Colour**: each new BSSID gets the next colour from a 12-colour palette, so the curve in the graph and the SSID in the table share a colour.

Networks not heard for 30 s are removed while capturing.

## 3.8 Visuals

### Network table

A full-width table (`egui_extras::TableBuilder`): signal icon, network name (with its graph colour), signal, channel, channel width, frequency, Wi-Fi standard, security, country, AP MAC, manufacturer (takes the remaining width, full name on hover), beacon count, and time since last seen. Click a row to highlight its hump in the graph.

### Signal colours and icon (`ui_util.rs`)

| signal | colour | lit arcs |
|---|---|---|
| ≥ −60 dBm | green | 3 |
| −60 … −75 dBm | yellow | 2 |
| < −75 dBm | red | 1 |

`wifi_icon` draws a small (16 × 12 px) dot and three thin concentric arcs from −135° to −45° (pointing up). The lit ones use the signal colour; the unlit ones are almost invisible. dBm is logarithmic: −60 is 1000× stronger than −90.

### Channel graph (`channel_graph`)

**How to read it, in one sentence each:**
- Every coloured **hump is one network**.
- The **centre** of the hump is the channel the network uses.
- The **height** is how strongly your Mac receives it (higher = stronger = closer).
- The **width** (±2 channels) is the slice of spectrum its 20 MHz signal occupies.
- Where humps **overlap**, those networks hear each other and have to take turns to transmit. That is congestion, and it slows everyone down.
- The numbers under the axis count how many (shown) networks are present at each channel. The green text proposes the least crowded of 1 / 6 / 11.

Like Android WiFi Analyzer:
- x axis: channels, drawn from −1 to 15 so that curves of channels 1 and 13 fit. Mapping `x = left + (ch + 1)/16 × width`.
- y axis: −100 dBm (bottom) to −20 dBm (top). Mapping `y = bottom − (dBm + 100)/80 × height`.
- Each network is a **parabola** centred on its channel, reaching its signal level at the centre and −100 dBm at ±2 channels. That spread mirrors a 20–22 MHz transmission over channels spaced 5 MHz apart:
  `level(x) = −100 + (signal + 100) × (1 − ((x − ch)/2)²)`
  It is drawn as a filled convex polygon (translucent fill + solid outline) with the SSID at the peak. Weaker networks are drawn first, so strong ones are on top.
- Under each channel number: **how many networks are present at that channel**, i.e. how many humps are above the floor there (`level_at(c) > −100`, which means |ch − c| ≤ 1). The count matches what you see on the graph. Colours: green (≤ 2), yellow (3–5), red (≥ 6).
- Top right: the least congested of the three non-overlapping channels **1 / 6 / 11** (5 channels = 25 MHz apart, so their 20 MHz signals don't overlap), which is the practical recommendation for a new AP.

**Readability features**, needed because a city apartment easily shows 100+ networks:
- **Minimum-signal slider** (default −85 dBm): very weak networks are far away and barely interfere, so they are hidden from the graph, the counts and the table. The header shows "N networks, M shown".
- **Label placement**: labels are laid out with their real text size (`layout_no_wrap`), strongest network first, and a label that would overlap one already placed is skipped. Nothing is drawn on top of other text.
- **Highlight**: hovering a hump selects the innermost network under the cursor (the weakest one whose curve contains the mouse point). Clicking a hump or an SSID in the table pins it. The focused network is drawn opaque with a thick outline and its details are printed above the graph. All other humps fade.
