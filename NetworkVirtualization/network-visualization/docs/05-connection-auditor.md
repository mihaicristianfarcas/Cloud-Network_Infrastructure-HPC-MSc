# 5. Connection Auditor (Project 3)

Runs in **Managed mode** (Wi-Fi connected). It combines three sources:

```
kernel socket table (libproc, every 1 s) ─┐
                                          ├─► connection table ─► rates, graphs
our own packet capture (en0, managed) ────┤        │
                                          │        ├─ host name  ◄─ sniffed DNS answers / reverse DNS
DNS replies seen in that capture ─────────┘        ├─ service    ◄─ ports.rs
                                                   └─ location   ◄─ ip-api.com (raw HTTP)
```

## 5.1 Which connections exist, and which app owns each (`procnet.rs`)

The kernel exposes every process's open file descriptors through `proc_pidinfo` / `proc_pidfdinfo` (libproc, the same source `lsof` and Activity Monitor use). `snapshot()` does:

1. `pids_by_type(ProcFilter::All)` → every PID.
2. `pidinfo::<BSDInfo>(pid)` → number of open files, then `listpidinfo::<ListFDs>(pid, n)` → every descriptor and its type.
3. For each descriptor of type **socket**: `pidfdinfo::<SocketFDInfo>(pid, fd)` → the kernel's `socket_fdinfo` struct.
4. `soi_kind == Tcp` → TCP socket: addresses in `pri_tcp.tcpsi_ini`, state in `tcpsi_state` (0 CLOSED … 4 ESTABLISHED … 10 TIME_WAIT). `soi_kind == In` with protocol 17 → UDP socket: addresses in `pri_in`.
5. Addresses (`address()`):
   - `insi_vflag & 1` → IPv4: the address is in the last 4 bytes of a 16-byte field, stored in **network byte order**, so it goes through `u32::from_be`.
   - otherwise IPv6. IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d`, used by dual-stack sockets) are converted back to IPv4, so they match captured IPv4 packets.
   - Ports (`insi_lport`, `insi_fport`) are stored as `int`s that contain a **big-endian 16-bit value** → `u16::from_be(port as u16)`. Forgetting this gives ports like 47873 instead of 443.
6. **Application name** (`app_name`): `proc_pidpath` gives the executable path. If it contains `X.app/`, we take `X`. So `/Applications/Google Chrome.app/Contents/Frameworks/…/Google Chrome Helper.app/…` becomes **Google Chrome**, and all of Chrome's helper processes collapse into one app name. Otherwise we use the executable file name, or the process name.

Running as root is what allows reading other users' and system processes' sockets.

The `SocketMonitor` thread repeats the snapshot every second (no OS notification exists for socket changes) and sends `Event::Sockets`. It sleeps with `park_timeout`, so Stop can wake it instantly.

## 5.2 Connection table (`auditor.rs`)

Key: `ConnKey { protocol, local: ip:port, remote: ip:port }`, the 4-tuple plus TCP/UDP.

**From the socket table** (`apply_sockets`):
- every socket with a real remote address becomes (or updates) a row with app, PID and TCP state;
- every local address that is not loopback or unspecified is remembered as **one of our IPs** (`local_ips`);
- `(protocol, local port) → (pid, app)` is remembered for sockets without a fixed remote (unconnected UDP, e.g. QUIC or DNS clients) so packets can still be attributed.

**From captured packets** (`ingest`): for each IPv4/IPv6 packet with TCP or UDP:
1. Build both orientations, `src→dst` and `dst→src`.
2. Use whichever already exists in the table. Otherwise the side whose IP is one of ours is "local".
3. Add the IP packet length (IPv4 total length, or 40 + IPv6 payload length) to the row's byte counter for the current second.

Rows disappear 30 s after their socket is gone from the table *and* no packet was seen.

## 5.3 Real-time bit rate

`tick()` runs when at least 1 s has passed since the previous tick (the GUI asks to be repainted exactly then):

```
rate (bits/s) = bytes counted since last tick × 8 / seconds elapsed
```

The rate is pushed into a 60-sample history per connection, plus a history of the sum over all connections. Drawing (`ui_util.rs`):
- **sparkline** in every row: 60 s of rate, scaled to that connection's maximum, green while active;
- **large chart** at the top: the selected connection (click the application name) or the total, with labelled axes (b/s, kb/s, Mb/s; −60 s … now).

We measure traffic only on the captured interface (`en0`). Loopback traffic and traffic over other interfaces, such as a VPN tunnel, are not included.

## 5.4 DNS name of the destination

Two sources, best first (`host_name`):
1. **Sniffed DNS answers.** Every DNS response in the capture is parsed (`dns.rs`), and each A/AAAA answer maps that IP → the **name the application asked for** (the first question). This gives `www.youtube.com` rather than the PTR name `fra16s52-in-f14.1e100.net`.
2. **Reverse DNS (PTR)** with `getnameinfo(…, NI_NAMEREQD)` on a background thread (`lookup.rs`), for connections opened before the capture started or resolved through encrypted DNS (DoH/DoT), which we cannot sniff. Shown with a `(PTR)` suffix.

## 5.5 Port type (`ports.rs`)

A table of well-known ports: 21 FTP, 22 SSH, 23 Telnet, 25 SMTP, 53 DNS, 80 HTTP, 110 POP3, 123 NTP, 143 IMAP, 443/TCP HTTPS, 443/UDP QUIC (HTTP/3), 445 SMB, 993 IMAPS, 3389 RDP, 3478–3481 STUN/TURN (Teams/FaceTime media), 5223 Apple Push, 5228 Google FCM, 5353 mDNS, 51820 WireGuard, … The remote port is looked up first. If it is unknown, the local port is tried (useful when the Mac is the server).

## 5.6 Geolocation (`geo.rs`, `lookup.rs`)

Source: **ip-api.com** free endpoint (no API key, 45 requests/minute). Everything above the TCP socket is done by hand:

1. **Private addresses are never sent** (`is_local_scope`): 10/8, 172.16/12, 192.168/16, 127/8, 169.254/16, 100.64/10 (carrier-grade NAT), multicast, IPv6 link-local fe80::/10, unique-local fc00::/7, loopback and multicast. They show "Local network".
2. **HTTP/1.0 request** written by hand over a `std::net::TcpStream`:
   ```
   GET /json/8.8.8.8?fields=status,message,country,city HTTP/1.0
   Host: ip-api.com
   User-Agent: wifi-analyzer-student-project
   Accept: application/json
   Connection: close
   ```
   HTTP/1.0 is used on purpose: the server then answers with a plain body and closes the connection, so there is no chunked transfer encoding to decode.
3. **HTTP response parsing** (`parse_http`): split at the first `\r\n\r\n`, take the status code from the status line, split header lines at `:`.
4. **JSON extraction** (`json_string`): find `"key"`, skip `:` and whitespace, read the string up to the closing quote, decoding escapes (`\"`, `\\`, `\n`, `\t`, `\uXXXX`). That's enough for the flat object `{"status":"success","country":"United States","city":"Ashburn"}`.
5. **Rate limiting driven by the server**: ip-api sends `X-Rl` (requests left in this window) and `X-Ttl` (seconds until the window resets). The worker continues immediately while requests are left, and sleeps exactly `X-Ttl + 1` s when `X-Rl` hits 0 or on HTTP 429.

Each IP is looked up once and cached (`Pending` → `Done` or `Failed`). The worker thread blocks on its channel (`for ip in requests`) and does nothing while there is nothing to resolve.

Privacy note: destination IPs (not your own address) are sent to ip-api.com. The app's own lookup connection to ip-api.com shows up in the table too, which is a nice live proof that the auditor works.

## 5.7 Verified without root

During development a smoke test (`cargo test live_smoke -- --ignored --nocapture`) showed:
```
6 192.168.0.115:65492 -> 52.123.134.246:443 [Microsoft Teams] ESTABLISHED
reverse 8.8.8.8 = Some("dns.google")
geo 8.8.8.8 = Ok(Geo { country: "United States", city: "Ashburn" })
```
