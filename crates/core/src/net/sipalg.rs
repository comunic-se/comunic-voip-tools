//! SIP ALG: o roteador reescreve pacotes SIP? (causa clássica de áudio mudo e ramal caindo).
//!
//! Modo conclusivo, com servidor espelho: um INVITE com o IP privado no SDP vai por UDP/5060 e
//! TCP/5060; o servidor devolve em base64 exatamente o que recebeu. Comparando enviado × recebido
//! sabemos se algo no caminho mexeu em cabeçalhos ou no SDP.
//!
//! O endereço do servidor padrão nunca aparece na tela, em logs ou relatórios: é "Servidor Comunic".

use base64::Engine;
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use super::sip::{rand_token, sample_sdp, SipMessage, USER_AGENT};
use crate::verdict::{Finding, Level};

pub const DEFAULT_LABEL: &str = "Servidor Comunic";
const DETECTOR_USER: &str = "sip-alg-detector-daemon";
const K: &[u8] = b"ComunicVT";
const D: &[u8] = &[114, 86, 84, 91, 95, 81, 83, 120, 102, 113, 92, 67, 68, 94, 80];

fn default_server() -> String {
    D.iter().enumerate().map(|(i, c)| (c ^ K[i % K.len()]) as char).collect()
}

/// Troca o endereço do servidor padrão pelo nome público.
fn mask(s: &str) -> String {
    s.replace(&default_server(), DEFAULT_LABEL)
}

