# 2. macOS, Wi-Fi modes and packet capture

## 2.1 Managed mode vs Monitor mode

| | Managed (normal) | Monitor (rfmon) |
|---|---|---|
| Connected to an AP? | yes | **no**: the card only listens |
| What the card delivers | only frames addressed to us (plus broadcast and multicast) of **our** network, already decrypted | **every** frame heard on the current channel, from every network, including beacons, probes, ACKs, RTS/CTS, and other people's encrypted data |
| Header the OS shows us | macOS converts frames to **Ethernet II** (DLT 1) | **Radiotap + raw 802.11** (DLT 127) |
| Can we see IP/TCP? | yes, our own traffic | only for open (unencrypted) networks |
| Used by | Sniffer (managed), Auditor | Analyzer, Sniffer (monitor) |

The analyzer must read **beacon frames**: management frames every AP broadcasts about 10 times per second, containing its SSID, channel and security. Beacons of *other* networks only reach us in Monitor mode, hence the requirement.

## 2.2 How Monitor mode is enabled on macOS

macOS has no `iw`/`airmon-ng`. Monitor mode is reached through **libpcap**:

1. `pcap_set_rfmon(handle, 1)` (`.rfmon(true)` in Rust) asks the driver for monitor mode when the capture is activated.
2. `pcap_set_datalink(handle, DLT_IEEE802_11_RADIO)` (`set_datalink(Linktype(127))`) selects the frame format "Radiotap header + 802.11 frame".

This is exactly what `tcpdump -I -y IEEE802_11_RADIO` does.

### What we proved experimentally (2 December 2026, macOS 27.2.1)

**Test 1, while connected to Wi-Fi:**
```
sudo tcpdump -I -i en0 -y IEEE802_11_RADIO -c 10 -e type mgt subtype beacon
listening on en0, link-type IEEE802_11_RADIO (802.11 plus radiotap header)
```
→ **0 frames in 2 minutes**, and `ifconfig en0` still showed the IP address. The driver accepted the request but stayed associated and delivered nothing.

**Test 2, after disconnecting (Wi-Fi on, but not joined to any network):** frames immediately:
```
06:54:53.319376 548914103us tsft 1.0 Mb/s 2412 MHz 11g -89dBm signal 0dBm noise antenna 0
  BSSID:f2:9e:28:d9:e5:50 DA:Broadcast SA:f2:9e:28:d9:e5:50 Beacon (HRDEV-Scotty-Testing) ... CH: 1, PRIVACY
```
Conclusion: on this Mac, **Monitor mode works only when the interface is not associated.** This is also what the assignment states ("must not be connected"). The app therefore calls CoreWLAN's `disassociate()` before opening a monitor capture (`capture.rs`, `capture_loop`).

What the log tells us about Apple's Radiotap header: it contains TSFT, Flags, Rate, Channel, dBm Antenna Signal, dBm Antenna Noise (always 0 on Apple hardware) and Antenna. Some frames have the **bad-FCS** flag, so they are corrupted and must be ignored by the analyzer.

**Test 3, channel hopping** (a throwaway Swift program calling `CWInterface.setWLANChannel` while tcpdump ran):
```
ch 1: set ok   ch 6: set ok   ch 11: set ok   ch 13: set ok   (×2)
beacons per frequency:  415 @2412   211 @2437   254 @2462   118 @2472 MHz
```
→ CoreWLAN can retune the radio while in monitor mode. Without this, the card stays on channel 1 and the 13-channel graph would be almost empty, because only networks on channels 1–3 leak into channel 1.

### Getting the connection back afterwards

macOS does **not** rejoin a network after a programmatic `disassociate()`; we observed Wi-Fi staying disconnected after Stop. So `capture_loop` always ends a monitor capture the same way, even when it fails early: `run_capture` returns, which closes the pcap handle and takes the card out of monitor mode, and then `Radio::power_cycle()` calls `setPower(false)` followed by `setPower(true)`. A freshly powered-on Wi-Fi interface auto-joins the preferred known network, exactly like toggling Wi-Fi in the menu bar.

