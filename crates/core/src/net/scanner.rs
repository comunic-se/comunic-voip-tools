//! Scanner de rede focado em VoIP (substitui o Advanced IP Scanner).
//!
//! 1. Descoberta em paralelo: ICMP + SIP OPTIONS na 5060 (o envio UDP também força o ARP,
//!    achando quem bloqueia ping).
//! 2. Tabela ARP → MAC → fabricante (destaca telefonia IP: Yeastar, Yealink, Grandstream, Intelbras…).
//! 3. Em quem respondeu: nome, portas e serviços, título da página web (costuma trazer o modelo).

use crate::{tr, trf};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use super::adapters::{self, first_v4};
use super::icmp::{echo, Options};
use super::{arp, oui, sip};
use crate::Cancel;

/// Portas verificadas e o serviço típico.
pub const PORTS: &[(u16, &str)] = &[
    (21, "FTP"),
    (22, "SSH"),
    (23, "Telnet"),
    (53, "DNS"),
    (80, "Web"),
    (139, "NetBIOS"),
    (443, "Web HTTPS"),
    (445, "Compartilhamento"),
    (554, "Câmera RTSP"),
    (3389, "Área de trabalho remota"),
    (5000, "Web/NAS"),
    (5060, "SIP"),
    (5061, "SIP TLS"),
    (8000, "Web"),
    (8080, "Web"),
    (8088, "Web (Yeastar)"),
    (8443, "Web HTTPS"),
    (9100, "Impressora"),
];
const WEB_PORTS: &[u16] = &[80, 8080, 8088, 8000, 5000, 443, 8443];
const MAX_HOSTS: usize = 4096;

/// IP → (tempo do ping, User-Agent SIP) de quem respondeu na descoberta.
type Alive = Arc<Mutex<HashMap<Ipv4Addr, (Option<f64>, Option<String>)>>>;

