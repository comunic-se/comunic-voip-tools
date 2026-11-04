//! DNS: consulta direta a um servidor (A, AAAA, CNAME, SRV, NAPTR), registros SIP do domínio
//! (NAPTR → SRV → A, como um telefone faz) e comparação de tempo entre servidores.

use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use super::adapters;
use super::util::br;
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RType {
    A,
    Aaaa,
    Cname,
    Srv,
    Naptr,
}

impl RType {
    fn code(self) -> u16 {
        match self {
            RType::A => 1,
            RType::Cname => 5,
            RType::Aaaa => 28,
            RType::Srv => 33,
            RType::Naptr => 35,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Record {
    A {
        name: String,
        ttl: u32,
        ip: Ipv4Addr,
    },
    Aaaa {
        name: String,
        ttl: u32,
        ip: Ipv6Addr,
    },
    Cname {
        name: String,
        ttl: u32,
        target: String,
    },
    Srv {
        name: String,
        ttl: u32,
        priority: u16,
        weight: u16,
        port: u16,
        target: String,
    },
    Naptr {
        name: String,
        ttl: u32,
        order: u16,
        preference: u16,
        flags: String,
        service: String,
        replacement: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Answer {
    pub server: IpAddr,
    pub rcode: u8,
    /// "OK", "Nome não existe", "Falha no servidor"…
    pub status: &'static str,
    pub rtt_ms: f64,
    pub truncated: bool,
    pub records: Vec<Record>,
}

fn rcode_label(r: u8) -> &'static str {
    match r {
        0 => "OK",
        1 => "Consulta inválida",
        2 => "Falha no servidor",
        3 => "Nome não existe",
        4 => "Não implementado",
        5 => "Recusado",
        _ => "Erro",
    }
}

fn encode_name(name: &str, out: &mut Vec<u8>) -> Result<(), String> {
    for label in name.trim().trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("Nome inválido: \"{name}\"."));
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    Ok(())
}

/// Lê um nome (com ponteiros de compressão). Devolve o nome e a posição depois dele.
fn read_name(msg: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    for _ in 0..128 {
        let len = *msg.get(pos)? as usize;
        if len == 0 {
            pos += 1;
            break;
        }
        if len & 0xC0 == 0xC0 {
            let ptr = ((len & 0x3F) << 8) | *msg.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ptr;
            continue;
        }
        labels.push(String::from_utf8_lossy(msg.get(pos + 1..pos + 1 + len)?).to_string());
        pos += 1 + len;
    }
    Some((labels.join("."), end.unwrap_or(pos)))
}

fn u16_at(m: &[u8], p: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*m.get(p)?, *m.get(p + 1)?]))
}

fn char_string(m: &[u8], p: usize) -> Option<(String, usize)> {
    let len = *m.get(p)? as usize;
    Some((String::from_utf8_lossy(m.get(p + 1..p + 1 + len)?).to_string(), p + 1 + len))
}

fn parse(msg: &[u8], id: u16) -> Option<(u8, bool, Vec<Record>)> {
    if u16_at(msg, 0)? != id {
        return None;
    }
    let flags = u16_at(msg, 2)?;
    let (qd, an) = (u16_at(msg, 4)?, u16_at(msg, 6)?);
    let mut pos = 12;
    for _ in 0..qd {
        pos = read_name(msg, pos)?.1 + 4;
    }
    let mut records = Vec::new();
    for _ in 0..an {
        let (name, p) = read_name(msg, pos)?;
        let t = u16_at(msg, p)?;
        let ttl = u32::from_be_bytes(msg.get(p + 4..p + 8)?.try_into().ok()?);
        let len = u16_at(msg, p + 8)? as usize;
        let d = p + 10;
        let rdata = msg.get(d..d + len)?;
        match t {
            1 if len == 4 => records.push(Record::A {
                name,
                ttl,
                ip: Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]),
            }),
            28 if len == 16 => {
                let b: [u8; 16] = rdata.try_into().ok()?;
                records.push(Record::Aaaa { name, ttl, ip: Ipv6Addr::from(b) })
            }
            5 => records.push(Record::Cname { name, ttl, target: read_name(msg, d)?.0 }),
            33 => records.push(Record::Srv {
                name,
                ttl,
                priority: u16_at(msg, d)?,
                weight: u16_at(msg, d + 2)?,
                port: u16_at(msg, d + 4)?,
                target: read_name(msg, d + 6)?.0,
            }),
            35 => {
                let (flags, q) = char_string(msg, d + 4)?;
                let (service, q) = char_string(msg, q)?;
                let (_regexp, q) = char_string(msg, q)?;
                records.push(Record::Naptr {
                    name,
                    ttl,
                    order: u16_at(msg, d)?,
                    preference: u16_at(msg, d + 2)?,
                    flags,
                    service,
                    replacement: read_name(msg, q)?.0,
                })
            }
            _ => {}
        }
        pos = d + len;
    }
    Some(((flags & 0x0F) as u8, flags & 0x0200 != 0, records))
}

