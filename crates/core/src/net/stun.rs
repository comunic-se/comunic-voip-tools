//! STUN (RFC 5389): IP público e tipo de NAT, sem servidor próprio.
//!
//! Do mesmo socket local consulta dois servidores: mesmo IP:porta público nas duas respostas =
//! NAT "cone" (bom para VoIP); portas diferentes = NAT simétrico (exige keep-alive/rport e
//! costuma causar áudio mudo com PABX na nuvem).

use serde::Serialize;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::time::Duration;

use crate::verdict::{Finding, Level};

const SERVERS: &[&str] = &["stun.cloudflare.com:3478", "stun.l.google.com:19302", "stun.sipgate.net:3478"];
const MAGIC: u32 = 0x2112_A442;

fn request() -> [u8; 20] {
    let mut b = [0u8; 20];
    b[0..2].copy_from_slice(&0x0001u16.to_be_bytes()); // Binding Request
    b[4..8].copy_from_slice(&MAGIC.to_be_bytes());
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    b[8..20].copy_from_slice(&t.to_be_bytes()[4..16]);
    b
}

fn parse(resp: &[u8], txid: &[u8]) -> Option<SocketAddrV4> {
    if resp.len() < 20 || resp[0..2] != [0x01, 0x01] || &resp[8..20] != txid {
        return None;
    }
    let mut i = 20;
    let mut mapped = None;
    while i + 4 <= resp.len() {
        let t = u16::from_be_bytes([resp[i], resp[i + 1]]);
        let l = u16::from_be_bytes([resp[i + 2], resp[i + 3]]) as usize;
        let v = resp.get(i + 4..i + 4 + l)?;
        if v.len() >= 8 && v[1] == 0x01 {
            let port = u16::from_be_bytes([v[2], v[3]]);
            let ip = [v[4], v[5], v[6], v[7]];
            match t {
                0x0020 => {
                    // XOR-MAPPED-ADDRESS
                    let m = MAGIC.to_be_bytes();
                    let ip = Ipv4Addr::new(ip[0] ^ m[0], ip[1] ^ m[1], ip[2] ^ m[2], ip[3] ^ m[3]);
                    return Some(SocketAddrV4::new(ip, port ^ (MAGIC >> 16) as u16));
                }
                0x0001 => mapped = Some(SocketAddrV4::new(ip.into(), port)),
                _ => {}
            }
        }
        i += 4 + l.div_ceil(4) * 4;
    }
    mapped
}

fn binding(sock: &UdpSocket, server: &str) -> Option<SocketAddrV4> {
    let addr = server.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)?;
    let req = request();
    let mut buf = [0u8; 512];
    for _ in 0..2 {
        sock.send_to(&req, addr).ok()?;
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            if let Some(a) = parse(&buf[..n], &req[8..20]) {
                return Some(a);
            }
        }
    }
    None
}

/// IP público visto por um servidor STUN.
pub fn public_ip() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(1200))).ok()?;
    SERVERS.iter().find_map(|s| binding(&sock, s)).map(|a| *a.ip())
}

#[derive(Debug, Clone, Serialize)]
pub struct NatResult {
    pub local: Option<SocketAddr>,
    pub public: Option<SocketAddrV4>,
    /// Mesma porta pública para dois destinos diferentes.
    pub endpoint_independent: Option<bool>,
    /// O roteador manteve a porta de origem.
    pub port_preserved: Option<bool>,
    pub finding: Finding,
}

pub fn nat_test() -> NatResult {
    let sock = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => {
            return NatResult {
                local: None,
                public: None,
                endpoint_independent: None,
                port_preserved: None,
                finding: Finding::new(Level::NoData, "Teste de NAT indisponível", e.to_string()),
            }
        }
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(1200)));
    let local = sock.local_addr().ok();
    let found: Vec<SocketAddrV4> = SERVERS.iter().filter_map(|s| binding(&sock, s)).take(2).collect();
    let public = found.first().copied();
    let independent = (found.len() == 2).then(|| found[0] == found[1]);
    let preserved = public.zip(local).map(|(p, l)| p.port() == l.port());
    let finding = match independent {
        None if public.is_none() => Finding::new(
            Level::Warning,
            "STUN sem resposta",
            "UDP para servidores STUN não voltou: firewall bloqueando UDP de saída?",
        )
        .with_action("Libere UDP de saída (3478, 19302) e as portas SIP/RTP do provedor."),
        None => Finding::new(Level::NoData, "Tipo de NAT inconclusivo", "Só um servidor STUN respondeu."),
        Some(true) => Finding::new(
            Level::Ok,
            "NAT cone (bom para VoIP)",
            "O roteador mantém a mesma porta pública para destinos diferentes.",
        ),
        Some(false) => Finding::new(
            Level::Warning,
            "NAT simétrico",
            "Cada destino recebe uma porta pública diferente; o áudio pode ficar mudo em um dos lados.",
        )
        .with_action(
            "Use keep-alive/rport no ramal e, se possível, PABX ou SBC na nuvem; evite depender de STUN.",
        ),
    };
    NatResult { local, public, endpoint_independent: independent, port_preserved: preserved, finding }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xor_mapped_address() {
        let txid = [7u8; 12];
        let mut r = vec![0x01, 0x01, 0, 12];
        r.extend_from_slice(&MAGIC.to_be_bytes());
        r.extend_from_slice(&txid);
        // XOR-MAPPED-ADDRESS 203.0.113.5:40000
        let m = MAGIC.to_be_bytes();
        let ip = [203 ^ m[0], m[1], 113 ^ m[2], 5 ^ m[3]];
        let port = (40000u16 ^ (MAGIC >> 16) as u16).to_be_bytes();
        r.extend_from_slice(&[0x00, 0x20, 0, 8, 0, 1, port[0], port[1], ip[0], ip[1], ip[2], ip[3]]);
        assert_eq!(parse(&r, &txid), Some("203.0.113.5:40000".parse().unwrap()));
    }
}
