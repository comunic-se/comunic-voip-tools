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

pub(crate) fn binding(sock: &UdpSocket, server: &str) -> Option<SocketAddrV4> {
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

// ───────────────────────────────────────── tempo da sessão UDP no NAT

/// Andamento do teste de sessão UDP.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum SessionEvent {
    /// Esperando `idle_s` em silêncio; faltam `left_s`.
    Waiting { idle_s: u64, left_s: u64, step: usize, steps: usize },
    /// Resultado de uma espera: `kept` = o mapeamento continuou o mesmo.
    Probe { idle_s: u64, kept: bool },
}

#[derive(Debug, Clone, Serialize)]
pub struct UdpSessionResult {
    pub local: Option<String>,
    pub public: Option<String>,
    /// O roteador mantém a mesma porta local na internet (o teste fica menos conclusivo).
    pub port_preserved: bool,
    /// Maior silêncio em que a sessão sobreviveu.
    pub kept_s: Option<u64>,
    /// Primeiro silêncio em que a sessão caiu.
    pub expired_s: Option<u64>,
    pub probes: Vec<(u64, bool)>,
    pub cancelled: bool,
    pub finding: Finding,
}

/// Mede por quanto tempo o roteador mantém uma "porta" UDP aberta sem tráfego: fica em silêncio
/// por 15 s, 30 s, 60 s… e pergunta de novo ao STUN se o IP:porta público continua o mesmo.
/// Se mudou, o roteador esqueceu a sessão — e o PABX deixaria de alcançar o ramal.
pub fn udp_session_test(
    max_s: u64,
    cancel: &crate::Cancel,
    mut on: impl FnMut(SessionEvent),
) -> UdpSessionResult {
    let steps: Vec<u64> =
        [15, 30, 60, 90, 120, 180, 300].into_iter().filter(|s| *s <= max_s.max(15)).collect();
    let mut r = UdpSessionResult {
        local: None,
        public: None,
        port_preserved: false,
        kept_s: None,
        expired_s: None,
        probes: vec![],
        cancelled: false,
        finding: Finding::new(
            Level::NoData,
            "Sessão UDP não medida",
            "Nenhum servidor STUN respondeu: saída UDP bloqueada ou sem internet.",
        )
        .with_action("Libere a saída UDP (ao menos 3478 e 19302) e repita."),
    };
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return r };
    let _ = sock.set_read_timeout(Some(Duration::from_secs(2)));
    let Some((server, first)) = SERVERS.iter().find_map(|s| binding(&sock, s).map(|m| (*s, m))) else {
        return r;
    };
    let local = sock.local_addr().ok();
    r.local = local.map(|l| l.to_string());
    r.public = Some(first.to_string());
    r.port_preserved = local.is_some_and(|l| l.port() == first.port());
    let mut current = first;
    for (i, &idle) in steps.iter().enumerate() {
        let end = std::time::Instant::now() + Duration::from_secs(idle);
        while std::time::Instant::now() < end {
            if cancel.is_cancelled() {
                r.cancelled = true;
                break;
            }
            let left = end.saturating_duration_since(std::time::Instant::now()).as_secs();
            on(SessionEvent::Waiting { idle_s: idle, left_s: left, step: i + 1, steps: steps.len() });
            std::thread::sleep(
                Duration::from_millis(500).min(end.saturating_duration_since(std::time::Instant::now())),
            );
        }
        if r.cancelled {
            break;
        }
        let Some(m) = binding(&sock, server) else { break };
        let kept = m == current;
        r.probes.push((idle, kept));
        on(SessionEvent::Probe { idle_s: idle, kept });
        if kept {
            r.kept_s = Some(idle);
        } else {
            r.expired_s = Some(idle);
            break;
        }
        current = m;
    }
    r.finding = match (r.kept_s, r.expired_s) {
        (_, Some(e)) => {
            let lo = r.kept_s.unwrap_or(0);
            let ka = (lo.max(15) / 2).clamp(10, 30);
            Finding::new(
                Level::Warning,
                format!("O roteador fecha a sessão UDP entre {lo} e {e} s"),
                format!("Depois de {e} s sem tráfego o IP:porta público mudou. Se o ramal ficar esse tempo calado, o PABX deixa de alcançá-lo: chamadas não chegam ou o áudio cai."),
            )
            .with_action(format!("Configure keep-alive NAT de {ka} s nos telefones (ou registro a cada {} s), ou aumente o timeout UDP do roteador.", lo.max(20)))
        }
        (Some(k), None) if r.cancelled => Finding::new(
            Level::Ok,
            format!("Sessão UDP mantida por pelo menos {k} s"),
            "Teste interrompido antes do fim.",
        ),
        (Some(k), None) => Finding::new(
            Level::Ok,
            format!("Sessão UDP mantida por {k} s ou mais"),
            "O roteador segura a porta aberta tempo suficiente para os keep-alives normais (15–30 s).",
        ),
        (None, None) if r.cancelled => {
            Finding::new(Level::NoData, "Teste interrompido", "Nenhuma espera foi concluída.")
        }
        (None, None) => r.finding.clone(),
    };
    if r.port_preserved && r.expired_s.is_none() && r.kept_s.is_some() {
        r.finding.detail.push_str(" Obs.: este roteador mantém a mesma porta na internet, então uma sessão que caiu e foi recriada pode não aparecer.");
    }
    r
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
