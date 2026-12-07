//! SIP ALG: o roteador reescreve pacotes SIP? (causa clássica de áudio mudo e ramal caindo).
//!
//! Modo conclusivo, com servidor espelho: um INVITE com o IP privado no SDP vai por UDP/5060 e
//! TCP/5060; o servidor devolve em base64 exatamente o que recebeu. Comparando enviado × recebido
//! sabemos se algo no caminho mexeu em cabeçalhos ou no SDP.
//!
//! O endereço do servidor padrão nunca aparece na tela, em logs ou relatórios: é "Servidor Comunic".

use crate::{tr, trf};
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
/// Espelho do Servidor Comunic (comunic-probe na VPS da Magalu, mesmo IP do teste RTP/NAT).
const D: &[u8] = &[114, 88, 90, 91, 87, 90, 77, 103, 103, 115, 65, 92, 66];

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
            t.error = Some(trf!("falha de conexão: {e}", "connection failed: {e}", "连接失败：{e}"));
            return t;
        }
    };
    if msgs.is_empty() {
        t.error = Some(
            tr!(
                "sem resposta (bloqueado ou servidor fora do ar)",
                "no answer (blocked or server down)",
                "无响应（被阻断或服务器宕机）"
            )
            .into(),
        );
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
        t.error = Some(
            tr!(
                "o servidor respondeu, mas não espelhou a mensagem",
                "the server answered but did not mirror the message",
                "服务器已响应，但没有回显消息"
            )
            .into(),
        );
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
        let what = if udp.sdp_modified || tcp.sdp_modified {
            tr!("cabeçalhos e o SDP (áudio)", "headers and the SDP (audio)", "报头和 SDP（音频）")
        } else {
            tr!("cabeçalhos", "headers", "报头")
        };
        let via = match (udp.modified, tcp.modified) {
            (true, true) => "UDP e TCP",
            (true, false) => "UDP",
            _ => "TCP",
        };
        (
            Some(true),
            tr!("Ativo", "Active", "启用"),
            Finding::new(Level::Critical, tr!("SIP ALG ativo no roteador", "SIP ALG active on the router", "路由器启用了 SIP ALG"), trf!("O INVITE por {via}/5060 teve {what} reescritos no caminho. Isso causa áudio mudo e ramais caindo do registro.", "The INVITE over {via}/5060 had its {what} rewritten along the way. This causes one-way/no audio and extensions dropping their registration.", "通过 {via}/5060 发送的 INVITE 的{what}在途中被改写。这会导致无声/单通，以及分机掉注册。"))
                .with_action(tr!("Desative o SIP ALG (às vezes chamado de SIP Helper ou SIP Passthrough) no roteador ou firewall.", "Disable the SIP ALG (sometimes called SIP Helper or SIP Passthrough) on the router or firewall.", "在路由器或防火墙上关闭 SIP ALG（有时称为 SIP Helper 或 SIP Passthrough）。")),
        )
    } else if !udp.ok && tcp.ok {
        (
            None,
            tr!("Inconclusivo", "Inconclusive", "无法确定"),
            Finding::new(
                Level::Warning,
                tr!("SIP por UDP bloqueado", "SIP over UDP blocked", "UDP 上的 SIP 被阻断"),
                tr!(
                    "O TCP/5060 respondeu, mas o UDP/5060 não: ALG ou firewall descartando SIP por UDP.",
                    "TCP/5060 answered, but UDP/5060 did not: ALG or firewall dropping SIP over UDP.",
                    "TCP/5060 有响应，但 UDP/5060 没有：ALG 或防火墙丢弃了 UDP 上的 SIP。"
                ),
            )
            .with_action(tr!(
                "Verifique regras de firewall e SIP ALG para UDP 5060.",
                "Check firewall rules and SIP ALG for UDP 5060.",
                "请检查 UDP 5060 的防火墙规则和 SIP ALG。"
            )),
        )
    } else if !udp.ok && !tcp.ok {
        (
            None,
            tr!("Inconclusivo", "Inconclusive", "无法确定"),
            Finding::new(
                Level::Warning,
                tr!("Teste de SIP ALG sem resposta", "SIP ALG test got no answer", "SIP ALG 测试无响应"),
                tr!(
                    "Nenhuma das tentativas respondeu: saída SIP (5060) bloqueada ou sem internet.",
                    "None of the attempts answered: outgoing SIP (5060) blocked or no internet.",
                    "所有尝试均无响应：SIP 出站（5060）被阻断或无互联网。"
                ),
            )
            .with_action(tr!(
                "Libere a saída UDP/TCP 5060 no firewall para concluir o teste.",
                "Allow outgoing UDP/TCP 5060 on the firewall to complete the test.",
                "请在防火墙上放行 UDP/TCP 5060 出站以完成测试。"
            )),
        )
    } else {
        (
            Some(false),
            tr!("Inativo", "Inactive", "未启用"),
            Finding::new(
                Level::Ok,
                tr!("SIP ALG desativado", "SIP ALG disabled", "SIP ALG 已关闭"),
                tr!(
                    "Nenhuma alteração nos pacotes SIP em UDP e TCP.",
                    "No changes to SIP packets over UDP and TCP.",
                    "UDP 和 TCP 上的 SIP 数据包均未被修改。"
                ),
            ),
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

// ───────────────────────────────────────── modo heurístico (PABX do cliente)

#[derive(Debug, Clone, Serialize)]
pub struct HeuristicTest {
    pub transport: &'static str,
    pub ok: bool,
    pub rtt_ms: Option<f64>,
    /// "200 OK", "401 Unauthorized"…
    pub status: Option<String>,
    pub agent: Option<String>,
    pub sent_via: Option<String>,
    pub recv_via: Option<String>,
    pub sent_call_id: Option<String>,
    pub recv_call_id: Option<String>,
    /// IP:porta que o PABX viu (Via received/rport).
    pub seen_from: Option<String>,
    pub via_rewritten: bool,
    pub call_id_rewritten: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeuristicResult {
    pub target: String,
    pub local: Option<String>,
    pub public: Option<String>,
    /// Há NAT entre o computador e o PABX? (`None` = PABX não informou)
    pub nat: Option<bool>,
    pub alg_detected: Option<bool>,
    pub status: &'static str,
    pub tests: Vec<HeuristicTest>,
    pub finding: Finding,
}

/// Endereço do Via, sem os parâmetros: "SIP/2.0/UDP 10.0.0.5:5062".
fn via_sent_by(via: &str) -> String {
    via.split(';').next().unwrap_or("").split(',').next().unwrap_or("").trim().to_string()
}

fn via_param<'a>(via: &'a str, k: &str) -> Option<&'a str> {
    via.split(';')
        .skip(1)
        .filter_map(|x| x.split_once('='))
        .find(|(a, _)| a.trim() == k)
        .map(|(_, v)| v.trim())
}

fn read_reply_tcp(s: &mut TcpStream, end: Instant) -> Option<SipMessage> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    while Instant::now() < end {
        let _ = s.set_read_timeout(Some(
            end.saturating_duration_since(Instant::now()).max(Duration::from_millis(20)),
        ));
        let n = match s.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let m = SipMessage::parse(&String::from_utf8_lossy(&buf[..pos + 4]));
            let clen: usize = m.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            buf.drain(..(pos + 4 + clen).min(buf.len()));
            if m.status_code().unwrap_or(0) >= 200 {
                return Some(m);
            }
        }
    }
    None
}

