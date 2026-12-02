# 7. Presentation guide

## 7.1 Before the presentation

- `cargo build --release` (as your user, not root).
- Make sure your Wi-Fi network is remembered, so it reconnects after Monitor mode.
- Have a terminal ready for `curl http://example.com`.
- Optional: open `docs/03-wifi-analyzer.md` §3.1 (Radiotap example) and §3.2 (address table). They are the two most likely whiteboard questions.

## 7.2 Demo script (about 8 minutes)

1. **Start**: `sudo ./target/release/network-visualization`. Point out the three tabs and the mode selector. One capture at a time, because the card is either in Monitor or in Managed mode.
2. **WiFi Analyzer** (Analyzer tab): `Monitor, hop channels` → Start.
   - The status bar shows `802.11 + Radiotap` (link type 127) and the channel changing every 300 ms. Explain: libpcap `rfmon` + Radiotap link type, CoreWLAN for disconnecting and hopping.
   - After about 4 s the table fills: icons coloured by signal, SSID, BSSID, manufacturer (from the IEEE OUI registry), dBm, channel, frequency (computed from the channel), security (from RSN/WPA elements).
   - Channel graph: "each hump is a network; centre = channel, height = signal, width = the spectrum it occupies; overlapping humps share airtime". Hover a hump to highlight it, click an SSID in the table to pin it. Move the minimum-signal slider to show how weak far-away networks disappear. Network count per channel underneath; recommended channel among 1/6/11.
   - Show a hidden network and a "Locally administered (randomized)" manufacturer, and explain both.
3. **Packet Sniffer in Monitor mode**: switch to the Sniffer tab, Stop, choose `Monitor, fixed channel` with your AP's channel, Start.
   - Click a beacon: Radiotap fields (signal, frequency, flags), the 802.11 header (type 0 / subtype 8, the addresses and their meaning), the beacon body and every information element, and the hex dump (first byte `80` after the Radiotap header).
   - Click a data frame: Protected flag set, so "Encrypted payload". Explain why IP isn't visible here.
   - Turn on the "Data frames only" chip to hide beacons and control frames.
4. **Packet Sniffer in Managed mode**: Stop, choose `Managed, stay connected`, Start. Run `curl http://example.com`. Turn on the **HTTP** chip.
   - Select the GET: Ethernet header (and why it is Ethernet), IPv4 with every field and "checksum valid", TCP with flags/options, and the ASCII HTTP request. Select the `HTTP/1.1 200 OK` response too.
   - Turn the chip off again: DNS queries/responses (the `example.com` lookup), ARP, IPv6, QUIC on UDP 443.
5. **Connection Auditor**: still Managed, switch to the Auditor tab.
   - Rows per 4-tuple, application name (e.g. Microsoft Teams, Google Chrome), protocol, DNS host, service, city and country, live rate and sparkline.
   - Start a download or a YouTube video and click its row: the large chart follows it in real time.
   - Point out the row for `ip-api.com` itself: the geolocation lookups are visible in the tool.
6. **Code**: open `packet.rs` → `decode_ipv4`, and `radiotap.rs` → `parse`, to show the manual byte parsing. Run `cargo test` to show the parsers verified against hand-built packets.

## 7.3 Likely questions and answers

**Q: How did you get Monitor mode on a Mac?**
libpcap's `pcap_set_rfmon` plus selecting link type 127 (Radiotap). We verified that it only delivers frames when the interface is *not* associated: 0 frames while connected, beacons immediately after disconnecting. So the app calls CoreWLAN `disassociate()` first.

**Q: Your card listens to one channel at a time. How do you see all 13?**
Channel hopping with CoreWLAN `setWLANChannel` every 300 ms. A beacon comes every 102.4 ms (100 TU), so each AP is heard about 3 times per visit. A full sweep takes 3.9 s.

**Q: Why might an AP's channel differ from the frequency in Radiotap?**
2.4 GHz channels are 20–22 MHz wide but 5 MHz apart, so a radio on channel 6 hears strong APs on 4–8. We take the AP's channel from its DS Parameter Set element, compute the frequency from that, and only trust the signal level when the radio was tuned to the AP's own channel.

