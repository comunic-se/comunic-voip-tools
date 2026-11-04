//! SIP mínimo: montar requisições, ler respostas e sondar com OPTIONS.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = concat!("Comunic-Voip-Tools/", env!("CARGO_PKG_VERSION"));

/// Texto aleatório simples (identificadores SIP não precisam de criptografia).
pub fn rand_token(n: usize) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)
        ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
            as u64;
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            alphabet[(x % 36) as usize] as char
        })
        .collect()
}

pub fn sample_sdp(local_ip: &str) -> String {
    [
        "v=0".to_string(),
        format!("o=diag 1 1 IN IP4 {local_ip}"),
        "s=Comunic - Voip Tools".into(),
        format!("c=IN IP4 {local_ip}"),
        "t=0 0".into(),
        "m=audio 40000 RTP/AVP 0 8 101".into(),
        "a=rtpmap:0 PCMU/8000".into(),
        "a=rtpmap:8 PCMA/8000".into(),
        "a=rtpmap:101 telephone-event/8000".into(),
        "a=sendrecv".into(),
    ]
    .join("\r\n")
        + "\r\n"
}

pub fn options_request(target: &str, port: u16, local: SocketAddr, transport: &str) -> String {
    let lip = local.ip();
    let lport = local.port();
    let lines = [
        format!("OPTIONS sip:{target}:{port} SIP/2.0"),
        format!("Via: SIP/2.0/{transport} {lip}:{lport};branch=z9hG4bK{};rport", rand_token(12)),
        "Max-Forwards: 70".into(),
        format!("From: <sip:diag@{target}>;tag={}", rand_token(8)),
        format!("To: <sip:diag@{target}>"),
        format!("Call-ID: {}@{lip}", rand_token(16)),
        "CSeq: 1 OPTIONS".into(),
        format!("Contact: <sip:diag@{lip}:{lport};transport={}>", transport.to_lowercase()),
        format!("User-Agent: {USER_AGENT}"),
        "Accept: application/sdp".into(),
        "Content-Length: 0".into(),
    ];
    lines.join("\r\n") + "\r\n\r\n"
}

/// Mensagem SIP lida.
#[derive(Debug, Clone, Default)]
pub struct SipMessage {
    pub start_line: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl SipMessage {
    pub fn parse(raw: &str) -> Self {
        let (head, body) = raw.split_once("\r\n\r\n").or_else(|| raw.split_once("\n\n")).unwrap_or((raw, ""));
        let mut lines = head.lines();
        let start_line = lines.next().unwrap_or("").trim().to_string();
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (expand(k.trim()), v.trim().to_string()))
            .collect();
        SipMessage { start_line, headers, body: body.to_string() }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let n = name.to_lowercase();
        self.headers.iter().find(|(k, _)| *k == n).map(|(_, v)| v.as_str())
    }

    pub fn status_code(&self) -> Option<u16> {
        self.start_line.strip_prefix("SIP/2.0 ")?.split_whitespace().next()?.parse().ok()
    }

    pub fn is_response(&self) -> bool {
        self.start_line.starts_with("SIP/2.0")
    }

    /// Server ou User-Agent (modelo do aparelho/PABX).
    pub fn agent(&self) -> Option<&str> {
        self.get("server").or_else(|| self.get("user-agent"))
    }
}

/// Cabeçalhos compactos (RFC 3261 §7.3.3) → nome completo, minúsculo.
fn expand(k: &str) -> String {
    let k = k.to_lowercase();
    match k.as_str() {
        "v" => "via",
        "i" => "call-id",
        "f" => "from",
        "t" => "to",
        "l" => "content-length",
        "c" => "content-type",
        "m" => "contact",
        "k" => "supported",
        _ => return k,
    }
    .to_string()
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct OptionsReply {
    pub status: String,
    pub code: u16,
    pub agent: Option<String>,
    pub rtt_ms: f64,
}

/// OPTIONS por UDP; retransmite como um telefone faria. `None` = sem resposta.
pub fn options_udp(ip: std::net::IpAddr, port: u16, timeout: Duration) -> Option<OptionsReply> {
    let sock = UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    sock.connect(SocketAddr::new(ip, port)).ok()?;
    let local = sock.local_addr().ok()?;
    let req = options_request(&ip.to_string(), port, local, "UDP");
    let t0 = Instant::now();
    let mut buf = [0u8; 4096];
    let tries = 2;
    for i in 0..tries {
        sock.send(req.as_bytes()).ok()?;
        let end = t0 + timeout * (i + 1) / tries;
        while Instant::now() < end {
            let _ = sock.set_read_timeout(Some(
                end.saturating_duration_since(Instant::now()).max(Duration::from_millis(5)),
            ));
            match sock.recv(&mut buf) {
                Ok(n) => {
                    let m = SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
                    if let Some(code) = m.status_code().filter(|c| *c >= 200) {
                        return Some(OptionsReply {
                            status: m.start_line.trim_start_matches("SIP/2.0 ").to_string(),
                            code,
                            agent: m.agent().map(str::to_string),
                            rtt_ms: t0.elapsed().as_secs_f64() * 1000.0,
                        });
                    }
                }
                Err(_) => break,
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compact_headers() {
        let m = SipMessage::parse(
            "SIP/2.0 200 OK\r\nv: SIP/2.0/UDP 1.2.3.4\r\ni: abc\r\nServer: Yeastar P-Series\r\n\r\n",
        );
        assert_eq!(m.status_code(), Some(200));
        assert_eq!(m.get("Call-ID"), Some("abc"));
        assert_eq!(m.agent(), Some("Yeastar P-Series"));
    }

    #[test]
    fn tokens_are_random_enough() {
        assert_ne!(rand_token(10), rand_token(10));
    }
}
