# 6. Code walkthrough

A file-by-file map of every type and function, in the order the data flows. Use it to answer "show me where X happens".

## main.rs: application shell

| item | what it does |
|---|---|
| `enum Event` | Everything a background thread can tell the GUI: `Packet(Box<CapturedPacket>)`, `CaptureStarted{linktype}`, `CaptureError`, `Sockets`, `Geo`, `Reverse`. The packet is boxed because it is much larger than the other variants. |
| `enum Tab`, `enum ModeChoice` | Selected tab; selected capture mode in the toolbar. |
| `struct App` | Owns the current `Capture`, the optional `SocketMonitor`, the event channel, and the three tab states (`Analyzer`, `Sniffer`, `Auditor`). |
| `main()` | Installs the termination-signal handler, creates the 1360×880 "Wi-Fi Toolkit" window, runs `App`, and restores Wi-Fi when the window loop returns. |
| `App::new` | Creates the channel, starts the lookup workers, finds the Wi-Fi interface name through CoreWLAN (fallback `en0`), checks `geteuid() == 0`. |
| `selected_mode` | `ModeChoice` (+ channel) → `capture::Mode`. |
| `start` / `stop` | Stop whatever runs; start a `Capture`; in Managed mode also start the `SocketMonitor`. |
| `drain_events` | Called first every frame. Moves all pending events into the tab states. A packet goes to analyzer, auditor and sniffer (the sniffer takes ownership). |
| `status_line` | "Capturing on en0, Monitor (channel hopping 1-13), 802.11 + Radiotap, channel 6". |
| `toolbar` | Tabs, mode and channel pickers (disabled while capturing), Start/Stop, status, root warning. Switching tab while idle preselects a sensible mode. |
| `impl eframe::App` → `ui` | Top panel = toolbar. Central panel = selected tab, with a hint when the running mode does not suit the tab. |
| `shutdown`, `on_exit`, `impl Drop` | Stop the capture and restore Wi-Fi when the window closes or the app quits. |
| `restore_wifi_on_termination_signals` | Blocks SIGINT/SIGTERM/SIGHUP and waits for them with `sigwait` on one thread, then restores Wi-Fi and exits. |

## capture.rs: talking to libpcap

| item | what it does |
|---|---|
| `HOP_CHANNELS`, `DWELL` | Channels 1–13, 300 ms each. |
| `enum Mode` | `MonitorHopping`, `MonitorFixed(ch)`, `Managed, stay connected`, with `is_monitor`, `label`. |
| `WIFI_DISCONNECTED_BY_US`, `restore_wifi` | Remember that we disconnected Wi-Fi; power-cycle it back exactly once. |
| `struct CapturedPacket` | Timestamp, original length on the wire, raw bytes, `Decoded`. |
| `Capture::start` | Spawns `capture_loop` and returns a handle with the stop flag and current-channel atomic. |
| `Capture::stop` | Sets the flag and joins the thread (at most one read timeout, 250 ms). |
| `capture_loop` | 1) Monitor → `disassociate()`. 2) Open `en0`: `rfmon(monitor)`, promiscuous, immediate mode (deliver each packet at once), snaplen 65535, 8 MB kernel buffer, 250 ms timeout. 3) Monitor → `set_datalink(127)`. 4) Read back the link type. 5) Start the hopper or set the fixed channel. 6) Loop: `next_packet` → copy → `packet::decode` → send `Event::Packet` → `request_repaint`. 7) On exit, stop and join the hopper. |
| `capture_loop` / `run_capture` | `capture_loop` disconnects (monitor), calls `run_capture` (open, read loop, everything above), then power-cycles Wi-Fi so macOS reconnects. |
| `hop_loop` | Opens its own `Radio` (CoreWLAN objects are created per thread) and cycles the channels. |

## wlan.rs: CoreWLAN

`Radio::open` (shared `CWWiFiClient` → default interface → supported channels), `name` (`en0`), `disassociate`, `power_cycle` (Wi-Fi off and on → auto-join), `set_channel(n)` (finds the 20 MHz `CWChannel` in the right band and calls `setWLANChannel:error:`). Every call into Objective-C is `unsafe` because objc2 cannot prove Apple's API contracts.

## bytes.rs: primitive readers

`be16`, `be32`, `le16`, `le32`, `le64` (explicit shifts, `Option` on out-of-bounds), `mac`, `ipv4`, `ipv6`, `fmt_mac`, `printable`, `ascii_text`, `hex_dump`.

## radiotap.rs

`FLAG_FCS_AT_END`, `FLAG_DATA_PAD`, `FLAG_BAD_FCS`; `FIELD_ALIGN_SIZE` (alignment and size of present bits 0–27); `struct Radiotap`; `has_flag`; `parse` (header, present words, aligned walk over the fields).

## ieee80211.rs

| item | what it does |
|---|---|
| `TYPE_*`, `SUBTYPE_*` | Frame type and subtype constants. |
| `struct MacHeader` | Version, type, subtype, flags, duration, addresses 1–4, sequence, QoS, header length. |
| `is_to_ds`, `is_from_ds`, `protected`, `order` | Frame-control flag bits. |
| `destination`, `source`, `bssid` | ToDS/FromDS address table. |
| `kind` | Human name of each type/subtype. |
| `parse_header` | Builds `MacHeader`, computing the header length per type. |
| `struct Elements`, `parse_elements` | Tag/length/value walk; SSID, rates, DS channel, country, RSN, HT primary channel, WPA vendor element. |
| `struct Management`, `privacy`, `ssid` (control characters replaced), `security` (+ WPS), `standard` (Wi-Fi 4/5/6/7, g, b), `channel_width` | Beacon / probe body. |
| `parse_management` | Fixed 12 bytes + elements for beacon and probe response; elements only for probe request. |
| `freq_to_channel`, `channel_to_freq` | 2.4 / 5 / 6 GHz formulas. |