#[derive(Debug, Clone, Serialize)]
pub struct AlgTest {
    pub transport: &'static str,
    pub port: u16,
    pub ok: bool,
    pub rtt_ms: Option<f64>,
    pub modified: bool,
    pub sdp_modified: bool,
    /// Linhas alteradas: "- enviado" / "+ recebido".
    pub diff: Vec<String>,
    pub error: Option<String>,
    /// IP:porta de origem que o servidor viu (Via received/rport).
    pub seen_from: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlgResult {
    pub server: &'static str,
    /// `Some(true)` = ALG detectado; `None` = inconclusivo.
    pub alg_detected: Option<bool>,
    /// "Ativo", "Inativo" ou "Inconclusivo".
    pub status: &'static str,
    pub tests: Vec<AlgTest>,
    pub local: Option<String>,
    pub public: Option<String>,
    pub finding: Finding,
}

fn invite(server: &str, port: u16, local: SocketAddr, transport: &str) -> String {
    let (lip, lport) = (local.ip(), local.port());
    let body = sample_sdp(&lip.to_string());
    let uri = format!("sip:{DETECTOR_USER}@{server}:{port}");
    let lines = [
        format!("INVITE {uri} SIP/2.0"),
        format!("Via: SIP/2.0/{transport} {lip}:{lport};rport;branch=z9hG4bK{}", rand_token(10)),
        "Max-Forwards: 5".into(),
        format!("To: <{uri}>"),
        format!("From: \"Comunic - Voip Tools\" <sip:comunic-voip-tools@comunic.se>;tag={}", rand_token(8)),
        format!("Call-ID: {}@{lip}", rand_token(12)),
        "CSeq: 1 INVITE".into(),
        format!("Contact: <sip:comunic-voip-tools@{lip}:{lport};transport={}>", transport.to_lowercase()),
        "Allow: INVITE, ACK, BYE, OPTIONS".into(),
        format!("User-Agent: {USER_AGENT}"),
        "Content-Type: application/sdp".into(),
        format!("Content-Length: {}", body.len()),
    ];
    lines.join("\r\n") + "\r\n\r\n" + &body
}

fn ack(req: &str, resp: &SipMessage) -> String {
    let r = SipMessage::parse(req);
    let uri = r.start_line.split_whitespace().nth(1).unwrap_or("");
    [
        format!("ACK {uri} SIP/2.0"),
        format!("Via: {}", r.get("via").unwrap_or("")),
        "Max-Forwards: 5".into(),
        format!("To: {}", resp.get("to").unwrap_or("")),
        format!("From: {}", r.get("from").unwrap_or("")),
        format!("Call-ID: {}", r.get("call-id").unwrap_or("")),
        "CSeq: 1 ACK".into(),
        "Content-Length: 0".into(),
    ]
    .join("\r\n")
        + "\r\n\r\n"
}

fn is_final(m: &[SipMessage]) -> bool {
    m.iter().any(|x| x.status_code().unwrap_or(0) >= 200)
}

fn exchange_udp(
    ip: IpAddr,
    port: u16,
    server: &str,
    timeout: Duration,
) -> std::io::Result<(String, Vec<SipMessage>, f64)> {
    let s = UdpSocket::bind("0.0.0.0:0")?;
    s.connect((ip, port))?;
    let req = invite(server, port, s.local_addr()?, "UDP");
    let t0 = Instant::now();
    let mut msgs: Vec<SipMessage> = Vec::new();
    let mut rtt = 0.0;
    let mut buf = [0u8; 65535];
    'tries: for attempt in 1..=3u32 {
        s.send(req.as_bytes())?;
        let end = t0 + timeout * attempt / 3;
        while Instant::now() < end && !is_final(&msgs) {
            s.set_read_timeout(Some(
                end.saturating_duration_since(Instant::now()).max(Duration::from_millis(20)),
            ))?;
            match s.recv(&mut buf) {
                Ok(n) => {
                    let m = SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
                    if m.status_code().unwrap_or(0) > 100 {
                        if rtt == 0.0 {
                            rtt = t0.elapsed().as_secs_f64() * 1000.0;
                        }
                        if !msgs.iter().any(|x| x.start_line == m.start_line) {
                            msgs.push(m);
                        }
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::ConnectionRefused
                        || e.kind() == std::io::ErrorKind::ConnectionReset =>
                {
                    break 'tries
                }
                Err(_) => break,
            }
        }
        if !msgs.is_empty() {
            // já respondeu: espera o restante (500 com o corpo) sem reenviar
            let end = Instant::now() + timeout;
            while !is_final(&msgs) && Instant::now() < end {
                s.set_read_timeout(Some(
                    end.saturating_duration_since(Instant::now()).max(Duration::from_millis(20)),
                ))?;
                let Ok(n) = s.recv(&mut buf) else { break };
                let m = SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
                if !msgs.iter().any(|x| x.start_line == m.start_line) {
                    msgs.push(m);
                }
            }
            break;
        }
    }
    if let Some(f) = msgs.iter().find(|m| m.status_code().unwrap_or(0) >= 300) {
        let _ = s.send(ack(&req, f).as_bytes());
    }
    Ok((req, msgs, rtt))
}

fn exchange_tcp(
    ip: IpAddr,
    port: u16,
    server: &str,
    timeout: Duration,
) -> std::io::Result<(String, Vec<SipMessage>, f64)> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout)?;
    let req = invite(server, port, s.local_addr()?, "TCP");
    let t0 = Instant::now();
    s.write_all(req.as_bytes())?;
    let mut buf: Vec<u8> = Vec::new();
    let mut msgs = Vec::new();
    let mut rtt = 0.0;
    let end = t0 + timeout;
    let mut chunk = [0u8; 65535];
    while Instant::now() < end && !is_final(&msgs) {
        s.set_read_timeout(Some(
            end.saturating_duration_since(Instant::now()).max(Duration::from_millis(20)),
        ))?;
        let n = match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let clen: usize =
                SipMessage::parse(&head).get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            if buf.len() < pos + 4 + clen {
                break;
            }
            let raw = String::from_utf8_lossy(&buf[..pos + 4 + clen]).to_string();
            buf.drain(..pos + 4 + clen);
            let m = SipMessage::parse(&raw);
            if m.status_code().unwrap_or(0) > 100 {
                if rtt == 0.0 {
                    rtt = t0.elapsed().as_secs_f64() * 1000.0;
                }
                msgs.push(m);
            }
        }
    }
    if let Some(f) = msgs.iter().find(|m| m.status_code().unwrap_or(0) >= 300) {
        let _ = s.write_all(ack(&req, f).as_bytes());
    }
    Ok((req, msgs, rtt))
}

fn b64(text: &str) -> Option<String> {
    let clean: String = text.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD
        .decode(clean)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).to_string())
}