/// Consulta direta ao servidor `server` (UDP/53), com uma retransmissão.
pub fn query(server: IpAddr, name: &str, t: RType, timeout: Duration) -> Result<Answer, String> {
    let id = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos()
        & 0xFFFF) as u16;
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD, 1 pergunta
    encode_name(name, &mut q)?;
    q.extend_from_slice(&t.code().to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes());
    let sock =
        UdpSocket::bind(if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?;
    sock.connect(SocketAddr::new(server, 53)).map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    let mut buf = [0u8; 4096];
    for _ in 0..2 {
        sock.send(&q).map_err(|e| e.to_string())?;
        let _ = sock.set_read_timeout(Some(timeout / 2));
        if let Ok(n) = sock.recv(&mut buf) {
            if let Some((rcode, truncated, records)) = parse(&buf[..n], id) {
                return Ok(Answer {
                    server,
                    rcode,
                    status: rcode_label(rcode),
                    rtt_ms: t0.elapsed().as_secs_f64() * 1000.0,
                    truncated,
                    records,
                });
            }
        }
    }
    Err("sem resposta".into())
}

/// Servidores DNS da placa principal (os que o computador usa de fato).
pub fn system_servers() -> Vec<IpAddr> {
    adapters::default_adapter()
        .map(|a| a.dns.iter().filter_map(|d| d.parse().ok()).collect())
        .unwrap_or_default()
}

fn default_server() -> IpAddr {
    system_servers().into_iter().next().unwrap_or(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)))
}

/// O servidor diz "não existe" até para um nome que certamente existe? Então está interceptado.
fn intercepted(server: IpAddr) -> bool {
    ["google.com", "cloudflare.com"]
        .iter()
        .all(|n| query(server, n, RType::A, Duration::from_secs(2)).is_ok_and(|a| a.rcode == 3))
}

fn intercept_finding(server: IpAddr) -> Finding {
    Finding::new(
        Level::Critical,
        "DNS interceptado",
        format!("{server} responde \"não existe\" até para google.com: um firewall, proxy ou o provedor está bloqueando as consultas DNS."),
    )
    .with_action("Verifique filtro de DNS no firewall/roteador ou proxy; o domínio SIP não pôde ser avaliado.")
}

// ───────────────────────────────────────── registros SIP