**Q: What is Radiotap, and why the alignment?**
A header the driver prepends with physical-layer metadata. The `present` bitmask says which fields follow; each field is aligned to its natural size from the header start. Example: with two present words, data starts at 12 but TSFT (8 bytes) must start at 16, so 4 bytes are padding.

**Q: How do you know a frame is a beacon?**
Frame-control byte 0: bits 2–3 = type (0 = management), bits 4–7 = subtype (8 = beacon), giving `0x80`. The BSSID is address 3.

**Q: How do you determine the security type?**
Capability Privacy bit (bit 4) and the RSN element (id 48): group cipher, pairwise ciphers, AKM suites. AKM 2 = PSK → WPA2-Personal; 8 = SAE → WPA3-Personal; 1 = 802.1X → Enterprise; both PSK and SAE → WPA2/WPA3 transition. A vendor element `00:50:F2:01` means legacy WPA. Privacy without RSN/WPA means WEP; neither means Open.

**Q: Where does the manufacturer come from?**
The first 3 bytes (OUI) are assigned by the IEEE. We bundle the registry and parse it ourselves, longest prefix first (36/28/24 bits). If bit 1 of the first byte is set, the address is locally administered (randomized), so it has no manufacturer.

**Q: Why does the sniffer show Ethernet and not 802.11 in Managed mode?**
macOS delivers managed Wi-Fi traffic to BPF already converted to Ethernet II. The SA/DA are the same addresses. In Monitor mode we parse the real 802.11 header.

**Q: Why can't you see IP/TCP in Monitor mode?**
WPA2/WPA3 encrypt every data frame body (CCMP). The Protected bit tells us. Without the key and the 4-way handshake it can't be decrypted. On an open network, or in Managed mode, the same decoder continues into LLC/SNAP → IP → TCP.

**Q: How is the IPv4 checksum verified?**
Sum all 16-bit words of the header, fold carries back in, invert. A correct header gives 0.

**Q: How do you find HTTP?**
TCP with port 80 on either side and a non-empty payload. The payload is the bytes after the TCP data offset, printed as ASCII with non-printable bytes as `.`.

**Q: What does libpcap do for you, exactly?**
It opens the BPF device, sets monitor mode and the link type, and gives us each packet as a byte slice. No filters, no dissectors. Everything after that byte slice is our code.

**Q: How does the auditor know which application owns a connection?**
libproc: list all PIDs → their file descriptors → for sockets, read `socket_fdinfo` (addresses, ports, TCP state). The path from `proc_pidpath` gives the `.app` name. Ports are stored big-endian in the kernel struct.

**Q: How do you measure the bit rate of a connection?**
We capture in Managed mode, match every packet to its 4-tuple, add its IP length to a counter, and once per second compute bytes × 8 / elapsed seconds. 60 samples are kept and drawn as graphs.

**Q: DNS names, how?**
Primarily by parsing DNS replies we capture (with name-compression pointers), mapping each answered IP to the queried name. Fallback: reverse DNS (PTR) via `getnameinfo`.

**Q: Geolocation?**
ip-api.com over a TCP socket. We write the HTTP/1.0 request ourselves, parse the status line, headers and JSON fields by hand, never send private IPs, and obey the server's `X-Rl`/`X-Ttl` rate-limit headers.

**Q: Why Rust / egui?**
Rust gives memory-safe byte parsing: every read is bounds-checked, and our readers return `Option`, so malformed or truncated packets can't crash the program. egui is an immediate-mode GUI, which lets us draw the graph and icons from primitives with very little code.

**Q: Why are the humps exactly that shape?**
It's a visual model, not a measured spectrum: a parabola that peaks at the received signal on the AP's channel and reaches the floor (−100 dBm) 2 channels away, because a 20 MHz signal spans 4 × 5 MHz channel steps. It shows at a glance which networks sit on top of each other.

**Q: Stopping the capture: how does Wi-Fi come back?**
macOS does not rejoin after a programmatic disassociation, so after closing the monitor capture we power-cycle the Wi-Fi interface with CoreWLAN. On power-on macOS auto-joins the known network.

**Q: Limitations?**
Monitor mode disconnects Wi-Fi. Hopping covers 2.4 GHz (5 GHz is available as a fixed channel). No decryption of WPA traffic. Rates only cover the captured Wi-Fi interface. TCP checksums of outgoing packets are not verified because of hardware offload. Geolocation needs internet and is rate-limited.