#[derive(Debug, Clone, Serialize)]
pub struct OpenPort {
    pub port: u16,
    pub service: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Host {
    pub ip: Ipv4Addr,
    pub mac: Option<String>,
    pub vendor: Option<String>,
    pub hostname: Option<String>,
    /// "Telefone IP / VoIP", "PABX", "Roteador / gateway", "Impressora", "Computador"…
    pub kind: &'static str,
    pub voip: bool,
    pub is_self: bool,
    pub is_gateway: bool,
    pub sip_agent: Option<String>,
    pub web_title: Option<String>,
    /// Porta para abrir a interface web (se houver).
    pub web_url: Option<String>,
    pub ports: Vec<OpenPort>,
    pub rtt_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum ScanEvent {
    Started { range: String, total: usize },
    Progress { phase: &'static str, done: usize, total: usize },
    Host(Host),
    Finished { found: usize, seconds: f64 },
    Failed { message: String },
}

/// Faixa da rede da placa principal (no máximo /22, para não varrer redes enormes por engano).
pub fn default_range() -> Option<String> {
    let a = adapters::default_adapter()?;
    let (ip, p) = first_v4(&a)?;
    let p = p.max(22);
    let mask = u32::MAX << (32 - p as u32);
    Some(format!("{}/{p}", Ipv4Addr::from(u32::from(ip) & mask)))
}

/// Aceita CIDR (192.168.0.0/24), faixa (192.168.0.10-50 ou 10.0.0.1-10.0.0.99) ou um IP.
pub fn expand(range: &str) -> Result<Vec<Ipv4Addr>, String> {
    let r = range.trim();
    let err = || {
        trf!(
            "Faixa inválida: \"{r}\". Use 192.168.0.0/24, 192.168.0.10-50 ou um IP.",
            "Invalid range: \"{r}\". Use 192.168.0.0/24, 192.168.0.10-50 or a single IP.",
            "网段无效：“{r}”。请使用 192.168.0.0/24、192.168.0.10-50 或单个 IP。"
        )
    };
    let ips: Vec<Ipv4Addr> = if let Some((ip, p)) = r.split_once('/') {
        let ip: Ipv4Addr = ip.trim().parse().map_err(|_| err())?;
        let p: u32 = p.trim().parse().map_err(|_| err())?;
        if !(16..=32).contains(&p) {
            return Err(tr!(
                "Use um prefixo entre /16 e /32.",
                "Use a prefix between /16 and /32.",
                "请使用 /16 到 /32 之间的前缀。"
            )
            .into());
        }
        let mask = if p == 0 { 0 } else { u32::MAX << (32 - p) };
        let net = u32::from(ip) & mask;
        let size = 1u64 << (32 - p);
        if size > MAX_HOSTS as u64 + 2 {
            return Err(trf!(
                "Faixa grande demais ({size} endereços). O máximo é {MAX_HOSTS}.",
                "Range too large ({size} addresses). The maximum is {MAX_HOSTS}.",
                "网段过大（{size} 个地址）。最多为 {MAX_HOSTS}。"
            ));
        }
        let (first, last) =
            if p >= 31 { (net, net + size as u32 - 1) } else { (net + 1, net + size as u32 - 2) };
        (first..=last).map(Ipv4Addr::from).collect()
    } else if let Some((a, b)) = r.split_once('-') {
        let a: Ipv4Addr = a.trim().parse().map_err(|_| err())?;
        let b: Ipv4Addr = match b.trim().parse::<u8>() {
            Ok(last) => {
                let o = a.octets();
                Ipv4Addr::new(o[0], o[1], o[2], last)
            }
            Err(_) => b.trim().parse().map_err(|_| err())?,
        };
        let (x, y) = (u32::from(a), u32::from(b));
        if y < x || (y - x) as usize >= MAX_HOSTS {
            return Err(err());
        }
        (x..=y).map(Ipv4Addr::from).collect()
    } else {
        vec![r.parse().map_err(|_| err())?]
    };
    Ok(ips)
}

/// Varre a faixa avisando cada dispositivo encontrado.
pub fn scan(range: &str, cancel: &Cancel, on: impl FnMut(ScanEvent) + Send) {
    let on = Arc::new(Mutex::new(on));
    let emit = |e: ScanEvent| (on.lock().unwrap_or_else(std::sync::PoisonError::into_inner))(e);
    let t0 = Instant::now();
    let ips = match expand(range) {
        Ok(ips) => ips,
        Err(message) => return emit(ScanEvent::Failed { message }),
    };
    let total = ips.len();
    emit(ScanEvent::Started { range: range.trim().to_string(), total });

    // 1. Descoberta
    let alive: Alive = Arc::default();
    let done = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..total.min(96) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= total || cancel.is_cancelled() {
                    break;
                }
                let ip = ips[i];
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(sip::options_udp(IpAddr::V4(ip), 5060, Duration::from_millis(700)));
                });
                let rtt =
                    echo(ip, Options { timeout: Duration::from_millis(700), ..Default::default() }).rtt_ms();
                let sip = rx.recv_timeout(Duration::from_millis(900)).ok().flatten();
                if rtt.is_some() || sip.is_some() {
                    alive
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(ip, (rtt, sip.and_then(|r| r.agent)));
                }
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d % 8 == 0 || d == total {
                    emit(ScanEvent::Progress {
                        phase: tr!("Procurando dispositivos", "Looking for devices", "正在查找设备"),
                        done: d,
                        total,
                    });
                }
            });
        }
    });
    if cancel.is_cancelled() {
        return emit(ScanEvent::Finished { found: 0, seconds: t0.elapsed().as_secs_f64() });
    }

    // 2. ARP: inclui quem não responde a ping nem a SIP
    let in_range: BTreeSet<Ipv4Addr> = ips.iter().copied().collect();
    let arp = arp::table();
    {
        let mut a = alive.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for ip in arp.keys().filter(|ip| in_range.contains(ip)) {
            a.entry(*ip).or_insert((None, None));
        }
    }
    let me = adapters::default_adapter();
    let my_ip = me.as_ref().and_then(first_v4).map(|(i, _)| i);
    let gw = me.as_ref().and_then(|a| a.gateway);
    if let Some(ip) = my_ip.filter(|ip| in_range.contains(ip)) {
        alive
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(ip)
            .or_insert((Some(0.0), None));
    }

    // 3. Detalhes de cada dispositivo
    let found: Vec<(Ipv4Addr, Option<f64>, Option<String>)> = alive
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|(ip, (r, a))| (*ip, *r, a.clone()))
        .collect();
    let n = found.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..n.min(24) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n || cancel.is_cancelled() {
                    break;
                }
                let (ip, rtt, agent) = found[i].clone();
                let is_self = Some(ip) == my_ip;
                let mac =
                    if is_self { me.as_ref().and_then(|a| a.mac.clone()) } else { arp.get(&ip).cloned() };
                let host = describe(ip, rtt, agent, mac, is_self, Some(ip) == gw);
                emit(ScanEvent::Host(host));
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                emit(ScanEvent::Progress {
                    phase: tr!("Identificando dispositivos", "Identifying devices", "正在识别设备"),
                    done: d,
                    total: n,
                });
            });
        }
    });
    emit(ScanEvent::Finished { found: n, seconds: t0.elapsed().as_secs_f64() });
}