#[derive(Debug, Clone, Serialize)]
pub struct SrvSet {
    /// "_sip._udp", "_sip._tcp", "_sips._tcp"
    pub service: String,
    pub transport: &'static str,
    pub records: Vec<Record>,
    /// Alvo → IPs resolvidos.
    pub targets: Vec<(String, Vec<Ipv4Addr>)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SipDns {
    pub domain: String,
    pub server: IpAddr,
    pub a: Vec<Ipv4Addr>,
    pub cname: Option<String>,
    pub naptr: Vec<Record>,
    pub srv: Vec<SrvSet>,
    pub findings: Vec<Finding>,
}

fn a_records(server: IpAddr, name: &str) -> (Vec<Ipv4Addr>, Option<String>) {
    let Ok(ans) = query(server, name, RType::A, Duration::from_secs(3)) else { return (vec![], None) };
    let ips = ans
        .records
        .iter()
        .filter_map(|r| if let Record::A { ip, .. } = r { Some(*ip) } else { None })
        .collect();
    let cname = ans.records.iter().find_map(|r| {
        if let Record::Cname { target, .. } = r {
            Some(target.clone())
        } else {
            None
        }
    });
    (ips, cname)
}

/// O que um telefone vê ao procurar o domínio SIP: NAPTR, SRV de UDP/TCP/TLS e A.
pub fn sip_lookup(domain: &str, server: Option<IpAddr>) -> Result<SipDns, String> {
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    if domain.is_empty() {
        return Err("Informe o domínio.".into());
    }
    let server = server.unwrap_or_else(default_server);
    let to = Duration::from_secs(3);
    let empty = |findings| SipDns {
        domain: domain.clone(),
        server,
        a: vec![],
        cname: None,
        naptr: vec![],
        srv: vec![],
        findings,
    };
    // Primeiro: o servidor responde? Sem isso, "não resolve" seria um diagnóstico falso.
    let probe = match query(server, &domain, RType::A, to) {
        Ok(p) => p,
        Err(_) => {
            return Ok(empty(vec![Finding::new(
                Level::Critical,
                format!("O servidor DNS {server} não respondeu"),
                "Não dá para concluir nada sobre o domínio sem resposta do DNS.",
            )
            .with_action(
                "Teste outro servidor no campo ao lado (ex.: 1.1.1.1) e confira se o firewall libera UDP 53.",
            )]))
        }
    };
    if probe.rcode == 3 && intercepted(server) {
        return Ok(empty(vec![intercept_finding(server)]));
    }
    if probe.rcode == 3 {
        return Ok(empty(vec![Finding::new(
            Level::Critical,
            format!("{domain} não existe"),
            format!("O servidor {server} respondeu que o nome não existe (NXDOMAIN)."),
        )
        .with_action("Confira a grafia do domínio SIP configurado no telefone/PABX.")]));
    }
    let a: Vec<Ipv4Addr> = probe
        .records
        .iter()
        .filter_map(|r| if let Record::A { ip, .. } = r { Some(*ip) } else { None })
        .collect();
    let cname = probe.records.iter().find_map(|r| {
        if let Record::Cname { target, .. } = r {
            Some(target.clone())
        } else {
            None
        }
    });
    let naptr = query(server, &domain, RType::Naptr, to).map(|a| a.records).unwrap_or_default();
    let services = [("_sip._udp", "UDP"), ("_sip._tcp", "TCP"), ("_sips._tcp", "TLS")];
    let srv: Vec<SrvSet> = std::thread::scope(|s| {
        let hs: Vec<_> = services
            .iter()
            .map(|(svc, tr)| {
                let name = format!("{svc}.{domain}");
                s.spawn(move || {
                    let records: Vec<Record> = query(server, &name, RType::Srv, to)
                        .map(|a| a.records.into_iter().filter(|r| matches!(r, Record::Srv { .. })).collect())
                        .unwrap_or_default();
                    let targets = records
                        .iter()
                        .filter_map(|r| {
                            if let Record::Srv { target, .. } = r {
                                Some(target.clone())
                            } else {
                                None
                            }
                        })
                        .map(|t| {
                            let ips = a_records(server, &t).0;
                            (t, ips)
                        })
                        .collect();
                    SrvSet { service: svc.to_string(), transport: tr, records, targets }
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let mut findings = Vec::new();
    let has_srv = srv.iter().any(|s| !s.records.is_empty());
    if a.is_empty() && !has_srv {
        findings.push(
            Finding::new(
                Level::Critical,
                format!("{domain} não tem endereço"),
                "O nome existe, mas não tem registro A nem SRV: o telefone não encontra o servidor.",
            )
            .with_action("Confira o nome digitado e a zona DNS do domínio."),
        );
    }
    for s in &srv {
        for (t, ips) in &s.targets {
            if ips.is_empty() {
                findings.push(
                    Finding::new(
                        Level::Critical,
                        format!("SRV {} aponta para {t}, que não resolve", s.service),
                        "Telefones que usam SRV não vão registrar.",
                    )
                    .with_action("Crie o registro A do alvo ou corrija o SRV."),
                );
            }
        }
    }
    if !has_srv && !a.is_empty() {
        findings.push(Finding::new(
            Level::Ok,
            "Sem registros SRV (só A)",
            "Os telefones vão direto ao IP na porta configurada (normalmente 5060). É o comum em PABX com IP fixo.",
        ));
    }
    if has_srv && findings.iter().all(|f| f.level == Level::Ok) {
        findings.push(Finding::new(
            Level::Ok,
            "Registros SIP corretos",
            "Os SRV existem e os alvos resolvem.",
        ));
    }
    Ok(SipDns { domain, server, a, cname, naptr, srv, findings })
}

// ───────────────────────────────────────── comparação de servidores

#[derive(Debug, Clone, Serialize)]
pub struct ServerTiming {
    pub server: IpAddr,
    pub label: String,
    pub system: bool,
    /// Mediana de 3 consultas.
    pub rtt_ms: Option<f64>,
    pub status: &'static str,
    pub answer: Vec<Ipv4Addr>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DnsCompare {
    pub name: String,
    pub servers: Vec<ServerTiming>,
    pub findings: Vec<Finding>,
}

const PUBLIC: &[(&str, [u8; 4])] = &[
    ("Cloudflare", [1, 1, 1, 1]),
    ("Google", [8, 8, 8, 8]),
    ("Quad9", [9, 9, 9, 9]),
    ("OpenDNS", [208, 67, 222, 222]),
];

pub fn compare(name: &str) -> DnsCompare {
    let name = name.trim().trim_end_matches('.').to_lowercase();
    let system = system_servers();
    let mut list: Vec<(IpAddr, String, bool)> =
        system.iter().map(|ip| (*ip, "DNS do computador".to_string(), true)).collect();
    for (label, o) in PUBLIC {
        let ip = IpAddr::V4(Ipv4Addr::from(*o));
        if !list.iter().any(|(i, ..)| *i == ip) {
            list.push((ip, label.to_string(), false));
        }
    }
    let servers: Vec<ServerTiming> = std::thread::scope(|s| {
        let hs: Vec<_> = list
            .iter()
            .map(|(ip, label, sys)| {
                let name = &name;
                s.spawn(move || {
                    let mut times = Vec::new();
                    let mut last: Option<Answer> = None;
                    for _ in 0..3 {
                        if let Ok(a) = query(*ip, name, RType::A, Duration::from_secs(2)) {
                            times.push(a.rtt_ms);
                            last = Some(a);
                        }
                    }
                    times.sort_by(|a, b| a.total_cmp(b));
                    ServerTiming {
                        server: *ip,
                        label: label.clone(),
                        system: *sys,
                        rtt_ms: times.get(times.len() / 2).copied(),
                        status: last.as_ref().map_or("Sem resposta", |a| a.status),
                        answer: last
                            .map(|a| {
                                a.records
                                    .into_iter()
                                    .filter_map(
                                        |r| if let Record::A { ip, .. } = r { Some(ip) } else { None },
                                    )
                                    .collect()
                            })
                            .unwrap_or_default(),
                    }
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let mut findings = Vec::new();
    let best_public = servers.iter().filter(|s| !s.system).filter_map(|s| s.rtt_ms).fold(f64::MAX, f64::min);
    for s in servers.iter().filter(|s| s.system) {
        match s.rtt_ms {
            None => findings.push(
                Finding::new(
                    Level::Critical,
                    format!("O DNS do computador ({}) não respondeu", s.server),
                    "Nomes não resolvem: o telefone não acha o servidor SIP.",
                )
                .with_action("Troque o DNS no roteador/DHCP por 1.1.1.1 ou 8.8.8.8."),
            ),
            Some(t) if t > 150.0 && best_public < t / 2.0 => findings.push(
                Finding::new(
                    Level::Warning,
                    format!("DNS do computador lento ({} ms)", br(t, 0)),
                    format!("Um DNS público respondeu em {} ms.", br(best_public, 0)),
                )
                .with_action("Troque o DNS no roteador/DHCP pelo mais rápido da tabela."),
            ),
            _ => {}
        }
    }
    let answered: Vec<&ServerTiming> = servers.iter().filter(|s| !s.answer.is_empty()).collect();
    if answered.len() > 1 {
        let mut a0 = answered[0].answer.clone();
        a0.sort();
        let differs = answered.iter().any(|s| {
            let mut a = s.answer.clone();
            a.sort();
            a != a0
        });
        if differs {
            findings.push(Finding::new(
                Level::Warning,
                "Servidores respondem IPs diferentes",
                "Pode ser normal (CDN/GeoDNS), mas também DNS desatualizado ou bloqueio no DNS do provedor.",
            ));
        }
    }
    if servers.iter().all(|s| s.status == "Nome não existe") {
        match servers.first() {
            Some(s) if intercepted(s.server) => findings.push(intercept_finding(s.server)),
            _ => findings.push(Finding::new(
                Level::Critical,
                format!("{name} não existe"),
                "Nenhum servidor conhece este nome.",
            )),
        }
    }
    if findings.is_empty() {
        findings.push(Finding::new(
            Level::Ok,
            "DNS respondendo bem",
            "Todos os servidores responderam o mesmo endereço.",
        ));
    }
    DnsCompare { name, servers, findings }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compressed_srv_answer() {
        // Resposta montada à mão: _sip._udp.ex.com SRV 10 60 5060 pbx.ex.com
        let mut m = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        encode_name("_sip._udp.ex.com", &mut m).unwrap();
        m.extend_from_slice(&[0, 33, 0, 1]);
        m.extend_from_slice(&[0xC0, 12, 0, 33, 0, 1, 0, 0, 0x0E, 0x10]);
        let mut rdata = vec![0, 10, 0, 60, 0x13, 0xC4, 3];
        rdata.extend_from_slice(b"pbx");
        rdata.extend_from_slice(&[0xC0, 22]); // "ex.com" dentro da pergunta
        m.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        m.extend_from_slice(&rdata);
        let (rcode, _, recs) = parse(&m, 0x1234).unwrap();
        assert_eq!(rcode, 0);
        match &recs[0] {
            Record::Srv { priority, port, target, name, .. } => {
                assert_eq!((*priority, *port), (10, 5060));
                assert_eq!(target, "pbx.ex.com");
                assert_eq!(name, "_sip._udp.ex.com");
            }
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn rejects_bad_names() {
        let mut v = Vec::new();
        assert!(encode_name("a..b", &mut v).is_err());
    }
}
