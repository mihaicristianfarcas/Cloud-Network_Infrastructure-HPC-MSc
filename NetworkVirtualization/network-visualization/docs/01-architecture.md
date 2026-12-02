# 1. Architecture

## 1.1 The big picture

The program is a single native window built with **egui** (through `eframe`). It has three tabs that share one packet stream. Only **one capture runs at a time**, because the Wi-Fi card is either in Monitor mode or in Managed mode, never both.

```
                       ┌──────────────────────── background threads ────────────────────────┐
                       │                                                                    │
  Wi-Fi card (en0) ──► │ capture thread (capture.rs)                                        │
     via libpcap/BPF   │   pcap next_packet() → raw bytes → packet::decode() → Decoded      │
                       │   └─ hopper thread (only in hopping mode): CoreWLAN set channel    │
                       │                                                                    │
  kernel socket table ►│ socket monitor thread (procnet.rs, only in Managed mode)           │
     via libproc       │   snapshot() every 1 s → Vec<SocketEntry>                          │
                       │                                                                    │
  ip-api.com / DNS ──► │ geo worker + reverse-DNS worker (lookup.rs)                        │
                       └───────────────────────────────┬────────────────────────────────────┘
                                                       │  one mpsc channel of `Event`
                                                       ▼
                       ┌──────────────────────── GUI thread (main.rs) ──────────────────────┐
                       │ drain_events():                                                    │
                       │   Event::Packet  → analyzer.ingest, auditor.ingest, sniffer.push   │
                       │   Event::Sockets → auditor.apply_sockets                           │
                       │   Event::Geo / Event::Reverse → auditor caches                     │
                       │ draw the selected tab                                              │
                       └────────────────────────────────────────────────────────────────────┘
```

### Why this shape

- **Parsing happens on the capture thread.** Each packet is decoded right after it is captured, so the GUI thread only receives ready-made `Decoded` structures and never stalls on byte crunching.
- **One channel, one enum.** Every background thread sends an `Event` (defined in `main.rs`) into the same `std::sync::mpsc` channel. The GUI drains the channel at the start of every frame. There is no shared mutable state and no locks.
- **Event-driven repaint.** Every thread that sends an event also calls `ctx.request_repaint()`, which wakes the GUI. With no traffic the GUI sleeps. The only timed repaint is in the auditor, which asks to be woken exactly when the next 1-second rate sample is due (`request_repaint_after`).

### The few timers in the program, and why each exists

| Timer | Where | Why there is no event to wait for instead |
|---|---|---|
| 250 ms pcap read timeout | `capture.rs`, `READ_TIMEOUT_MS` | `next_packet()` blocks. The timeout lets the thread notice the Stop button when the air is silent. libpcap's `breakloop` is not exposed for `next_packet`. |
| 300 ms channel dwell | `capture.rs`, `DWELL` | Channel hopping is by definition "stay N ms, then move". APs beacon about every 102 ms, so 300 ms catches about 3 beacons per AP. |
| 1 s socket-table refresh | `procnet.rs`, `REFRESH` | macOS has no public notification for "a socket was opened or closed". `park_timeout` is used so Stop wakes the thread immediately. |
| 1 s rate sample | `auditor.rs`, `TICK` | A rate in bits per second is by definition bytes counted over one second. |
| ip-api.com rate-limit wait | `geo.rs`, `wait_for_rate_limit` | The server tells us how long to wait (`X-Ttl` header). We wait exactly that long, only when the remaining quota (`X-Rl`) reaches 0. |

## 1.2 Modules

