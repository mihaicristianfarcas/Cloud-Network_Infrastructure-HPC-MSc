use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

const HOST: &str = "ip-api.com";
const TIMEOUT: Duration = Duration::from_secs(5);
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct Geo {
    pub country: String,
    pub city: String,
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub fn parse_http(raw: &[u8]) -> Result<HttpResponse, String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("malformed HTTP response")?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("missing HTTP status code")?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let body = String::from_utf8_lossy(&raw[split + 4..]).into_owned();
    Ok(HttpResponse { status, headers, body })
}

fn http_get(host: &str, path: &str) -> Result<HttpResponse, String> {
    let address = (host, 80).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("DNS lookup failed")?;
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
    let request = format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: wifi-analyzer-student-project\r\nAccept: application/json\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    parse_http(&raw)
}

pub fn json_string(body: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = body.find(&needle)? + needle.len();
    let rest = body[start..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('?'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

fn wait_for_rate_limit(response: &HttpResponse) -> Option<Duration> {
    let remaining: u32 = response.header("X-Rl")?.parse().ok()?;
    let reset_in: u64 = response.header("X-Ttl")?.parse().ok()?;
    (remaining == 0 || response.status == 429).then(|| Duration::from_secs(reset_in + 1))
}

pub fn query(ip: IpAddr) -> (Result<Geo, String>, Option<Duration>) {
    let response = match http_get(HOST, &format!("/json/{ip}?fields=status,message,country,city")) {
        Ok(r) => r,
        Err(e) => return (Err(e), Some(RETRY_AFTER_ERROR)),
    };
    let wait = wait_for_rate_limit(&response);
    if response.status != 200 {
        return (Err(format!("HTTP {}", response.status)), wait.or(Some(RETRY_AFTER_ERROR)));
    }
    if json_string(&response.body, "status").as_deref() != Some("success") {
        let message = json_string(&response.body, "message").unwrap_or_else(|| "lookup failed".into());
        return (Err(message), wait);
    }
    let geo = Geo {
        country: json_string(&response.body, "country").unwrap_or_default(),
        city: json_string(&response.body, "city").unwrap_or_default(),
    };
    (Ok(geo), wait)
}
