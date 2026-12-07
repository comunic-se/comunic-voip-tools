//! Transporte SIP: UDP, TCP e TLS, com o enquadramento de mensagens em fluxo (Content-Length).

use crate::{tr, trf};
use native_tls::{HandshakeError, TlsConnector, TlsStream};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use crate::net::dns;
use crate::net::resolve_v4;
use crate::net::sip::SipMessage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Udp,
    Tcp,
    Tls,
}

impl Transport {
    pub fn name(self) -> &'static str {
        match self {
            Transport::Udp => "UDP",
            Transport::Tcp => "TCP",
            Transport::Tls => "TLS",
        }
    }
    pub fn param(self) -> &'static str {
        match self {
            Transport::Udp => "udp",
            Transport::Tcp => "tcp",
            Transport::Tls => "tls",
        }
    }
    pub fn default_port(self) -> u16 {
        if self == Transport::Tls {
            5061
        } else {
            5060
        }
    }
}

/// Para onde mandar: host digitado, IP e porta (por SRV quando a porta não foi informada).
#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub host: String,
    pub ip: IpAddr,
    pub port: u16,
    /// Achado pelo registro SRV do DNS.
    pub srv: bool,
}

impl Target {
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::new(self.ip, self.port)
    }
}

/// "sip:100@pabx.com:5070;transport=tcp" → ("pabx.com", Some(5070)).
pub fn split_server(s: &str) -> (String, Option<u16>) {
    let s = s.trim();
    let s = s.strip_prefix("sips:").or_else(|| s.strip_prefix("sip:")).unwrap_or(s);
    let s = s.rsplit_once('@').map_or(s, |x| x.1);
    let s = s.split([';', '/', '?']).next().unwrap_or("");
    match s.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse().ok()),
        _ => (s.to_string(), None),
    }
}

/// Resolve o servidor: IP direto, SRV (_sip._udp etc.) ou registro A.
pub fn resolve(server: &str, t: Transport) -> Result<Target, String> {
    let (host, port) = split_server(server);
    if host.is_empty() {
        return Err(tr!("Informe o endereço do PABX.", "Enter the PBX address.", "请填写 PBX 地址。").into());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(Target { host, ip, port: port.unwrap_or(t.default_port()), srv: false });
    }
    if port.is_none() {
        if let Ok(d) = dns::sip_lookup(&host, None) {
            for set in d.srv.iter().filter(|s| s.transport.eq_ignore_ascii_case(t.name())) {
                let best = set.records.iter().filter_map(|r| match r {
                    dns::Record::Srv { priority, port, target, .. } => {
                        Some((*priority, *port, target.clone()))
                    }
                    _ => None,
                });
                if let Some((_, p, tgt)) = best.min_by_key(|x| x.0) {
                    let ip = set
                        .targets
                        .iter()
                        .find(|(n, _)| *n == tgt)
                        .and_then(|(_, ips)| ips.first().copied())
                        .or_else(|| resolve_v4(&tgt));
                    if let Some(ip) = ip {
                        return Ok(Target { host, ip: IpAddr::V4(ip), port: p, srv: true });
                    }
                }
            }
        }
    }
    let ip = resolve_v4(&host).ok_or_else(|| {
        trf!(
            "Não foi possível resolver \"{host}\" (DNS).",
            "Could not resolve \"{host}\" (DNS).",
            "无法解析“{host}”（DNS）。"
        )
    })?;
    Ok(Target { host, ip: IpAddr::V4(ip), port: port.unwrap_or(t.default_port()), srv: false })
}

#[derive(Debug, Clone, Serialize)]
pub struct TlsInfo {
    /// Certificado válido e com o nome certo.
    pub verified: bool,
    pub error: Option<String>,
}

enum Stream {
    Tcp(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Tcp(s) => s,
            Stream::Tls(s) => s.get_ref(),
        }
    }
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.read(b),
            Stream::Tls(s) => s.read(b),
        }
    }
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        match self {
            Stream::Tcp(s) => s.write_all(b),
            Stream::Tls(s) => s.write_all(b),
        }
    }
}

