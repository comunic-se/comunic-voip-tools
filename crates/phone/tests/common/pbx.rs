//! PABX de mentira para testes e para o laboratório (`cargo run --example lab`): registrar com
//! digest e proxy SIP sem estado, em UDP, TCP e TLS (certificado de teste autoassinado).
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comunic_core::net::sip::SipMessage;
use comunic_core::voip::digest;

pub const PASS: &str = "SenhaForte1";

pub struct Pbx {
    pub addr: SocketAddr,
    pub tcp: Option<SocketAddr>,
    pub tls: Option<SocketAddr>,
    /// Quantas vezes cada método passou pelo proxy.
    pub seen: Arc<Mutex<Vec<String>>>,
}

fn via_branch(v: &str) -> String {
    v.split(';').find_map(|p| p.trim().strip_prefix("branch=")).unwrap_or("").to_string()
}

fn header_param(h: &str, k: &str) -> Option<String> {
    h.split([',', ' ']).find_map(|p| {
        let (a, b) = p.split_once('=')?;
        (a.trim() == k).then(|| b.trim().trim_matches('"').to_string())
    })
}

pub fn start_pbx() -> Pbx {
    start_pbx_at("127.0.0.1:0")
}

pub fn start_pbx_at(bind: &str) -> Pbx {
    start(bind, false)
}

/// UDP, TCP e TLS na mesma porta de número livre (TCP e TLS em portas próprias).
pub fn start_pbx_streams() -> Pbx {
    start("127.0.0.1:0", true)
}

type Conns = Arc<Mutex<HashMap<SocketAddr, Sender<Vec<u8>>>>>;

/// Lê mensagens de uma conexão (TCP ou TLS) e escreve o que o proxy mandar para ela.
fn serve<S: Read + Write>(mut s: S, peer: SocketAddr, inbox: Sender<(SocketAddr, String)>, conns: Conns) {
    let (tx, rx) = channel::<Vec<u8>>();
    conns.lock().unwrap().insert(peer, tx);
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        while let Ok(out) = rx.try_recv() {
            if s.write_all(&out).is_err() {
                return;
            }
        }
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        loop {
            while buf.starts_with(b"\r\n") {
                buf.drain(..2);
            }
            let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { break };
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let clen: usize = SipMessage::parse(&head)
                .get("content-length")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            if buf.len() < pos + 4 + clen {
                break;
            }
            let msg: Vec<u8> = buf.drain(..pos + 4 + clen).collect();
            let _ = inbox.send((peer, String::from_utf8_lossy(&msg).to_string()));
        }
    }
    conns.lock().unwrap().remove(&peer);
}

fn tls_acceptor() -> native_tls::TlsAcceptor {
    let cert = include_bytes!("teste-cert.pem");
    let key = include_bytes!("teste-key.pem");
    let id = native_tls::Identity::from_pkcs8(cert, key).expect("identidade de teste");
    native_tls::TlsAcceptor::new(id).expect("acceptor TLS")
}

