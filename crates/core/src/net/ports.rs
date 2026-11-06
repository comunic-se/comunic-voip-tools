//! Teste de portas (substitui nc/nmap simples): TCP, UDP com resposta de verdade e TLS com o
//! certificado — o vencido ou de outro nome na 5061 é causa comum de ramal que não registra.
//!
//! UDP não tem handshake: na 5060 vai um SIP OPTIONS, na 3478 um STUN, na 53 uma consulta DNS.
//! Nas demais, sem resposta = "aberta ou filtrada" (é o máximo que dá para saber sem resposta).

use native_tls::TlsConnector;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{dns, sip};
use crate::verdict::Level;
use crate::Cancel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    Tcp,
    Udp,
    Tls,
}

impl Proto {
    pub fn label(self) -> &'static str {
        match self {
            Proto::Tcp => "TCP",
            Proto::Udp => "UDP",
            Proto::Tls => "TLS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PortState {
    /// Respondeu (conexão aceita ou resposta do protocolo).
    Open,
    /// Recusou (RST / ICMP porta inalcançável).
    Closed,
    /// Sem resposta: firewall descartando (TCP) ou serviço mudo (UDP).
    Filtered,
}

#[derive(Debug, Clone, Serialize)]
pub struct CertInfo {
    pub subject: Option<String>,
    pub issuer: Option<String>,
    /// Data de expiração (AAAA-MM-DD).
    pub expires: Option<String>,
    pub days_left: Option<i64>,
    /// O sistema confia no certificado para este nome.
    pub trusted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PortResult {
    pub port: u16,
    pub proto: Proto,
    pub state: PortState,
    pub level: Level,
    /// "Aberta", "Fechada", "Filtrada", "Aberta ou filtrada".
    pub state_label: &'static str,
    /// O que respondeu: "SIP 200 OK · Yeastar P550", "STUN · IP público 177.x.x.x"…
    pub detail: Option<String>,
    pub rtt_ms: Option<f64>,
    pub cert: Option<CertInfo>,
}

/// "5060/udp, 5061/tls 443 10000-10010/udp" → lista. Sem protocolo: 5060 = UDP, 5061 = TLS, demais = TCP.
pub fn parse_ports(spec: &str) -> Result<Vec<(u16, Proto)>, String> {
    let mut out = Vec::new();
    for item in spec.split([',', ' ', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        let (range, proto) = match item.split_once('/') {
            Some((r, p)) => (
                r,
                Some(match p.to_lowercase().as_str() {
                    "tcp" => Proto::Tcp,
                    "udp" => Proto::Udp,
                    "tls" => Proto::Tls,
                    _ => return Err(format!("Protocolo desconhecido em \"{item}\" (use tcp, udp ou tls).")),
                }),
            ),
            None => (item, None),
        };
        let bad = || format!("Porta inválida: \"{item}\".");
        let (a, b) = match range.split_once('-') {
            Some((a, b)) => {
                (a.trim().parse::<u16>().map_err(|_| bad())?, b.trim().parse::<u16>().map_err(|_| bad())?)
            }
            None => {
                let p = range.parse::<u16>().map_err(|_| bad())?;
                (p, p)
            }
        };
        if a == 0 || b < a {
            return Err(bad());
        }
        for p in a..=b {
            let proto = proto.unwrap_or(match p {
                5060 => Proto::Udp,
                5061 => Proto::Tls,
                _ => Proto::Tcp,
            });
            if !out.contains(&(p, proto)) {
                out.push((p, proto));
            }
        }
        if out.len() > 2000 {
            return Err("No máximo 2000 portas por teste.".into());
        }
    }
    if out.is_empty() {
        return Err("Informe ao menos uma porta.".into());
    }
    Ok(out)
}

/// Conjuntos prontos para o técnico.
pub const PRESETS: &[(&str, &str)] = &[
    ("VoIP", "5060/udp, 5060/tcp, 5061/tls, 3478/udp, 443/tls"),
    ("Yeastar", "5060/udp, 5060/tcp, 5061/tls, 8088/tcp, 8443/tls, 443/tls, 8111/tcp"),
    ("Web", "80/tcp, 443/tls, 8080/tcp, 8443/tls"),
    ("Acesso remoto", "22/tcp, 23/tcp, 3389/tcp, 5900/tcp"),
];

fn result(port: u16, proto: Proto, state: PortState, detail: Option<String>, rtt: Option<f64>) -> PortResult {
    let (level, label) = match (state, proto) {
        (PortState::Open, _) => (Level::Ok, "Aberta"),
        (PortState::Closed, _) => (Level::Critical, "Fechada"),
        (PortState::Filtered, Proto::Udp) => (Level::Warning, "Aberta ou filtrada"),
        (PortState::Filtered, _) => (Level::Critical, "Filtrada"),
    };
    PortResult { port, proto, state, level, state_label: label, detail, rtt_ms: rtt, cert: None }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

pub fn check(host: &str, ip: IpAddr, port: u16, proto: Proto, timeout: Duration) -> PortResult {
    let addr = SocketAddr::new(ip, port);
    match proto {
        Proto::Tcp => {
            let t0 = Instant::now();
            match TcpStream::connect_timeout(&addr, timeout) {
                Ok(_) => result(port, proto, PortState::Open, None, Some(ms(t0))),
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                    result(port, proto, PortState::Closed, Some("conexão recusada".into()), Some(ms(t0)))
                }
                Err(_) => {
                    result(port, proto, PortState::Filtered, Some("sem resposta (firewall?)".into()), None)
                }
            }
        }
        Proto::Tls => tls(host, addr, timeout),
        Proto::Udp => udp(ip, port, timeout),
    }
}

fn tls(host: &str, addr: SocketAddr, timeout: Duration) -> PortResult {
    let t0 = Instant::now();
    let tcp = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(s) => s,
        Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
            return result(
                addr.port(),
                Proto::Tls,
                PortState::Closed,
                Some("conexão recusada".into()),
                Some(ms(t0)),
            )
        }
        Err(_) => {
            return result(
                addr.port(),
                Proto::Tls,
                PortState::Filtered,
                Some("sem resposta (firewall?)".into()),
                None,
            )
        }
    };
    let rtt = ms(t0);
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
    let name = if host.parse::<IpAddr>().is_ok() { host.to_string() } else { host.trim().to_lowercase() };
    // 1ª tentativa estrita (o sistema confia?); se falhar, lê o certificado mesmo assim
    let strict = TlsConnector::new().ok().and_then(|c| c.connect(&name, tcp.try_clone().ok()?).ok());
    let trusted = strict.is_some();
    let stream = strict.or_else(|| {
        let c = TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()
            .ok()?;
        let tcp2 = TcpStream::connect_timeout(&addr, timeout).ok()?;
        let _ = tcp2.set_read_timeout(Some(timeout));
        c.connect(&name, tcp2).ok()
    });
    let Some(stream) = stream else {
        return result(
            addr.port(),
            Proto::Tls,
            PortState::Open,
            Some("TCP aberta, mas o handshake TLS falhou (não é TLS?)".into()),
            Some(rtt),
        );
    };
    let cert = stream
        .peer_certificate()
        .ok()
        .flatten()
        .and_then(|c| c.to_der().ok())
        .map(|der| parse_cert(&der, trusted));
    let mut r = result(addr.port(), Proto::Tls, PortState::Open, None, Some(rtt));
    if let Some(c) = &cert {
        let mut d = format!("certificado {}", c.subject.as_deref().unwrap_or("sem nome"));
        if let Some(days) = c.days_left {
            if days < 0 {
                d += &format!(" · VENCIDO há {} dia(s)", -days);
                r.level = Level::Critical;
            } else {
                d += &format!(" · vence em {days} dia(s)");
                if days < 15 {
                    r.level = Level::Warning;
                }
            }
        }
        if !c.trusted {
            d += " · não confiável para este nome";
            r.level = r.level.max(Level::Warning);
        }
        r.detail = Some(d);
    }
    r.cert = cert;
    r
}

fn parse_cert(der: &[u8], trusted: bool) -> CertInfo {
    let Ok((_, c)) = x509_parser::parse_x509_certificate(der) else {
        return CertInfo { subject: None, issuer: None, expires: None, days_left: None, trusted };
    };
    let cn = |n: &x509_parser::x509::X509Name| {
        n.iter_common_name().next().and_then(|a| a.as_str().ok()).map(str::to_string)
    };
    let not_after = c.validity().not_after.timestamp();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    CertInfo {
        subject: cn(c.subject()),
        issuer: cn(c.issuer()).or_else(|| {
            c.issuer().iter_organization().next().and_then(|a| a.as_str().ok()).map(str::to_string)
        }),
        expires: Some(date(not_after)),
        days_left: Some((not_after - now).div_euclid(86_400)),
        trusted,
    }
}

/// Segundos Unix → "AAAA-MM-DD" (calendário civil, sem fuso).
fn date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn udp(ip: IpAddr, port: u16, timeout: Duration) -> PortResult {
    if port == 5060 {
        let t0 = Instant::now();
        return match sip::options_udp(ip, port, timeout) {
            Some(r) => {
                let d = format!("SIP {}{}", r.status, r.agent.map(|a| format!(" · {a}")).unwrap_or_default());
                result(port, Proto::Udp, PortState::Open, Some(d), Some(r.rtt_ms))
            }
            None if t0.elapsed() < timeout / 2 => {
                result(port, Proto::Udp, PortState::Closed, Some("porta inalcançável".into()), None)
            }
            None => result(
                port,
                Proto::Udp,
                PortState::Filtered,
                Some("sem resposta ao SIP OPTIONS".into()),
                None,
            ),
        };
    }
    if port == 53 {
        let t0 = Instant::now();
        return match dns::query(ip, "comunic.se", dns::RType::A, timeout) {
            Ok(_) => {
                result(port, Proto::Udp, PortState::Open, Some("servidor DNS respondeu".into()), Some(ms(t0)))
            }
            Err(_) => result(port, Proto::Udp, PortState::Filtered, Some("sem resposta DNS".into()), None),
        };
    }
    let Ok(s) = UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }) else {
        return result(port, Proto::Udp, PortState::Filtered, Some("socket indisponível".into()), None);
    };
    if s.connect(SocketAddr::new(ip, port)).is_err() {
        return result(port, Proto::Udp, PortState::Filtered, None, None);
    }
    let payload: Vec<u8> = if port == 3478 || port == 19302 { stun_request() } else { b"\r\n".to_vec() };
    let t0 = Instant::now();
    let mut buf = [0u8; 1500];
    for _ in 0..2 {
        if s.send(&payload).is_err() {
            break;
        }
        let _ = s.set_read_timeout(Some(timeout / 2));
        match s.recv(&mut buf) {
            Ok(n) => {
                let d = if payload.len() == 20 && n >= 20 {
                    "STUN respondeu".to_string()
                } else {
                    format!("respondeu ({n} bytes)")
                };
                return result(port, Proto::Udp, PortState::Open, Some(d), Some(ms(t0)));
            }
            Err(e) if e.kind() == ErrorKind::ConnectionRefused || e.kind() == ErrorKind::ConnectionReset => {
                return result(port, Proto::Udp, PortState::Closed, Some("porta inalcançável".into()), None)
            }
            Err(_) => {}
        }
    }
    result(port, Proto::Udp, PortState::Filtered, Some("sem resposta (UDP não confirma)".into()), None)
}