/// Conexão SIP com o servidor.
pub struct Conn {
    pub transport: Transport,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub tls: Option<TlsInfo>,
    udp: Option<UdpSocket>,
    stream: Option<Stream>,
    buf: Vec<u8>,
    /// UDP: o sistema avisou "porta inalcançável" (ICMP) — nada escuta SIP nessa porta.
    pub refused: bool,
}

pub fn connect_error(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => tr!(
            "conexão recusada: a porta está fechada no servidor",
            "connection refused: the port is closed on the server",
            "连接被拒绝：服务器上的端口已关闭"
        )
        .into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => tr!(
            "sem resposta ao conectar: firewall bloqueando, endereço errado ou IP bloqueado pelo PABX",
            "no answer when connecting: firewall blocking, wrong address or IP blocked by the PBX",
            "连接无响应：防火墙阻断、地址错误或 IP 被 PBX 封锁"
        )
        .into(),
        ErrorKind::ConnectionReset => {
            tr!("conexão derrubada pelo servidor", "connection dropped by the server", "连接被服务器断开")
                .into()
        }
        _ => e.to_string(),
    }
}

impl Conn {
    pub fn open(t: &Target, transport: Transport, timeout: Duration) -> Result<Conn, String> {
        let remote = t.addr();
        match transport {
            Transport::Udp => {
                let s = UdpSocket::bind(if remote.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })
                    .map_err(|e| e.to_string())?;
                s.connect(remote).map_err(|e| connect_error(&e))?;
                let local = s.local_addr().map_err(|e| e.to_string())?;
                Ok(Conn {
                    transport,
                    local,
                    remote,
                    tls: None,
                    udp: Some(s),
                    stream: None,
                    buf: Vec::new(),
                    refused: false,
                })
            }
            Transport::Tcp => {
                let s = TcpStream::connect_timeout(&remote, timeout).map_err(|e| connect_error(&e))?;
                let _ = s.set_nodelay(true);
                let local = s.local_addr().map_err(|e| e.to_string())?;
                Ok(Conn {
                    transport,
                    local,
                    remote,
                    tls: None,
                    udp: None,
                    stream: Some(Stream::Tcp(s)),
                    buf: Vec::new(),
                    refused: false,
                })
            }
            Transport::Tls => {
                let tcp = || -> Result<TcpStream, String> {
                    let s = TcpStream::connect_timeout(&remote, timeout).map_err(|e| connect_error(&e))?;
                    let _ = s.set_nodelay(true);
                    let _ = s.set_read_timeout(Some(timeout));
                    let _ = s.set_write_timeout(Some(timeout));
                    Ok(s)
                };
                let hs_err = |e: HandshakeError<TcpStream>| match e {
                    HandshakeError::Failure(e) => e.to_string(),
                    HandshakeError::WouldBlock(_) => tr!(
                        "o servidor não concluiu o TLS a tempo",
                        "the server did not complete TLS in time",
                        "服务器未及时完成 TLS"
                    )
                    .to_string(),
                };
                let strict = TlsConnector::new().map_err(|e| e.to_string())?;
                let (stream, info) = match strict.connect(&t.host, tcp()?) {
                    Ok(s) => (s, TlsInfo { verified: true, error: None }),
                    Err(first) => {
                        let why = hs_err(first);
                        // Repete aceitando o certificado só para continuar o diagnóstico (e avisar).
                        let loose = TlsConnector::builder()
                            .danger_accept_invalid_certs(true)
                            .danger_accept_invalid_hostnames(true)
                            .build()
                            .map_err(|e| e.to_string())?;
                        let s = loose.connect(&t.host, tcp()?).map_err(|e| {
                            trf!("falha no TLS: {}", "TLS failure: {}", "TLS 失败：{}", hs_err(e))
                        })?;
                        (s, TlsInfo { verified: false, error: Some(why) })
                    }
                };
                let local = stream.get_ref().local_addr().map_err(|e| e.to_string())?;
                Ok(Conn {
                    transport,
                    local,
                    remote,
                    tls: Some(info),
                    udp: None,
                    stream: Some(Stream::Tls(Box::new(stream))),
                    buf: Vec::new(),
                    refused: false,
                })
            }
        }
    }

    pub fn send(&mut self, msg: &str) -> Result<(), String> {
        if let Some(u) = &self.udp {
            return u.send(msg.as_bytes()).map(|_| ()).map_err(|e| connect_error(&e));
        }
        self.stream.as_mut().map_or(Err(tr!("sem conexão", "no connection", "无连接").into()), |s| {
            s.write_all(msg.as_bytes()).map_err(|e| connect_error(&e))
        })
    }

    /// Próxima mensagem completa até `until`. Devolve a mensagem lida e o texto bruto.
    pub fn recv(&mut self, until: Instant) -> Option<(SipMessage, String)> {
        if let Some(u) = &self.udp {
            let mut b = vec![0u8; 65535];
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return None;
                }
                let _ = u.set_read_timeout(Some(left.max(Duration::from_millis(5))));
                match u.recv(&mut b) {
                    Ok(n) => {
                        let raw = String::from_utf8_lossy(&b[..n]).to_string();
                        if raw.trim().is_empty() {
                            continue; // keep-alive
                        }
                        return Some((SipMessage::parse(&raw), raw));
                    }
                    // Linux: ConnectionRefused; Windows: WSAECONNRESET (ConnectionReset)
                    Err(e)
                        if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset) =>
                    {
                        self.refused = true;
                        return None;
                    }
                    Err(_) => {
                        if Instant::now() >= until {
                            return None;
                        }
                    }
                }
            }
        }
        loop {
            if let Some(m) = self.take_message() {
                return Some(m);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            let s = self.stream.as_mut()?;
            let _ = s.tcp().set_read_timeout(Some(left.max(Duration::from_millis(5))));
            let mut chunk = [0u8; 16384];
            match s.read(&mut chunk) {
                Ok(0) => {
                    self.stream = None; // servidor fechou
                    return None;
                }
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => {
                    self.stream = None;
                    return None;
                }
            }
        }
    }

    /// A conexão TCP/TLS ainda está aberta.
    pub fn alive(&self) -> bool {
        self.udp.is_some() || self.stream.is_some()
    }

    fn take_message(&mut self) -> Option<(SipMessage, String)> {
        // CRLF de keep-alive entre mensagens
        while self.buf.starts_with(b"\r\n") {
            self.buf.drain(..2);
        }
        let pos = self.buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(&self.buf[..pos]).to_string();
        let clen: usize =
            SipMessage::parse(&head).get("content-length").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let total = pos + 4 + clen;
        if self.buf.len() < total {
            return None;
        }
        let raw = String::from_utf8_lossy(&self.buf[..total]).to_string();
        self.buf.drain(..total);
        Some((SipMessage::parse(&raw), raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn splits_servers() {
        assert_eq!(split_server("sip:100@pabx.com:5070;transport=tcp"), ("pabx.com".into(), Some(5070)));
        assert_eq!(split_server(" 10.0.0.1 "), ("10.0.0.1".into(), None));
        assert_eq!(split_server("sips:pabx.com"), ("pabx.com".into(), None));
    }

    #[test]
    fn frames_tcp_messages() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            // duas mensagens num pacote, a segunda com corpo, e um keep-alive no meio
            s.write_all(b"SIP/2.0 100 Trying\r\nContent-Length: 0\r\n\r\n\r\n\r\nSIP/2.0 200 OK\r\nContent-Length: 3\r\n\r\nabc").unwrap();
            std::thread::sleep(Duration::from_millis(200));
        });
        let t = Target { host: "127.0.0.1".into(), ip: "127.0.0.1".parse().unwrap(), port, srv: false };
        let mut c = Conn::open(&t, Transport::Tcp, Duration::from_secs(1)).unwrap();
        let until = Instant::now() + Duration::from_secs(1);
        assert_eq!(c.recv(until).unwrap().0.status_code(), Some(100));
        let (m, _) = c.recv(until).unwrap();
        assert_eq!((m.status_code(), m.body.as_str()), (Some(200), "abc"));
    }
}