fn start(bind: &str, streams: bool) -> Pbx {
    let sock = UdpSocket::bind(bind).unwrap();
    let addr = sock.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = Arc::clone(&seen);
    let (inbox, rx) = channel::<(SocketAddr, String)>();
    let conns: Conns = Arc::default();
    {
        let (sock, inbox) = (sock.try_clone().unwrap(), inbox.clone());
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 65535];
            loop {
                if let Ok((n, from)) = sock.recv_from(&mut buf) {
                    let _ = inbox.send((from, String::from_utf8_lossy(&buf[..n]).to_string()));
                }
            }
        });
    }
    let (mut tcp_addr, mut tls_addr) = (None, None);
    if streams {
        for tls in [false, true] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            if tls {
                tls_addr = l.local_addr().ok();
            } else {
                tcp_addr = l.local_addr().ok();
            }
            let (inbox, conns) = (inbox.clone(), Arc::clone(&conns));
            std::thread::spawn(move || {
                let acceptor = tls.then(tls_acceptor);
                for s in l.incoming().flatten() {
                    let peer = s.peer_addr().unwrap();
                    let (inbox, conns, acceptor) = (inbox.clone(), Arc::clone(&conns), acceptor.clone());
                    std::thread::spawn(move || {
                        let _ = s.set_nodelay(true);
                        match acceptor {
                            Some(a) => {
                                let Ok(t) = a.accept(s) else { return };
                                let _ = t.get_ref().set_read_timeout(Some(Duration::from_millis(15)));
                                serve(t, peer, inbox, conns);
                            }
                            None => {
                                let _ = s.set_read_timeout(Some(Duration::from_millis(15)));
                                serve(s, peer, inbox, conns);
                            }
                        }
                    });
                }
            });
        }
    }
    let send_conns = Arc::clone(&conns);
    let out = move |data: &[u8], dst: SocketAddr| match send_conns.lock().unwrap().get(&dst) {
        Some(tx) => {
            let _ = tx.send(data.to_vec());
        }
        None => {
            let _ = sock.send_to(data, dst);
        }
    };
    std::thread::spawn(move || {
        let mut reg: HashMap<String, SocketAddr> = HashMap::new();
        let nonce = "abc123nonce";
        for (from, raw) in rx {
            if raw.trim().is_empty() {
                continue;
            }
            let m = SipMessage::parse(&raw);
            if m.is_response() {
                // tira a nossa Via e manda para a próxima (received/rport)
                let mut lines: Vec<&str> = raw.split("\r\n").collect();
                let first_via = lines.iter().position(|l| l.to_lowercase().starts_with("via:")).unwrap();
                lines.remove(first_via);
                let next = lines.iter().find(|l| l.to_lowercase().starts_with("via:")).map(|s| s.to_string());
                let Some(next) = next else { continue };
                let ip = header_param(&next.replace(';', " "), "received").unwrap_or("127.0.0.1".into());
                let port = header_param(&next.replace(';', " "), "rport")
                    .and_then(|p| p.parse::<u16>().ok())
                    .unwrap();
                let dst: SocketAddr = format!("{ip}:{port}").parse().unwrap();
                out(lines.join("\r\n").as_bytes(), dst);
                continue;
            }
            let method = m.start_line.split_whitespace().next().unwrap_or("").to_string();
            seen2.lock().unwrap().push(method.clone());
            let ruri = m.start_line.split_whitespace().nth(1).unwrap_or("").to_string();
            let user = ruri.trim_start_matches("sip:").split(['@', ';']).next().unwrap_or("").to_string();
            let reply = |code: u16, reason: &str, extra: &str| {
                let mut s = format!("SIP/2.0 {code} {reason}\r\n");
                for (k, v) in &m.headers {
                    if k == "via" {
                        s.push_str(&format!("Via: {v};received={};rport={}\r\n", from.ip(), from.port()));
                        break;
                    }
                }
                let to = m.get("to").unwrap_or("");
                let to = if to.contains("tag=") { to.to_string() } else { format!("{to};tag=pbx1") };
                s.push_str(&format!(
                    "From: {}\r\nTo: {to}\r\nCall-ID: {}\r\nCSeq: {}\r\n{extra}Server: FakePBX\r\nContent-Length: 0\r\n\r\n",
                    m.get("from").unwrap_or(""),
                    m.get("call-id").unwrap_or(""),
                    m.get("cseq").unwrap_or("")
                ));
                s
            };
            let authorized = |hdr: &str| -> bool {
                let Some(a) = m.get(hdr) else { return false };
                let get = |k: &str| header_param(a, k).unwrap_or_default();
                let ch = digest::Challenge {
                    realm: "fakepbx".into(),
                    nonce: nonce.into(),
                    opaque: None,
                    algorithm: "MD5".into(),
                    qop: Some("auth".into()),
                    stale: false,
                };
                let nc = u32::from_str_radix(&get("nc"), 16).unwrap_or(0);
                let expected =
                    digest::answer(&ch, &method, &get("uri"), &get("username"), PASS, nc, &get("cnonce"));
                header_param(&expected, "response") == Some(get("response"))
            };
            let challenge = format!("realm=\"fakepbx\", nonce=\"{nonce}\", algorithm=MD5, qop=\"auth\"");
            match method.as_str() {
                "REGISTER" => {
                    if !authorized("authorization") {
                        let r =
                            reply(401, "Unauthorized", &format!("WWW-Authenticate: Digest {challenge}\r\n"));
                        out(r.as_bytes(), from);
                        continue;
                    }
                    let aor = m.get("to").map(|t| t.trim_start_matches('<').to_string()).unwrap_or_default();
                    let u = aor.trim_start_matches("sip:").split('@').next().unwrap_or("").to_string();
                    let exp = m.get("expires").unwrap_or("300").trim().to_string();
                    if exp == "0" {
                        reg.remove(&u);
                    } else {
                        reg.insert(u, from);
                    }
                    let contact = m.get("contact").unwrap_or("").to_string();
                    let r = reply(200, "OK", &format!("Contact: {contact}\r\nExpires: {exp}\r\n"));
                    out(r.as_bytes(), from);
                }
                "OPTIONS" if user.is_empty() => {
                    out(reply(200, "OK", "").as_bytes(), from);
                }
                _ => {
                    // INVITE inicial exige autenticação de proxy
                    let initial = method == "INVITE" && !m.get("to").unwrap_or("").contains("tag=");
                    if initial && !authorized("proxy-authorization") {
                        let r = reply(
                            407,
                            "Proxy Authentication Required",
                            &format!("Proxy-Authenticate: Digest {challenge}\r\n"),
                        );
                        out(r.as_bytes(), from);
                        continue;
                    }
                    // destino: Contact registrado (por número) ou o ip:porta da Request-URI
                    let dst = reg.get(&user).copied().or_else(|| {
                        let hp = ruri
                            .trim_start_matches("sip:")
                            .split(['@'])
                            .nth(1)?
                            .split(';')
                            .next()?
                            .to_string();
                        let a: SocketAddr = hp.parse().ok()?;
                        // o UA só fala com o PABX: entrega no endereço registrado com esse contato
                        reg.values().find(|r| r.port() == a.port()).copied().or(Some(a))
                    });
                    let Some(dst) = dst else {
                        if method != "ACK" {
                            out(reply(404, "Not Found", "").as_bytes(), from);
                        }
                        continue;
                    };
                    // marca de onde veio e acrescenta a nossa Via (branch estável para o CANCEL casar)
                    let mut out_msg = String::new();
                    let mut done_via = false;
                    for (i, l) in raw.split("\r\n").enumerate() {
                        if i == 0 {
                            out_msg.push_str(l);
                            out_msg.push_str("\r\n");
                            continue;
                        }
                        if !done_via && l.to_lowercase().starts_with("via:") {
                            let b = via_branch(l);
                            out_msg.push_str(&format!("Via: SIP/2.0/UDP {addr};branch=z9hG4bKpx{b}\r\n"));
                            let l = l.replace(";rport", "");
                            out_msg.push_str(&format!(
                                "{l};received={};rport={}\r\n",
                                from.ip(),
                                from.port()
                            ));
                            done_via = true;
                            continue;
                        }
                        if l.to_lowercase().starts_with("proxy-authorization:") {
                            continue;
                        }
                        out_msg.push_str(l);
                        if i < raw.split("\r\n").count() - 1 {
                            out_msg.push_str("\r\n");
                        }
                    }
                    out(out_msg.as_bytes(), dst);
                }
            }
        }
    });
    Pbx { addr, tcp: tcp_addr, tls: tls_addr, seen }
}