fn stun_request() -> Vec<u8> {
    let mut b = vec![0x00, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42];
    b.extend(sip::rand_token(12).bytes());
    b
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum PortEvent {
    Started { host: String, ip: IpAddr, total: usize },
    Result(PortResult),
    Finished { open: usize, total: usize, seconds: f64 },
    Failed { message: String },
}

/// Testa várias portas em paralelo, avisando cada resultado.
pub fn scan(host: &str, spec: &str, cancel: &Cancel, on: impl FnMut(PortEvent) + Send) {
    let on = Mutex::new(on);
    let emit = |e| (on.lock().unwrap_or_else(std::sync::PoisonError::into_inner))(e);
    let list = match parse_ports(spec) {
        Ok(l) => l,
        Err(message) => return emit(PortEvent::Failed { message }),
    };
    let ip = match host.trim().parse::<IpAddr>().ok().or_else(|| super::resolve_v4(host).map(IpAddr::V4)) {
        Some(ip) => ip,
        None => {
            return emit(PortEvent::Failed {
                message: format!("Não foi possível resolver \"{}\".", host.trim()),
            })
        }
    };
    let t0 = Instant::now();
    let total = list.len();
    emit(PortEvent::Started { host: host.trim().to_string(), ip, total });
    let next = AtomicUsize::new(0);
    let open = AtomicUsize::new(0);
    let timeout = Duration::from_millis(2000);
    std::thread::scope(|s| {
        for _ in 0..total.min(64) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= total || cancel.is_cancelled() {
                    break;
                }
                let (p, proto) = list[i];
                let r = check(host.trim(), ip, p, proto, timeout);
                if r.state == PortState::Open {
                    open.fetch_add(1, Ordering::Relaxed);
                }
                emit(PortEvent::Result(r));
            });
        }
    });
    emit(PortEvent::Finished {
        open: open.load(Ordering::Relaxed),
        total,
        seconds: t0.elapsed().as_secs_f64(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_specs() {
        let l = parse_ports("5060, 5061 443, 10000-10002/udp").unwrap();
        assert_eq!(l[0], (5060, Proto::Udp));
        assert_eq!(l[1], (5061, Proto::Tls));
        assert_eq!(l[2], (443, Proto::Tcp));
        assert_eq!(l.len(), 6);
        assert!(parse_ports("5060/sctp").is_err());
        assert!(parse_ports("1-3000").is_err());
    }

    #[test]
    fn tcp_open_and_closed() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(check("127.0.0.1", ip, p, Proto::Tcp, Duration::from_secs(1)).state, PortState::Open);
        drop(l);
        let closed = check("127.0.0.1", ip, p, Proto::Tcp, Duration::from_secs(1)).state;
        // o Windows repete o SYN em porta local fechada por ~2 s antes do "recusado": com 1 s de
        // limite a porta aparece como filtrada — o que importa é não dar "aberta"
        if cfg!(windows) {
            assert!(matches!(closed, PortState::Closed | PortState::Filtered), "{closed:?}");
        } else {
            assert_eq!(closed, PortState::Closed);
        }
    }

    #[test]
    fn udp_closed_port_is_detected() {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let p = s.local_addr().unwrap().port();
        drop(s);
        let r = check("127.0.0.1", "127.0.0.1".parse().unwrap(), p, Proto::Udp, Duration::from_millis(600));
        assert_eq!(r.state, PortState::Closed, "{r:?}");
    }

    #[test]
    fn civil_dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_798_675_200), "2026-12-31");
    }
}