| File | Responsibility | Manual or library |
|---|---|---|
| `main.rs` | Window, tabs, toolbar, `Event` enum, start/stop of captures | egui widgets |
| `capture.rs` | Opens `en0` with libpcap (monitor or managed), reads packets, runs the channel hopper | libpcap for raw bytes; the rest is ours |
| `wlan.rs` | Disconnect from Wi-Fi, set channel | CoreWLAN (Apple framework) |
| `bytes.rs` | Big/little-endian readers, MAC/IP readers, hex dump, ASCII view | manual |
| `radiotap.rs` | Radiotap header parser | manual |
| `ieee80211.rs` | 802.11 MAC header, management body, information elements, channel↔frequency | manual |
| `security.rs` | RSN and WPA element parser, security summary | manual |
| `oui.rs` | Manufacturer lookup from the bundled IEEE registry (`data/manuf`) | manual parser of the text file |
| `packet.rs` | Top-level decoder: Ethernet, LLC/SNAP, IPv4, IPv6, ARP, TCP, UDP, ICMP | manual |
| `dns.rs` | DNS message parser with name compression | manual |
| `describe.rs` | Turns parsed headers into display rows and one-line summaries | manual |
| `analyzer.rs` | Network table, Wi-Fi icons, channel graph (Project 1) | drawing with egui primitives |
| `sniffer.rs` | Packet list, filters, detail tree, hex dump (Project 2) | egui widgets |
| `procnet.rs` | Socket table and application names (Project 3) | libproc (kernel calls) |
| `geo.rs` | Geolocation through hand-written HTTP/1.0 and JSON field extraction | std `TcpStream` only |
| `lookup.rs` | Background workers for geolocation and reverse DNS, private-address test | libc `getnameinfo` |
| `auditor.rs` | Connection table, per-connection rate, charts (Project 3) | manual |
| `ports.rs` | Port → service name table | manual |
| `ui_util.rs` | Pastel colours, line icons (Wi-Fi, list, pulse, play, stop, pause, clear), tab and icon-button widgets, sparkline, rate chart, number formatting | drawing with egui primitives |
| `theme.rs` | The visual style: dark neutral palette, accent `#d1dff6`, macOS system fonts (SF Pro / SF Mono), spacing, corner radii | egui style settings |
| `tests.rs` | Unit tests built from hand-crafted byte arrays | — |

## 1.3 Dependencies and what exactly each one does for us

| Crate | Used for | What it does **not** do |
|---|---|---|
| `pcap` (libpcap) | `Capture::from_device("en0").rfmon(..).open()`, `set_datalink(127)`, `next_packet()` returns `&[u8]` | No parsing at all. We never call libpcap's filter compiler or dissectors. |
| `objc2-core-wlan` | `CWInterface.disassociate()`, `supportedWLANChannels()`, `setWLANChannel:error:` | No scanning API is used (`scanForNetworks` would do Project 1's job for us). |
| `libproc` | `pids_by_type`, `listpidinfo<ListFDs>`, `pidfdinfo<SocketFDInfo>`, `pidpath` | Returns kernel structs. We interpret addresses, ports, byte order and states ourselves. |
| `libc` | `geteuid`, `getnameinfo` (reverse DNS) | — |
| `eframe` / `egui` / `egui_extras` | Window, widgets, painter (lines, polygons, text), full-width tables | The channel graph, Wi-Fi icons, sparklines and rate charts are drawn by our code from primitives. |
| `objc2`, `objc2-foundation` | Required types for CoreWLAN (`Retained`, `NSSet`) | — |

## 1.4 The `Decoded` structure

`packet::decode(linktype, bytes)` returns a `Decoded`. Every layer is optional because a frame may stop at any layer:

```
Decoded {
    radiotap:   Option<Radiotap>      Monitor mode only
    wifi:       Option<MacHeader>     Monitor mode only
    management: Option<Management>    beacon / probe body
    ethernet:   Option<Ethernet>      Managed mode only
    llc:        Option<LlcSnap>       802.11 data frames
    network:    Option<Network>       Ipv4 | Ipv6 | Arp | Other(ethertype)
    transport:  Option<Transport>     Tcp | Udp | Icmp | Fragment | Other(proto)
    dns:        Option<DnsMessage>    UDP port 53
    payload:    Range<usize>          byte range of the innermost payload inside the raw frame
    note:       Option<String>        "Encrypted payload", "Bad FCS", …
}
```

`payload` is a range into the original bytes, not a copy, so the HTTP view and the hex dump always show the real captured bytes.