fn lines(raw: &str) -> Vec<String> {
    raw.replace("\r\n", "\n")
        .split('\n')
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn one(ip: IpAddr, server: &str, port: u16, transport: &'static str, timeout: Duration) -> AlgTest {
    let mut t = AlgTest {
        transport,
        port,
        ok: false,
        rtt_ms: None,
        modified: false,
        sdp_modified: false,
        diff: vec![],
        error: None,
        seen_from: None,
    };
    let r = if transport == "UDP" {
        exchange_udp(ip, port, server, timeout)
    } else {
        exchange_tcp(ip, port, server, timeout)
    };
    let (sent, msgs, rtt) = match r {
        Ok(x) => x,
        Err(e) => {
            t.error = Some(format!("falha de conexão: {e}"));
            return t;
        }
    };
    if msgs.is_empty() {
        t.error = Some("sem resposta (bloqueado ou servidor fora do ar)".into());
        return t;
    }
    t.rtt_ms = Some(rtt);
    if let Some(via) = msgs[0].get("via") {
        let p: Vec<(&str, &str)> = via.split(';').skip(1).filter_map(|x| x.split_once('=')).collect();
        let get = |k: &str| p.iter().find(|(a, _)| a.trim() == k).map(|(_, v)| v.trim());
        if let Some(rcv) = get("received") {
            t.seen_from = Some(format!("{rcv}:{}", get("rport").unwrap_or("?")));
        }
    }
    let head = msgs.iter().find(|m| m.start_line.contains("mirrored request first line and headers"));
    let body = msgs.iter().find(|m| m.start_line.contains("mirrored request body"));
    let Some(head) = head else {
        t.error = Some("o servidor respondeu, mas não espelhou a mensagem".into());
        return t;
    };
    t.ok = true;
    let (sent_head, sent_body) = sent.split_once("\r\n\r\n").unwrap_or((&sent, ""));
    let recv_head = b64(&head.body).unwrap_or_default();
    let recv_body = body.and_then(|b| b64(&b.body));
    let mut sent_lines = lines(sent_head);
    let mut recv_lines = lines(&recv_head);
    if let Some(rb) = &recv_body {
        sent_lines.extend(lines(sent_body));
        recv_lines.extend(lines(rb));
    }
    for l in sent_lines.iter().filter(|l| !recv_lines.contains(l)) {
        t.diff.push(mask(&format!("- {l}")));
    }
    for l in recv_lines.iter().filter(|l| !sent_lines.contains(l)) {
        t.diff.push(mask(&format!("+ {l}")));
    }
    t.modified = !t.diff.is_empty();
    t.sdp_modified = t
        .diff
        .iter()
        .any(|d| d[2..].starts_with("c=") || d[2..].starts_with("o=") || d[2..].starts_with("m="));
    t
}

/// Teste conclusivo com o servidor espelho padrão (UDP e TCP na 5060).
pub fn detect() -> AlgResult {
    let server = default_server();
    let timeout = Duration::from_secs(4);
    let Ok(ip) = server.parse::<IpAddr>() else { unreachable!() };
    let (udp, tcp) = std::thread::scope(|s| {
        let u = s.spawn(|| one(ip, &server, 5060, "UDP", timeout));
        let t = s.spawn(|| one(ip, &server, 5060, "TCP", timeout));
        (u.join().unwrap(), t.join().unwrap())
    });
    let local = super::local_ip_for(ip).map(|l| l.to_string());
    let public = udp
        .seen_from
        .clone()
        .or(tcp.seen_from.clone())
        .map(|s| s.split(':').next().unwrap_or("").to_string());
    let (alg, status, finding) = if udp.modified || tcp.modified {
        let what =
            if udp.sdp_modified || tcp.sdp_modified { "cabeçalhos e o SDP (áudio)" } else { "cabeçalhos" };
        let via = match (udp.modified, tcp.modified) {
            (true, true) => "UDP e TCP",
            (true, false) => "UDP",
            _ => "TCP",
        };
        (
            Some(true),
            "Ativo",
            Finding::new(Level::Critical, "SIP ALG ativo no roteador", format!("O INVITE por {via}/5060 teve {what} reescritos no caminho. Isso causa áudio mudo e ramais caindo do registro."))
                .with_action("Desative o SIP ALG (às vezes chamado de SIP Helper ou SIP Passthrough) no roteador ou firewall."),
        )
    } else if !udp.ok && tcp.ok {
        (
            None,
            "Inconclusivo",
            Finding::new(
                Level::Warning,
                "SIP por UDP bloqueado",
                "O TCP/5060 respondeu, mas o UDP/5060 não: ALG ou firewall descartando SIP por UDP.",
            )
            .with_action("Verifique regras de firewall e SIP ALG para UDP 5060."),
        )
    } else if !udp.ok && !tcp.ok {
        (
            None,
            "Inconclusivo",
            Finding::new(
                Level::Warning,
                "Teste de SIP ALG sem resposta",
                "Nenhuma das tentativas respondeu: saída SIP (5060) bloqueada ou sem internet.",
            )
            .with_action("Libere a saída UDP/TCP 5060 no firewall para concluir o teste."),
        )
    } else {
        (
            Some(false),
            "Inativo",
            Finding::new(Level::Ok, "SIP ALG desativado", "Nenhuma alteração nos pacotes SIP em UDP e TCP."),
        )
    };
    AlgResult {
        server: DEFAULT_LABEL,
        alg_detected: alg,
        status,
        tests: vec![udp, tcp],
        local,
        public,
        finding,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_address_never_leaks() {
        let s = default_server();
        assert!(!s.is_empty());
        let masked = mask(&format!("INVITE sip:{DETECTOR_USER}@{s}:5060 SIP/2.0"));
        assert!(!masked.contains(&s));
        assert!(masked.contains(DEFAULT_LABEL));
    }

    /// Servidor espelho falso no loopback; `alg` = reescreve o SDP como um roteador com SIP ALG.
    fn fake_mirror(alg: bool) -> u16 {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut buf = [0u8; 65535];
            let (n, from) = s.recv_from(&mut buf).unwrap();
            let mut req = String::from_utf8_lossy(&buf[..n]).to_string();
            if alg {
                req = req.replace("c=IN IP4 127.0.0.1", "c=IN IP4 203.0.113.9");
            }
            let (head, body) = req.split_once("\r\n\r\n").unwrap();
            let enc = |t: &str| base64::engine::general_purpose::STANDARD.encode(t);
            for (line, content) in [
                ("180 Body contains mirrored request first line and headers", enc(head)),
                ("500 Body contains mirrored request body", enc(body)),
            ] {
                let msg = format!(
                    "SIP/2.0 {line}\r\nVia: SIP/2.0/UDP 127.0.0.1;received=127.0.0.1;rport=5\r\nContent-Length: {}\r\n\r\n{content}",
                    content.len()
                );
                s.send_to(msg.as_bytes(), from).unwrap();
            }
        });
        port
    }

    #[test]
    fn clean_path_is_not_alg() {
        let port = fake_mirror(false);
        let t = one("127.0.0.1".parse().unwrap(), "127.0.0.1", port, "UDP", Duration::from_secs(2));
        assert!(t.ok, "{t:?}");
        assert!(!t.modified, "{t:?}");
    }

    #[test]
    fn rewritten_sdp_is_alg() {
        let port = fake_mirror(true);
        let t = one("127.0.0.1".parse().unwrap(), "127.0.0.1", port, "UDP", Duration::from_secs(2));
        assert!(t.ok && t.modified && t.sdp_modified, "{t:?}");
        assert!(t.diff.iter().any(|l| l.contains("203.0.113.9")));
    }

    #[test]
    fn detects_rewritten_sdp() {
        let sent = lines("c=IN IP4 192.168.0.10\r\nm=audio 40000 RTP/AVP 0");
        let recv = lines("c=IN IP4 177.10.20.30\r\nm=audio 40000 RTP/AVP 0");
        let diff: Vec<_> = sent.iter().filter(|l| !recv.contains(l)).collect();
        assert_eq!(diff.len(), 1);
    }
}