fn describe(
    ip: Ipv4Addr,
    rtt: Option<f64>,
    sip_agent: Option<String>,
    mac: Option<String>,
    is_self: bool,
    is_gateway: bool,
) -> Host {
    let vendor = mac.as_deref().and_then(oui::vendor);
    let hostname = reverse_dns(ip);
    let ports: Vec<OpenPort> = std::thread::scope(|s| {
        let hs: Vec<_> = PORTS
            .iter()
            .map(|&(port, service)| {
                s.spawn(move || {
                    TcpStream::connect_timeout(
                        &SocketAddr::new(IpAddr::V4(ip), port),
                        Duration::from_millis(450),
                    )
                    .ok()
                    .map(|_| OpenPort { port, service })
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    });
    let web_port = WEB_PORTS.iter().find(|p| ports.iter().any(|o| o.port == **p)).copied();
    let web_title = web_port.and_then(|p| http_title(ip, p));
    let web_url = web_port.map(|p| {
        let scheme = if p == 443 || p == 8443 { "https" } else { "http" };
        if p == 80 || p == 443 {
            format!("{scheme}://{ip}/")
        } else {
            format!("{scheme}://{ip}:{p}/")
        }
    });
    let text = format!(
        "{} {} {}",
        vendor.as_deref().unwrap_or(""),
        sip_agent.as_deref().unwrap_or(""),
        web_title.as_deref().unwrap_or("")
    )
    .to_lowercase();
    let pbx = [
        "yeastar", "pbx", "pabx", "asterisk", "freepbx", "issabel", "3cx", "s-series", "p-series", "elastix",
    ]
    .iter()
    .any(|k| text.contains(k));
    let voip = sip_agent.is_some() || vendor.as_deref().is_some_and(oui::is_voip_vendor) || pbx;
    let has = |p: u16| ports.iter().any(|o| o.port == p);
    let kind = if is_self {
        tr!("Este computador", "This computer", "本机")
    } else if pbx {
        "PABX"
    } else if voip {
        tr!("Telefone IP / VoIP", "IP phone / VoIP", "IP 电话 / VoIP")
    } else if is_gateway {
        tr!("Roteador / gateway", "Router / gateway", "路由器 / 网关")
    } else if has(9100) {
        tr!("Impressora", "Printer", "打印机")
    } else if has(554) {
        tr!("Câmera", "Camera", "摄像头")
    } else if has(3389) || has(445) {
        tr!("Computador", "Computer", "电脑")
    } else {
        tr!("Dispositivo", "Device", "设备")
    };
    Host {
        ip,
        mac,
        vendor,
        hostname,
        kind,
        voip,
        is_self,
        is_gateway,
        sip_agent,
        web_title,
        web_url,
        ports,
        rtt_ms: rtt,
    }
}

fn reverse_dns(ip: Ipv4Addr) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(dns_lookup::lookup_addr(&IpAddr::V4(ip)).ok());
    });
    rx.recv_timeout(Duration::from_millis(1500)).ok().flatten().filter(|n| *n != ip.to_string())
}

/// Título da página web do dispositivo (telefones e PABX costumam mostrar o modelo).
pub fn http_title(ip: Ipv4Addr, port: u16) -> Option<String> {
    let body = if port == 443 || port == 8443 {
        let c = reqwest::blocking::Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_millis(2500))
            .build()
            .ok()?;
        c.get(format!("https://{ip}:{port}/")).send().ok()?.text().ok()?
    } else {
        let mut s =
            TcpStream::connect_timeout(&SocketAddr::new(IpAddr::V4(ip), port), Duration::from_millis(800))
                .ok()?;
        s.set_read_timeout(Some(Duration::from_millis(1500))).ok()?;
        write!(
            s,
            "GET / HTTP/1.0\r\nHost: {ip}\r\nUser-Agent: {}\r\nConnection: close\r\n\r\n",
            sip::USER_AGENT
        )
        .ok()?;
        let mut buf = Vec::new();
        let _ = s.take(64 * 1024).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).to_string()
    };
    extract_title(&body)
}

fn extract_title(html: &str) -> Option<String> {
    let lower = html.to_lowercase();
    let start = lower.find("<title")?;
    let open_end = lower[start..].find('>')? + start + 1;
    let close = lower[open_end..].find("</title>")? + open_end;
    let t = html[open_end..close].split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.replace("&amp;", "&").replace("&nbsp;", " ").replace("&#39;", "'").replace("&quot;", "\"");
    (!t.is_empty()).then(|| t.chars().take(80).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_ranges() {
        assert_eq!(expand("192.168.0.0/24").unwrap().len(), 254);
        assert_eq!(expand("192.168.0.10-20").unwrap().len(), 11);
        assert_eq!(expand("10.0.0.5").unwrap(), vec![Ipv4Addr::new(10, 0, 0, 5)]);
        assert!(expand("10.0.0.0/8").is_err());
        assert!(expand("banana").is_err());
    }

    #[test]
    fn extracts_titles() {
        assert_eq!(extract_title("<html><TITLE>\n Yealink T46U </TITLE>").as_deref(), Some("Yealink T46U"));
        assert_eq!(extract_title("<p>sem título</p>"), None);
    }
}
