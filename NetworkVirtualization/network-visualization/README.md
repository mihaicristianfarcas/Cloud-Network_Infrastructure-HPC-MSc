# WiFi Analyzer, Packet Sniffer, Connection Auditor (Rust, macOS)

One desktop application, written in Rust for macOS, that implements the three projects of the assignment:

| # | Project | Status | Where |
|---|---------|--------|-------|
| 1 | **WiFi Analyzer**: Wi-Fi icons coloured by signal, channel graph for channels 1–13, SSID, AP MAC, manufacturer, signal, channel, frequency, security for every network. The interface runs in **Monitor mode**, disconnected, and **management frames are parsed by hand** from the Radiotap + 802.11 bytes. | done | `Analyzer` tab |
| 2 | **Packet Sniffer**: 802.11 / Ethernet header, IPv4 (all fields), TCP (all fields), ASCII HTTP payload for port 80. Works in **both Monitor and Managed mode**. Extras: IPv6, UDP, ICMP, ARP, DNS, hex dump. | done | `Sniffer` tab |
| 3 | **Connection Auditor** (bonus; not required because Project 1 runs in real Monitor mode): every TCP/UDP 4-tuple, real-time bit rate per connection drawn as graphs, owning application, DNS name, port type, country and city. | done | `Auditor` tab |

All packet parsing (Radiotap, 802.11 MAC header, beacon body, information elements, RSN/WPA, LLC/SNAP, Ethernet, IPv4, IPv6, ARP, TCP, UDP, ICMP, DNS, HTTP response parsing for geolocation, JSON fields, the IEEE OUI registry) is written by hand on raw byte slices. Libraries are used only for what the operating system has to do: libpcap hands over raw bytes, CoreWLAN switches the radio channel, libproc lists sockets, egui draws pixels.

## Requirements

- macOS on Apple Silicon or Intel with a built-in Wi-Fi card (tested on macOS 27.2.1, `en0`).
- Rust toolchain (`cargo`), Xcode Command Line Tools (needed for libpcap headers).
- Root privileges at run time: BPF devices (`/dev/bpf*`) belong to `root`.

## Build and run

```sh
cargo build --release
sudo ./target/release/network-visualization
```

Do **not** use `sudo cargo run`: Cargo would write root-owned files into `target/` and `~/.cargo`.

Run the parser unit tests (no root needed):

```sh
cargo test
```

## Using it

1. **WiFi Analyzer.** Choose `Monitor, hop channels`, then press **Start**. The app disconnects Wi-Fi, switches `en0` to monitor mode and hops across channels 1–13 (300 ms each). Networks appear within one sweep, about 4 s.
2. **Packet Sniffer.** Choose any mode:
   - `Managed, stay connected`: stay connected and see full Ethernet/IP/TCP/HTTP. Try `curl http://example.com` to see an HTTP payload.
   - `Monitor, fixed channel N`: raw 802.11 frames on one channel. Data frames of WPA2/WPA3 networks are encrypted, so only their 802.11 headers can be decoded.
3. **Connection Auditor.** Choose `Managed, stay connected` and press **Start**. Connections, applications, rates, hosts and locations update every second.

When a Monitor capture stops, the app turns Wi-Fi off and on again (CoreWLAN `setPower`), which makes macOS auto-join your known network. A plain disassociation is not undone by macOS on its own.

## Documentation

Everything is explained in `docs/`. The code has no comments, by requirement.

1. [Architecture](docs/01-architecture.md): threads, data flow, modules, libraries and why.
2. [macOS, Wi-Fi modes and capture](docs/02-macos-wifi-and-capture.md): monitor vs managed mode on a Mac, the experiments that proved monitor mode works, channel hopping, link types.
3. [WiFi Analyzer](docs/03-wifi-analyzer.md): Radiotap, the 802.11 header, beacon frames, information elements, security, manufacturer, channel graph.
4. [Packet Sniffer](docs/04-packet-sniffer.md): Ethernet, LLC/SNAP, IPv4, IPv6, ARP, TCP, UDP, ICMP, DNS, HTTP, every field.
5. [Connection Auditor](docs/05-connection-auditor.md): libproc sockets, rate measurement, DNS, geolocation over raw HTTP.
6. [Code walkthrough](docs/06-code-walkthrough.md): every file and function.
7. [Presentation guide](docs/07-presentation-guide.md): demo script and likely questions with answers.
