//! Descoberta da porta SIP: quando o PABX não responde na porta configurada (alguém mudou a porta
//! no PABX, ou o ramal foi cadastrado com a porta errada), manda um OPTIONS nas portas SIP mais
//! usadas, em paralelo, e diz onde ele respondeu.

use serde::Serialize;
use std::net::IpAddr;
use std::time::Duration;

use super::qualify::probe;
use super::transport::{resolve, split_server, Conn, Target, Transport};

/// Portas tentadas por transporte. Padrões (5060/5061), as alternativas comuns de PABX e
/// operadoras (5080, 5160, 6060…) e as que provedores usam para fugir de varredura.
pub const UDP_TCP_PORTS: [u16; 12] =
    [5060, 5080, 5070, 5062, 5160, 5090, 6060, 7060, 8060, 15060, 25060, 50600];
pub const TLS_PORTS: [u16; 6] = [5061, 5081, 5161, 6061, 15061, 5063];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Found {
    pub transport: Transport,
    pub port: u16,
    pub ms: f64,
    /// Resposta ao OPTIONS ("200 OK", "404 Not Found"…).
    pub status: String,
    /// Server/User-Agent (ex.: "Yeastar P-Series").
    pub agent: Option<String>,
}

/// Procura em quais portas o servidor responde SIP. `server` pode vir com porta (ela também é
/// tentada). Retorna em ordem: mais rápido primeiro.
pub fn find_sip_ports(
    server: &str,
    transports: &[Transport],
    timeout: Duration,
) -> Result<Vec<Found>, String> {
    let (host, port) = split_server(server);
    // resolve uma vez (sem SRV: aqui queremos testar porta por porta)
    let base = resolve(&host, Transport::Udp)?;
    let ip: IpAddr = base.ip;
    let mut cands: Vec<(Transport, u16)> = Vec::new();
    for &t in transports {
        let list: &[u16] = if t == Transport::Tls { &TLS_PORTS } else { &UDP_TCP_PORTS };
        if let Some(p) = port {
            cands.push((t, p));
        }
        for &p in list {
            if !cands.contains(&(t, p)) {
                cands.push((t, p));
            }
        }
    }
    let mut found: Vec<Found> = std::thread::scope(|s| {
        let hs: Vec<_> = cands
            .iter()
            .map(|&(t, p)| {
                let host = host.clone();
                s.spawn(move || {
                    let tg = Target { host: host.clone(), ip, port: p, srv: false };
                    let mut c = Conn::open(&tg, t, timeout).ok()?;
                    let (ms, status, agent, _) = probe(&mut c, &host, timeout).ok()?;
                    Some(Found { transport: t, port: p, ms: (ms * 10.0).round() / 10.0, status, agent })
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    });
    found.sort_by(|a, b| a.ms.total_cmp(&b.ms));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    /// Um "PABX" que só responde OPTIONS numa porta alta: a descoberta acha.
    #[test]
    fn finds_moved_port() {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = sock.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok((n, from)) = sock.recv_from(&mut buf) {
                let m = crate::net::sip::SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
                let r = format!(
                    "SIP/2.0 200 OK\r\nVia: {}\r\nFrom: {}\r\nTo: {};tag=x\r\nCall-ID: {}\r\nCSeq: {}\r\nServer: PABX de teste\r\nContent-Length: 0\r\n\r\n",
                    m.get("via").unwrap_or(""),
                    m.get("from").unwrap_or(""),
                    m.get("to").unwrap_or(""),
                    m.get("call-id").unwrap_or(""),
                    m.get("cseq").unwrap_or("")
                );
                let _ = sock.send_to(r.as_bytes(), from);
            }
        });
        // a porta "configurada" é a que funciona: aparece; as padrão não respondem
        let f = find_sip_ports(&format!("127.0.0.1:{port}"), &[Transport::Udp], Duration::from_millis(800))
            .unwrap();
        assert!(f.iter().any(|x| x.port == port && x.agent.as_deref() == Some("PABX de teste")), "{f:?}");
    }
}