**Quitting while scanning.** A global flag, `WIFI_DISCONNECTED_BY_US` (`capture.rs`), is set just before `disassociate()` and cleared by `restore_wifi()`, which power-cycles Wi-Fi only if the flag was set, so it never runs twice. It is called from four places, so Wi-Fi comes back however the program ends:
1. the end of every monitor capture (the Stop button);
2. eframe's `on_exit` hook and `Drop for App` (closing the window, Cmd+Q);
3. after `run_native` returns in `main`;
4. a signal thread (`restore_wifi_on_termination_signals`): `SIGINT` (Ctrl+C in the terminal), `SIGTERM` (`kill`) and `SIGHUP` (terminal closed) are blocked in every thread and received synchronously with `sigwait` by one dedicated thread. That thread restores Wi-Fi and then exits with the conventional status `128 + signal`. Receiving signals with `sigwait` instead of an asynchronous handler means the restore code runs as normal code, where calling CoreWLAN is safe.

## 2.3 Channel hopping

`capture.rs`, `hop_loop`: for channels 1, 2, …, 13, call `Radio::set_channel(ch)`, store the channel in an `AtomicU8` (shown in the status bar), sleep 300 ms (`DWELL`). One full sweep takes 3.9 s.

`wlan.rs`, `Radio::set_channel` picks, from `supportedWLANChannels()`, the `CWChannel` whose number matches, whose band is 2 GHz (channels ≤ 14) or 5 GHz, and whose width is 20 MHz, then calls `setWLANChannel:error:`.

Side effect worth explaining: a radio tuned to channel 6 also hears strong APs on channels 4–8, because 2.4 GHz channels are 20–22 MHz wide but only 5 MHz apart. That is why the analyzer takes the AP's **own** channel from the beacon (DS Parameter Set element) and not from the frequency the radio was tuned to. It also prefers signal readings taken while tuned to the AP's own channel (see document 3).

## 2.4 Link types the decoder handles

| DLT | Name | When | Decoder |
|---|---|---|---|
| 127 | `IEEE802_11_RADIO` | Monitor mode | `decode_radio` → Radiotap → 802.11 → (LLC/SNAP → IP …) |
| 1 | `EN10MB` | Managed mode | `decode_ethernet` → Ethernet II → IP … |

`capture_loop` reads the link type back with `get_datalink()` and passes it to `packet::decode`, so the decoder always knows the format.

### Why the Managed-mode sniffer shows an Ethernet header instead of 802.11

Apple's Wi-Fi driver hands frames to the BPF layer after converting them to Ethernet II framing (destination MAC, source MAC, EtherType), which is how most operating systems present a managed Wi-Fi interface. The source and destination MAC addresses are the same as the 802.11 SA and DA. The extra 802.11 addresses (BSSID, transmitter, receiver), the frame control, and duration only exist in Monitor mode. The sniffer shows a real 802.11 header in Monitor mode and explains the Ethernet header in Managed mode.

## 2.5 Encryption in Monitor mode

WPA2/WPA3 encrypt the body of every data frame with CCMP/GCMP. The 802.11 header stays in the clear. The *Protected* bit (0x40 in the frame-control flags) tells us the body is encrypted. The decoder then stops after the 802.11 header and notes "Encrypted payload". Decrypting would require the network passphrase and the captured 4-way handshake, which is out of scope. To see IP/TCP/HTTP in Monitor mode, use an open network. Managed mode always works, because the OS has already decrypted our own traffic.

## 2.6 Privileges

The `/dev/bpf*` devices are `crw------- root wheel`, so only root can open them. The app checks `geteuid()` and shows a red warning in the status bar if it is not root. Build as your user and run the binary with `sudo`.