fn heuristic_one(
    ip: IpAddr,
    host: &str,
    port: u16,
    transport: &'static str,
    timeout: Duration,
) -> HeuristicTest {
    let mut t = HeuristicTest {
        transport,
        ok: false,
        rtt_ms: None,
        status: None,
        agent: None,
        sent_via: None,
        recv_via: None,
        sent_call_id: None,
        recv_call_id: None,
        seen_from: None,
        via_rewritten: false,
        call_id_rewritten: false,
        error: None,
    };
    let t0 = Instant::now();
    let r: std::io::Result<(String, Option<SipMessage>)> = (|| {
        if transport == "UDP" {
            let s = UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
            s.connect((ip, port))?;
            let req = super::sip::options_request(host, port, s.local_addr()?, "UDP");
            let mut buf = [0u8; 65535];
            for attempt in 1..=3u32 {
                s.send(req.as_bytes())?;
                let end = t0 + timeout * attempt / 3;
                while Instant::now() < end {
                    s.set_read_timeout(Some(
                        end.saturating_duration_since(Instant::now()).max(Duration::from_millis(20)),
                    ))?;
                    match s.recv(&mut buf) {
                        Ok(n) => {
                            let m = SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
                            if m.status_code().unwrap_or(0) >= 200 {
                                return Ok((req, Some(m)));
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                            return Err(e);
                        }
                        Err(_) => break,
                    }
                }
            }
            Ok((req, None))
        } else {
            let mut s = TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout)?;
            let req = super::sip::options_request(host, port, s.local_addr()?, "TCP");
            s.write_all(req.as_bytes())?;
            let m = read_reply_tcp(&mut s, t0 + timeout);
            Ok((req, m))
        }
    })();
    let (req, resp) = match r {
        Ok(x) => x,
        Err(e) => {
            t.error = Some(trf!("falha de conexão: {e}", "connection failed: {e}", "连接失败：{e}"));
            return t;
        }
    };
    let sent = SipMessage::parse(&req);
    t.sent_via = sent.get("via").map(via_sent_by);
    t.sent_call_id = sent.get("call-id").map(str::to_string);
    let Some(m) = resp else {
        t.error = Some(
            tr!(
                "sem resposta (porta fechada, bloqueada ou o PABX ignora OPTIONS)",
                "no answer (port closed, blocked, or the PBX ignores OPTIONS)",
                "无响应（端口关闭、被阻断，或 PBX 忽略 OPTIONS）"
            )
            .into(),
        );
        return t;
    };
    t.ok = true;
    t.rtt_ms = Some(t0.elapsed().as_secs_f64() * 1000.0);
    t.status = Some(m.start_line.trim_start_matches("SIP/2.0 ").to_string());
    t.agent = m.agent().map(str::to_string);
    t.recv_call_id = m.get("call-id").map(str::to_string);
    if let Some(via) = m.get("via") {
        t.recv_via = Some(via_sent_by(via));
        if let Some(rcv) = via_param(via, "received") {
            t.seen_from = Some(format!("{rcv}:{}", via_param(via, "rport").unwrap_or("?")));
        }
    }
    // O servidor deve devolver Via e Call-ID exatamente como recebeu; se mudaram, algo reescreveu.
    t.via_rewritten = t.recv_via.is_some() && t.recv_via != t.sent_via;
    t.call_id_rewritten = t.recv_call_id.is_some() && t.recv_call_id != t.sent_call_id;
    t
}