## security.rs

`struct CipherInfo`, `parse_suites` (RSN / WPA body), `cipher_name`, `akm_name`, `summary` (Open / WEP / WPA / WPA2 / WPA3, Personal / Enterprise, ciphers).

## oui.rs

`MANUF` (the registry compiled in), `registry` (parsed once, lazily, `OnceLock`), `mask`, `parse`, `lookup` (36 → 28 → 24 bits), `vendor`, `vendor_short` (with broadcast, multicast, randomized special cases).

## packet.rs

Header structs `Ethernet`, `LlcSnap`, `Ipv4`, `Ipv6`, `Arp`, `Tcp`, `Udp`, `Icmp`; enums `Network`, `Transport`; `struct Decoded` with `ips`, `ports`, `ip_length`, `is_http`. Functions: `decode`, `decode_radio`, `decode_llc`, `decode_ethernet`, `decode_ethertype`, `internet_checksum`, `decode_ipv4`, `decode_ipv6`, `decode_arp`, `decode_transport`, `parse_udp`, `parse_tcp`, `tcp_options`.

## dns.rs

`DnsMessage`, `DnsQuestion`, `DnsAnswer`, `DnsData`; `read_name` (labels + compression pointers, loop guard); `parse`; `type_name`.

## describe.rs: presentation of parsed data

Flag tables (`RADIOTAP_FLAGS`, `CHANNEL_FLAGS`, `FRAME_CONTROL_FLAGS`, `CAPABILITY_FLAGS`, `TCP_FLAGS`), `flag_names`, `with_flags`, `mac_with_vendor`, `endpoint`, `port_text`, `protocol_name`, `ethertype_name`, `icmp_name`, `dns_data`, `dns_summary`. Then `summary` (one row of the packet list) and `sections` (detail tree), built from one `*_fields` function per header.

## analyzer.rs: Project 1 UI

`struct Network`, `display_ssid`, `peak`, `level_at` (height of a network's hump at any channel; used for drawing, hover hit-testing and counting), `SortBy`, `Analyzer` (with `min_signal`, `selected`), `congestion_color`, `faded`, `ingest` (§3.7), `ui` (expiry, header, slider, legend, graph, table), `channel_graph` (§3.8: axes, counts, hover/click focus, curves, non-overlapping labels), `network_table` (click an SSID to highlight).

## sniffer.rs: Project 2 UI

`PacketRow`, `Sniffer`, `protocol_color`, `push` (summary computed once, 20 000-row ring), `visible` (filters), `ui` (header, chips, details panel), `packet_table` (full-width table, Info column wraps, row heights computed from the monospace character width), `details` (fixed hex panel on the right, wrapping field rows on the left), `field_row`.

## procnet.rs, lookup.rs, geo.rs, auditor.rs: Project 3

- `procnet.rs`: `SocketEntry`, `tcp_state`, `address`, `parse_socket`, `app_name`, `snapshot`, `SocketMonitor`.
- `lookup.rs`: `Lookups` (two channels to two workers), `geo_worker`, `reverse_worker`, `reverse` (`getnameinfo`), `is_local_scope`.
- `geo.rs`: `Geo`, `HttpResponse` + `header`, `parse_http`, `http_get`, `json_string`, `wait_for_rate_limit`, `query`.
- `auditor.rs`: `ConnKey`, `Connection` (`rate`, `active`), `GeoState`, `Auditor` with `ingest`, `apply_sockets`, `apply_geo`, `apply_reverse`, `tick`, `host_name`, `location`, `ui`.

## theme.rs

`apply(ctx)` runs once at start-up. It loads SF Pro and SF Mono from `/System/Library/Fonts` when present (otherwise egui's built-in fonts stay), sets text sizes, spacing and rounded corners, and replaces egui's default dark colours with the app palette: `BG`, `SURFACE`, `RAISED`, `HOVER`, `BORDER`, `TEXT`, `MUTED` and the accent `ACCENT = #d1dff6`. Status colours are pastels (green `#a8e0b6`, yellow `#f6dea0`, red `#f4aca8`, in `ui_util.rs`).

## ui_util.rs, ports.rs

Widgets: `Icon` + `paint_icon` (minimal line icons drawn from lines, arcs and polygons, no icon font), `tab` (icon + label + accent underline), `icon_button` (filled or neutral button with an icon), `header` (title, muted detail, right-aligned controls), `hint`, `chip` (toggle), `column_header`, `color_dot`, `ago` ("now", "5 s ago"). Wide tables (networks, packets, connections) use `egui_extras::TableBuilder` so they fill the window width.

Colours and thresholds, `network_color`, `signal_color`, `signal_level`, `wifi_icon`, `format_bps`, `format_bytes`, `series_points`, `sparkline`, `rate_chart`; `ports::service`.

## tests.rs

Hand-built byte arrays for: Radiotap alignment; a complete beacon with RSN (WPA2/WPA3 transition); FCS stripping and the bad-FCS flag; hidden SSID, Open, WEP; Ethernet + IPv4 (valid checksum) + TCP + HTTP; 802.11 data + LLC/SNAP + IPv4 + TCP + HTTP; DNS response with a compression pointer; HTTP + JSON parsing; OUI lookup. `live_smoke` (ignored by default) touches the real socket table, reverse DNS and ip-api.com.