/// Teste heurístico contra um PABX/servidor SIP qualquer (OPTIONS por UDP e TCP).
///
/// Menos conclusivo que o espelho: o PABX devolve só os cabeçalhos de transação. Se o Via ou o
/// Call-ID voltam diferentes do que foi enviado, um ALG no caminho os reescreveu.
pub fn heuristic(host: &str, port: u16) -> Result<HeuristicResult, String> {
    let host = host.trim();
    let ip: IpAddr = match host.parse() {
        Ok(ip) => ip,
        Err(_) => super::resolve_v4(host).map(IpAddr::V4).ok_or_else(|| {
            trf!("não foi possível resolver \"{host}\"", "could not resolve \"{host}\"", "无法解析“{host}”")
        })?,
    };
    let timeout = Duration::from_secs(3);
    let (udp, tcp) = std::thread::scope(|s| {
        let u = s.spawn(|| heuristic_one(ip, host, port, "UDP", timeout));
        let t = s.spawn(|| heuristic_one(ip, host, port, "TCP", timeout));
        (u.join().unwrap(), t.join().unwrap())
    });
    let local = super::local_ip_for(ip).map(|l| l.to_string());
    let public = udp
        .seen_from
        .clone()
        .or(tcp.seen_from.clone())
        .map(|s| s.rsplit_once(':').map_or(s.clone(), |x| x.0.to_string()));
    let nat = public.as_ref().zip(local.as_ref()).map(|(p, l)| p != l);
    let rewritten = |t: &HeuristicTest| t.via_rewritten || t.call_id_rewritten;
    let (alg, status, finding) = if rewritten(&udp) || rewritten(&tcp) {
        let via = match (rewritten(&udp), rewritten(&tcp)) {
            (true, true) => "UDP e TCP",
            (true, false) => "UDP",
            _ => "TCP",
        };
        (
            Some(true),
            tr!("Ativo", "Active", "启用"),
            Finding::new(
                Level::Critical,
                tr!("SIP ALG ativo no caminho até o PABX", "SIP ALG active on the path to the PBX", "到 PBX 的路径上启用了 SIP ALG"),
                trf!(
                    "O PABX recebeu por {via} cabeçalhos diferentes dos enviados (Via/Call-ID reescritos).", "The PBX received over {via} headers different from the ones sent (Via/Call-ID rewritten).", "PBX 通过 {via} 收到的报头与发送的不同（Via/Call-ID 被改写）。"
                ),
            )
            .with_action(tr!("Desative o SIP ALG (SIP Helper / SIP Passthrough) no roteador ou firewall.", "Disable the SIP ALG (SIP Helper / SIP Passthrough) on the router or firewall.", "在路由器或防火墙上关闭 SIP ALG（SIP Helper / SIP Passthrough）。")),
        )
    } else if !udp.ok && !tcp.ok {
        (
            None,
            tr!("Inconclusivo", "Inconclusive", "无法确定"),
            Finding::new(
                Level::Warning,
                tr!("PABX não respondeu", "PBX did not answer", "PBX 无响应"),
                trf!(
                    "Nenhuma resposta SIP de {host}:{port} por UDP nem TCP.",
                    "No SIP answer from {host}:{port} over UDP or TCP.",
                    "{host}:{port} 在 UDP 和 TCP 上均无 SIP 响应。"
                ),
            )
            .with_action(tr!(
                "Confira endereço e porta SIP do PABX e se o firewall/fail2ban dele não bloqueou este IP.",
                "Check the PBX's SIP address and port and whether its firewall/fail2ban blocked this IP.",
                "请检查 PBX 的 SIP 地址和端口，以及其防火墙/fail2ban 是否封锁了此 IP。"
            )),
        )
    } else if nat == Some(false) {
        (
            None,
            tr!("Sem NAT", "No NAT", "无 NAT"),
            Finding::new(Level::Ok, tr!("Sem NAT até o PABX", "No NAT to the PBX", "到 PBX 无 NAT"), tr!("O PABX está na mesma rede (sem NAT): não há roteador que possa aplicar SIP ALG neste caminho.", "The PBX is on the same network (no NAT): there is no router that could apply SIP ALG on this path.", "PBX 在同一网络中（无 NAT）：此路径上没有可能应用 SIP ALG 的路由器。")),
        )
    } else if !udp.ok {
        (
            None,
            tr!("Inconclusivo", "Inconclusive", "无法确定"),
            Finding::new(Level::Warning, tr!("SIP por UDP sem resposta", "SIP over UDP got no answer", "UDP 上的 SIP 无响应"), tr!("O TCP respondeu, mas o UDP não: ALG ou firewall pode estar descartando SIP por UDP.", "TCP answered, but UDP did not: ALG or firewall may be dropping SIP over UDP.", "TCP 有响应，但 UDP 没有：ALG 或防火墙可能在丢弃 UDP 上的 SIP。"))
                .with_action(tr!("Verifique SIP ALG e regras de UDP 5060 no roteador; use o teste com o Servidor Comunic para confirmar.", "Check SIP ALG and UDP 5060 rules on the router; use the test with the Comunic Server to confirm.", "请检查路由器上的 SIP ALG 和 UDP 5060 规则；可用 Comunic 服务器测试进行确认。")),
        )
    } else {
        (
            Some(false),
            tr!("Inativo", "Inactive", "未启用"),
            Finding::new(Level::Ok, tr!("Nenhuma reescrita detectada", "No rewriting detected", "未检测到改写"), tr!("Via e Call-ID chegaram intactos ao PABX. Para analisar também o SDP (áudio), use o teste com o Servidor Comunic.", "Via and Call-ID reached the PBX intact. To also analyze the SDP (audio), use the test with the Comunic Server.", "Via 和 Call-ID 原样到达 PBX。如需同时分析 SDP（音频），请使用 Comunic 服务器测试。")),
        )
    };
    Ok(HeuristicResult {
        target: format!("{host}:{port}"),
        local,
        public,
        nat,
        alg_detected: alg,
        status,
        tests: vec![udp, tcp],
        finding,
    })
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

    /// O espelho do comunic-probe fala o mesmo formato que o servidor usado hoje (UDP e TCP).
    #[test]
    fn works_with_comunic_probe_mirror() {
        let p = comunic_probe::server::start(comunic_probe::server::Config {
            bind: std::net::Ipv4Addr::LOCALHOST,
            sip_port: 0,
            control_port: 0,
            alt_port: 0,
            rtp_port: 0,
            report_every: None,
            ..Default::default()
        })
        .unwrap()
        .ports;
        for tr in ["UDP", "TCP"] {
            let t = one("127.0.0.1".parse().unwrap(), "127.0.0.1", p.sip, tr, Duration::from_secs(2));
            assert!(t.ok && !t.modified, "{t:?}");
            assert!(t.seen_from.as_deref().is_some_and(|s| s.starts_with("127.0.0.1:")), "{t:?}");
        }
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

    /// PABX falso que responde ao OPTIONS; `alg` = o "roteador" reescreveu o Via.
    fn fake_pabx(alg: bool) -> u16 {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut buf = [0u8; 65535];
            let (n, from) = s.recv_from(&mut buf).unwrap();
            let req = SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
            let mut via = req.get("via").unwrap().to_string();
            if alg {
                via = via.replace("127.0.0.1", "203.0.113.9");
            }
            let msg = format!(
                "SIP/2.0 200 OK\r\nVia: {via};received=127.0.0.1\r\nCall-ID: {}\r\nUser-Agent: Yeastar P-Series\r\nContent-Length: 0\r\n\r\n",
                req.get("call-id").unwrap()
            );
            s.send_to(msg.as_bytes(), from).unwrap();
        });
        port
    }

    #[test]
    fn heuristic_detects_rewrite() {
        let ip = "127.0.0.1".parse().unwrap();
        let t = heuristic_one(ip, "127.0.0.1", fake_pabx(false), "UDP", Duration::from_secs(2));
        assert!(t.ok && !t.via_rewritten && !t.call_id_rewritten, "{t:?}");
        assert_eq!(t.agent.as_deref(), Some("Yeastar P-Series"));
        let t = heuristic_one(ip, "127.0.0.1", fake_pabx(true), "UDP", Duration::from_secs(2));
        assert!(t.ok && t.via_rewritten, "{t:?}");
    }
}
