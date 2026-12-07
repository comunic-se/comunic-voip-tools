//! Testes com o Servidor Comunic (comunic-probe): eco RTP com qualidade por sentido, DSCP e NAT.
//!
//! O endereço do servidor padrão nunca aparece na tela, em logs ou relatórios: é "Servidor Comunic".
//! Para apontar para outro servidor (laboratório), use a variável `COMUNIC_PROBE_SERVER` (host[:porta]).

use crate::quality::{estimate, Codec, Measurement, VoiceQuality};
use crate::verdict::{worst, Finding, Level};
use crate::Cancel;
use comunic_probe::wire::{
    self, Cookie, EchoTrailer, ErrorCode, Msg, RtpHeader, COOKIE_LEN, DSCP_EF, RTP_HEADER_LEN,
};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_LABEL: &str = "Servidor Comunic";
const K: &[u8] = b"ComunicVT";
/// Endereço do servidor padrão (VPS da Magalu), ofuscado como no SIP ALG.
const D: &[u8] = &[114, 88, 90, 91, 87, 90, 77, 103, 103, 115, 65, 92, 66];

/// Servidor alvo: (IP, porta de controle, nome exibido).
#[derive(Debug, Clone)]
pub struct Target {
    pub ip: Ipv4Addr,
    pub control_port: u16,
    pub label: String,
}

fn default_server() -> Option<Ipv4Addr> {
    let s: String = D.iter().enumerate().map(|(i, c)| (c ^ K[i % K.len()]) as char).collect();
    s.parse().ok()
}

/// Servidor a usar: `explicit` (host[:porta]), senão `COMUNIC_PROBE_SERVER`, senão o padrão.
pub fn target(explicit: Option<&str>) -> Result<Target, String> {
    let env = std::env::var("COMUNIC_PROBE_SERVER").ok().filter(|s| !s.trim().is_empty());
    if let Some(spec) = explicit.map(str::to_string).or(env) {
        let spec = spec.trim();
        let (host, port) = match spec.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() => (h, p.parse().unwrap_or(wire::DEFAULT_CONTROL_PORT)),
            _ => (spec, wire::DEFAULT_CONTROL_PORT),
        };
        let ip = super::resolve_v4(host).ok_or_else(|| format!("não foi possível resolver \"{host}\""))?;
        return Ok(Target { ip, control_port: port, label: spec.to_string() });
    }
    default_server()
        .map(|ip| Target { ip, control_port: wire::DEFAULT_CONTROL_PORT, label: DEFAULT_LABEL.into() })
        .ok_or_else(|| {
            format!("{DEFAULT_LABEL} ainda não configurado nesta versão (use COMUNIC_PROBE_SERVER)")
        })
}

fn now_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

/// Resposta ao Hello.
#[derive(Debug, Clone)]
pub struct Hello {
    pub cookie: Cookie,
    pub seen: SocketAddrV4,
    pub alt_port: u16,
    pub rtp_port: u16,
    pub rtt_ms: f64,
}

/// Manda um pedido e espera a resposta (3 tentativas dentro de `timeout`).
fn ask(s: &UdpSocket, to: SocketAddr, m: &Msg, timeout: Duration) -> Option<(Msg, f64)> {
    let mut b = [0u8; 2048];
    for attempt in 1..=3u32 {
        let t0 = Instant::now();
        s.send_to(&m.encode(), to).ok()?;
        let end = t0 + timeout / 3;
        while Instant::now() < end {
            s.set_read_timeout(Some((end - Instant::now()).max(Duration::from_millis(5)))).ok()?;
            match s.recv_from(&mut b) {
                Ok((n, from)) if from == to => {
                    let Some(r) = Msg::decode(&b[..n]) else { continue };
                    if matches!(r, Msg::NatBack { .. }) {
                        continue;
                    }
                    return Some((r, t0.elapsed().as_secs_f64() * 1000.0));
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let _ = attempt;
    }
    None
}

pub fn hello(s: &UdpSocket, t: &Target, port: u16) -> Result<Hello, String> {
    let to = SocketAddr::V4(SocketAddrV4::new(t.ip, port));
    match ask(s, to, &Msg::Hello, Duration::from_secs(3)) {
        Some((Msg::Cookie { cookie, seen, alt_port, rtp_port, .. }, rtt_ms)) => {
            Ok(Hello { cookie, seen, alt_port, rtp_port, rtt_ms })
        }
        Some((Msg::Error(e), _)) => Err(e.label().into()),
        Some(_) => Err("resposta inesperada".into()),
        None => Err(format!("sem resposta na porta {port}/UDP")),
    }
}

fn unreachable(t: &Target, port: u16) -> Finding {
    Finding::new(
        Level::Critical,
        format!("{} sem resposta", if t.label == DEFAULT_LABEL { DEFAULT_LABEL } else { "Servidor de testes" }),
        format!("Nenhuma resposta na porta UDP {port}: saída UDP bloqueada no firewall, sem internet ou servidor fora do ar."),
    )
    .with_action(format!("Libere a saída UDP {port} (e a faixa de RTP) no firewall e repita o teste."))
}

// ---------------------------------------------------------------- eco RTP

/// Andamento do eco RTP.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct EchoProgress {
    pub sent: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Direction {
    pub loss_pct: f64,
    pub jitter_ms: f64,
    pub quality: VoiceQuality,
}

#[derive(Debug, Clone, Serialize)]
pub struct EchoResult {
    pub server: String,
    pub seconds: u64,
    pub sent: u32,
    /// Pacotes que chegaram ao servidor.
    pub server_received: u32,
    /// Ecos que voltaram.
    pub echoed: u32,
    pub rtt_avg_ms: Option<f64>,
    pub rtt_max_ms: Option<f64>,
    /// Computador → servidor (envio, upload).
    pub up: Option<Direction>,
    /// Servidor → computador (recebimento, download).
    pub down: Option<Direction>,
    pub reordered_up: u32,
    /// DSCP com que o computador marcou (None = sem marcação, ex.: Windows sem política de QoS).
    pub dscp_sent: Option<u8>,
    /// DSCP que chegou ao servidor (último pacote).
    pub dscp_at_server: Option<u8>,
    pub public: Option<String>,
    pub findings: Vec<Finding>,
    pub finding: Finding,
}

/// Marca o socket com DSCP EF. Devolve o DSCP marcado, ou None se o sistema não deixa.
fn mark_ef(s: &UdpSocket) -> Option<u8> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let tos: libc::c_int = (DSCP_EF as libc::c_int) << 2;
        // SAFETY: ponteiro para c_int válido durante a chamada.
        let r = unsafe {
            libc::setsockopt(
                s.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_TOS,
                (&tos as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        (r == 0).then_some(DSCP_EF)
    }
    #[cfg(not(unix))]
    {
        // No Windows o IP_TOS é ignorado; a marcação exige política de QoS (GPO) para o programa.
        let _ = s;
        None
    }
}

/// RFC 3550: jitter suavizado a partir dos tempos de trânsito (µs), na ordem de chegada.
fn jitter_ms(transits: &[i64]) -> f64 {
    let mut j = 0.0;
    for w in transits.windows(2) {
        let d = (w[1] - w[0]).abs() as f64;
        j += (d - j) / 16.0;
    }
    j / 1000.0
}

fn round(x: f64, d: i32) -> f64 {
    let p = 10f64.powi(d);
    (x * p).round() / p
}

/// Envia voz simulada (G.711, 20 ms, 50 pacotes/s) e mede os dois sentidos com o eco do servidor.
pub fn rtp_echo(
    t: &Target,
    seconds: u64,
    dscp: bool,
    cancel: &Cancel,
    mut on: impl FnMut(u32, u32),
) -> EchoResult {
    let seconds = seconds.clamp(3, 300);
    let mut r = EchoResult {
        server: t.label.clone(),
        seconds,
        sent: 0,
        server_received: 0,
        echoed: 0,
        rtt_avg_ms: None,
        rtt_max_ms: None,
        up: None,
        down: None,
        reordered_up: 0,
        dscp_sent: None,
        dscp_at_server: None,
        public: None,
        findings: vec![],
        finding: Finding::new(Level::NoData, "", ""),
    };
    let done = |mut r: EchoResult| {
        r.finding = r
            .findings
            .iter()
            .max_by_key(|f| f.level)
            .cloned()
            .unwrap_or_else(|| Finding::new(Level::NoData, "Sem resultado", ""));
        r
    };
    let Ok(s) = UdpSocket::bind("0.0.0.0:0") else {
        r.findings.push(Finding::new(Level::Critical, "Não foi possível abrir um socket UDP", ""));
        return done(r);
    };
    let h = match hello(&s, t, t.control_port) {
        Ok(h) => h,
        Err(_) => {
            r.findings.push(unreachable(t, t.control_port));
            return done(r);
        }
    };
    r.public = Some(h.seen.to_string());
    if dscp {
        r.dscp_sent = mark_ef(&s);
    }
    let to = SocketAddr::V4(SocketAddrV4::new(t.ip, h.rtp_port));
    let ssrc: u32 = (now_us() as u32) ^ std::process::id().rotate_left(16);
    let total = (seconds * 50) as u32;

    let rx = s.try_clone().expect("clone do socket");
    let stop_at = std::sync::Arc::new(std::sync::Mutex::new(None::<Instant>));
    let stop_rx = stop_at.clone();
    // recepção em paralelo: (seq, hora local de chegada, trailer)
    let receiver = std::thread::spawn(move || {
        let mut got: Vec<(u16, u64, EchoTrailer)> = Vec::with_capacity(total as usize);
        let mut b = [0u8; 2048];
        let _ = rx.set_read_timeout(Some(Duration::from_millis(100)));
        loop {
            if let Some(at) = *stop_rx.lock().unwrap_or_else(|e| e.into_inner()) {
                if Instant::now() >= at {
                    break;
                }
            }
            let Ok((n, from)) = rx.recv_from(&mut b) else { continue };
            if from != to || n < RTP_HEADER_LEN + COOKIE_LEN {
                continue;
            }
            let (Some(hd), Some(tr)) = (
                RtpHeader::parse(&b[..n]),
                EchoTrailer::read(&b[RTP_HEADER_LEN..RTP_HEADER_LEN + COOKIE_LEN]),
            ) else {
                continue;
            };
            if hd.ssrc == ssrc {
                got.push((hd.seq, now_us(), tr));
            }
        }
        got
    });

    let mut sent_at: Vec<u64> = Vec::with_capacity(total as usize);
    let mut pkt = [0xffu8; RTP_HEADER_LEN + 160]; // 0xFF = silêncio em µ-law
    pkt[RTP_HEADER_LEN..RTP_HEADER_LEN + COOKIE_LEN].copy_from_slice(&h.cookie);
    let t0 = Instant::now();
    for i in 0..total {
        if cancel.is_cancelled() {
            break;
        }
        let due = t0 + Duration::from_millis(20 * i as u64);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        RtpHeader { marker: i == 0, payload_type: 0, seq: i as u16, timestamp: i * 160, ssrc }
            .write(&mut pkt);
        sent_at.push(now_us());
        let _ = s.send_to(&pkt, to);
        r.sent += 1;
        if i % 50 == 49 {
            on(i + 1, total);
        }
    }
    // espera os últimos ecos
    *stop_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + Duration::from_millis(1500));
    let got = receiver.join().unwrap_or_default();

    // estatísticas do servidor (sentido de subida)
    let stats = match ask(&s, to, &Msg::StatsReq { cookie: h.cookie, ssrc }, Duration::from_secs(3)) {
        Some((Msg::Stats(st), _)) => Some(st),
        _ => None,
    };

    // dedup por seq (o eco pode vir duplicado)
    let mut by_seq: HashMap<u16, (u64, EchoTrailer)> = HashMap::new();
    let mut order: Vec<u16> = vec![];
    for (seq, at, tr) in &got {
        if by_seq.insert(*seq, (*at, *tr)).is_none() {
            order.push(*seq);
        }
    }
    r.echoed = by_seq.len() as u32;
    r.server_received =
        stats.map(|s| s.received).or_else(|| by_seq.values().map(|(_, tr)| tr.received).max()).unwrap_or(0);
    r.reordered_up = stats.map(|s| s.reordered).unwrap_or(0);
    r.dscp_at_server = stats.filter(|s| s.last_tos != 255).map(|s| s.last_tos >> 2);

    if r.server_received == 0 {
        r.findings.push(
            Finding::new(
                Level::Critical,
                "Voz não chegou ao servidor",
                format!("O servidor respondeu ao controle, mas nenhum pacote de voz chegou pela porta UDP {}: RTP bloqueado na saída.", h.rtp_port),
            )
            .with_action("Libere a saída UDP da faixa de RTP do PABX (ex.: 10000–20000) no firewall."),
        );
        return done(r);
    }

    // RTT e trânsitos por sentido, na ordem de chegada
    let mut rtts = vec![];
    let mut up_tr = vec![];
    let mut down_tr = vec![];
    let mut by_server_rx: Vec<(u64, i64)> = vec![];
    for seq in &order {
        let (at, tr) = by_seq[seq];
        let Some(sent) = sent_at.get(*seq as usize).copied() else { continue };
        rtts.push((at.saturating_sub(sent)) as f64 / 1000.0);
        by_server_rx.push((tr.rx_time_us, tr.rx_time_us as i64 - sent as i64));
        down_tr.push(at as i64 - tr.rx_time_us as i64);
    }
    by_server_rx.sort_by_key(|x| x.0);
    up_tr.extend(by_server_rx.iter().map(|x| x.1));
    if !rtts.is_empty() {
        r.rtt_avg_ms = Some(round(rtts.iter().sum::<f64>() / rtts.len() as f64, 1));
        r.rtt_max_ms = Some(round(rtts.iter().cloned().fold(0.0, f64::max), 1));
    }
    let rtt = r.rtt_avg_ms.unwrap_or(0.0);
    let up_loss = 100.0 * (r.sent.saturating_sub(r.server_received)) as f64 / r.sent.max(1) as f64;
    let down_loss =
        100.0 * (r.server_received.saturating_sub(r.echoed)) as f64 / r.server_received.max(1) as f64;
    let up_jitter = stats.map(|s| s.jitter_us as f64 / 1000.0).unwrap_or_else(|| jitter_ms(&up_tr));
    let down_jitter = jitter_ms(&down_tr);
    let dir = |loss: f64, jitter: f64| Direction {
        loss_pct: round(loss, 2),
        jitter_ms: round(jitter, 1),
        quality: estimate(Measurement { rtt_ms: rtt, jitter_ms: jitter, loss_pct: loss }, Codec::G711),
    };
    let up = dir(up_loss, up_jitter);
    let down = dir(down_loss, down_jitter);

    for (name, d, action) in [
        (
            "envio (computador → internet)",
            &up,
            "Verifique o upload do link, Wi-Fi e uso da banda por outros equipamentos.",
        ),
        ("recebimento (internet → computador)", &down, "Verifique o download do link, Wi-Fi e a operadora."),
    ] {
        let lvl = if d.loss_pct >= 3.0 || d.jitter_ms >= 50.0 {
            Level::Critical
        } else if d.loss_pct >= 1.0 || d.jitter_ms >= 30.0 {
            Level::Warning
        } else {
            Level::Ok
        };
        let detail = format!(
            "Perda {}%, jitter {} ms, MOS {} ({}).",
            crate::net::br(d.loss_pct, 1),
            crate::net::br(d.jitter_ms, 1),
            crate::net::br(d.quality.mos, 1),
            d.quality.label.to_lowercase()
        );
        let title = match lvl {
            Level::Ok => format!("Voz boa no {name}"),
            Level::Warning => format!("Voz com falhas no {name}"),
            _ => format!("Voz ruim no {name}"),
        };
        let mut f = Finding::new(lvl, title, detail);
        if lvl != Level::Ok {
            f = f.with_action(action);
        }
        r.findings.push(f);
    }
    if rtt >= 300.0 {
        r.findings.push(
            Finding::new(
                Level::Warning,
                "Atraso alto até o servidor",
                format!("Ida e volta média de {} ms: conversa com eco e atropelos.", crate::net::br(rtt, 0)),
            )
            .with_action("Rode o MTR para ver em que salto o atraso aparece."),
        );
    }
    match (r.dscp_sent, r.dscp_at_server) {
        (Some(_), Some(DSCP_EF)) => r.findings.push(Finding::new(
            Level::Ok,
            "Marcação de voz (DSCP EF) preservada",
            "Os pacotes saíram e chegaram com DSCP 46: o caminho respeita a marcação de QoS.",
        )),
        (Some(_), Some(other)) => r.findings.push(
            Finding::new(
                Level::Warning,
                "Marcação de voz (DSCP) removida no caminho",
                format!("Os pacotes saíram com DSCP 46 (EF) e chegaram com DSCP {other}. Na internet isso é comum; em link dedicado/MPLS com QoS contratado, não deveria acontecer."),
            )
            .with_action("Confira as regras de QoS do roteador/firewall e, se houver QoS contratado, abra chamado na operadora."),
        ),
        (None, _) if dscp => r.findings.push(Finding::new(
            Level::NoData,
            "DSCP não testado",
            "Este sistema não deixa o programa marcar DSCP sem uma política de QoS (no Windows: GPO de QoS para o Comunic - Voip Tools).",
        )),
        _ => {}
    }
    r.up = Some(up);
    r.down = Some(down);
    done(r)
}

// ---------------------------------------------------------------- NAT

#[derive(Debug, Clone, Serialize)]
pub struct NatProbe {
    pub wait_s: u16,
    pub kept: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NatResult {
    pub server: String,
    pub local: Option<String>,
    pub public: Option<String>,
    /// A porta de origem saiu igual (o roteador preserva a porta).
    pub port_preserved: Option<bool>,
    /// Porta pública muda conforme o destino (NAT simétrico).
    pub symmetric: Option<bool>,
    /// Chegou pacote de outra porta do servidor (filtragem aberta: cone completo/restrito por IP).
    pub open_filtering: Option<bool>,
    pub probes: Vec<NatProbe>,
    /// Maior silêncio que a sessão aguentou / menor que derrubou.
    pub kept_up_to_s: Option<u16>,
    pub dropped_at_s: Option<u16>,
    pub findings: Vec<Finding>,
    pub finding: Finding,
}

/// Andamento do teste de NAT.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum NatEvent {
    Waiting { elapsed_s: u64, total_s: u64 },
    Probe { wait_s: u16, kept: bool },
}

/// Silêncios testados (cada um num socket próprio, todos em paralelo).
pub const NAT_WAITS: &[u16] = &[15, 30, 45, 60, 90, 120, 180, 240, 300, 450, 600];

/// Tipo de NAT, preservação de porta e por quanto tempo o roteador mantém uma sessão UDP sem tráfego.
pub fn nat(t: &Target, max_wait_s: u16, cancel: &Cancel, mut on: impl FnMut(NatEvent)) -> NatResult {
    let mut r = NatResult {
        server: t.label.clone(),
        local: None,
        public: None,
        port_preserved: None,
        symmetric: None,
        open_filtering: None,
        probes: vec![],
        kept_up_to_s: None,
        dropped_at_s: None,
        findings: vec![],
        finding: Finding::new(Level::NoData, "", ""),
    };
    let done = |mut r: NatResult| {
        let lvl = worst(&r.findings);
        r.finding = r
            .findings
            .iter()
            .find(|f| f.level == lvl)
            .cloned()
            .unwrap_or_else(|| Finding::new(Level::NoData, "Sem resultado", ""));
        r
    };
    let Ok(main) = UdpSocket::bind("0.0.0.0:0") else { return done(r) };
    let h = match hello(&main, t, t.control_port) {
        Ok(h) => h,
        Err(_) => {
            r.findings.push(unreachable(t, t.control_port));
            return done(r);
        }
    };
    let local_ip = super::local_ip_for(t.ip.into());
    let local_port = main.local_addr().map(|a| a.port()).ok();
    r.local = local_ip.zip(local_port).map(|(i, p)| format!("{i}:{p}"));
    r.public = Some(h.seen.to_string());
    r.port_preserved = local_port.map(|p| p == h.seen.port());

    // mesma origem, outro destino (porta alternativa): a porta pública muda?
    if let Ok(h2) = hello(&main, t, h.alt_port) {
        r.symmetric = Some(h2.seen != h.seen);
    }

    // filtragem: pede retorno pela porta alternativa em 2 s
    let filt = UdpSocket::bind("0.0.0.0:0").ok();
    if let Some(f) = &filt {
        let to = SocketAddr::V4(SocketAddrV4::new(t.ip, t.control_port));
        let _ = ask(
            f,
            to,
            &Msg::NatSchedule { cookie: h.cookie, id: 0, delay_s: 2, from_alt: true },
            Duration::from_secs(3),
        );
    }

    // expiração: um socket por silêncio, todos ao mesmo tempo
    let waits: Vec<u16> =
        NAT_WAITS.iter().copied().filter(|w| *w <= max_wait_s.clamp(15, wire::MAX_NAT_DELAY_S)).collect();
    let mut socks: Vec<(u16, UdpSocket)> = vec![];
    for (i, w) in waits.iter().enumerate() {
        let Ok(s) = UdpSocket::bind("0.0.0.0:0") else { continue };
        let to = SocketAddr::V4(SocketAddrV4::new(t.ip, t.control_port));
        match ask(
            &s,
            to,
            &Msg::NatSchedule { cookie: h.cookie, id: i as u32 + 1, delay_s: *w, from_alt: false },
            Duration::from_secs(3),
        ) {
            Some((Msg::NatAck { .. }, _)) => socks.push((*w, s)),
            Some((Msg::Error(ErrorCode::Busy), _)) => break,
            _ => {}
        }
    }
    let total = waits.last().copied().unwrap_or(0) as u64 + 3;
    let t0 = Instant::now();
    let mut pending: Vec<(u16, UdpSocket)> = socks;
    let mut b = [0u8; 256];
    for s in pending.iter().map(|(_, s)| s).chain(filt.iter()) {
        let _ = s.set_nonblocking(true);
    }
    let mut filt_seen = false;
    while t0.elapsed().as_secs() <= total + 1 && !cancel.is_cancelled() {
        if let Some(f) = &filt {
            while let Ok((n, from)) = f.recv_from(&mut b) {
                if from.port() == h.alt_port && matches!(Msg::decode(&b[..n]), Some(Msg::NatBack { .. })) {
                    filt_seen = true;
                }
            }
        }
        let elapsed = t0.elapsed().as_secs();
        pending.retain(|(w, s)| {
            if let Ok((n, _)) = s.recv_from(&mut b) {
                if matches!(Msg::decode(&b[..n]), Some(Msg::NatBack { .. })) {
                    r.probes.push(NatProbe { wait_s: *w, kept: true });
                    on(NatEvent::Probe { wait_s: *w, kept: true });
                    return false;
                }
            }
            // 3 s de folga depois da hora marcada
            if elapsed > *w as u64 + 3 {
                r.probes.push(NatProbe { wait_s: *w, kept: false });
                on(NatEvent::Probe { wait_s: *w, kept: false });
                return false;
            }
            true
        });
        if pending.is_empty() && (filt.is_none() || elapsed > 5) {
            break;
        }
        on(NatEvent::Waiting { elapsed_s: elapsed, total_s: total });
        std::thread::sleep(Duration::from_millis(200));
    }
    // o que não voltou até o fim da espera caiu (a menos que o técnico tenha cancelado)
    if !cancel.is_cancelled() {
        for (w, _) in pending {
            r.probes.push(NatProbe { wait_s: w, kept: false });
            on(NatEvent::Probe { wait_s: w, kept: false });
        }
    }
    r.open_filtering = filt.as_ref().map(|_| filt_seen);
    r.probes.sort_by_key(|p| p.wait_s);
    r.dropped_at_s = r.probes.iter().find(|p| !p.kept).map(|p| p.wait_s);
    r.kept_up_to_s = r
        .probes
        .iter()
        .filter(|p| p.kept && r.dropped_at_s.is_none_or(|d| p.wait_s < d))
        .map(|p| p.wait_s)
        .max();

    if r.symmetric == Some(true) {
        r.findings.push(
            Finding::new(
                Level::Warning,
                "NAT simétrico",
                "A porta pública muda para cada destino: STUN não resolve e o áudio pode ficar mudo se o PABX não tratar NAT.",
            )
            .with_action("Use o PABX/SBC com NAT (rport/comedia) ou configure encaminhamento de portas no roteador."),
        );
    }
    if !cancel.is_cancelled() {
        match (r.dropped_at_s, r.kept_up_to_s) {
            (Some(d), k) if d <= 60 => r.findings.push(
                Finding::new(
                    Level::Critical,
                    format!("Roteador fecha a sessão UDP em até {d} s"),
                    format!("{}Sem tráfego, a porta é fechada rápido: o ramal deixa de receber chamadas entre um registro e outro.", k.map(|k| format!("Aguentou {k} s, caiu com {d} s. ")).unwrap_or_default()),
                )
                .with_action("Use registro a cada 30 s ou keep-alive (OPTIONS/CRLF) a cada 20 s nos ramais, ou aumente o tempo de UDP no roteador."),
            ),
            (Some(d), k) => r.findings.push(
                Finding::new(
                    if d <= 120 { Level::Warning } else { Level::Ok },
                    format!("Sessão UDP fecha entre {} e {d} s", k.unwrap_or(0)),
                    "Abaixo do intervalo de registro padrão (geralmente 300 s ou mais), o ramal pode ficar inalcançável.",
                )
                .with_action(format!("Ajuste o registro/keep-alive dos ramais para menos de {} s.", k.unwrap_or(30).max(15))),
            ),
            (None, Some(k)) => r.findings.push(Finding::new(
                Level::Ok,
                format!("Sessão UDP mantida por pelo menos {k} s"),
                "O roteador não fechou a porta em nenhum dos silêncios testados.",
            )),
            (None, None) => r.findings.push(Finding::new(
                Level::Warning,
                "Teste de sessão UDP inconclusivo",
                "Nenhum retorno do servidor chegou: entrada UDP bloqueada ou servidor ocupado.",
            )),
        }
    }
    done(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use comunic_probe::server::{start, Config};

    fn lab() -> Target {
        let p = start(Config {
            bind: Ipv4Addr::LOCALHOST,
            sip_port: 0,
            control_port: 0,
            alt_port: 0,
            rtp_port: 0,
            secret: None,
            report_every: None,
            ..Config::default()
        })
        .unwrap()
        .ports;
        Target { ip: Ipv4Addr::LOCALHOST, control_port: p.control, label: "lab".into() }
    }

    #[test]
    fn default_server_never_shows_its_address() {
        std::env::remove_var("COMUNIC_PROBE_SERVER");
        let t = target(None).unwrap();
        assert_eq!(t.label, DEFAULT_LABEL);
        assert!(!t.label.contains(&t.ip.to_string()));
        assert_eq!(t.control_port, wire::DEFAULT_CONTROL_PORT);
        assert_eq!(target(Some("127.0.0.1:7100")).unwrap().control_port, 7100);
    }

    #[test]
    fn echo_on_loopback_is_clean() {
        let t = lab();
        let r = rtp_echo(&t, 3, true, &Cancel::new(), |_, _| {});
        assert_eq!(r.sent, 150);
        assert_eq!(r.server_received, 150, "{r:?}");
        assert_eq!(r.echoed, 150, "{r:?}");
        let (up, down) = (r.up.unwrap(), r.down.unwrap());
        assert_eq!(up.loss_pct, 0.0);
        assert_eq!(down.loss_pct, 0.0);
        assert!(r.rtt_avg_ms.unwrap() < 50.0);
        #[cfg(target_os = "linux")]
        assert_eq!(r.dscp_at_server, Some(DSCP_EF));
        assert_ne!(r.finding.level, Level::Critical, "{:?}", r.findings);
    }

    #[test]
    fn unreachable_server_is_critical() {
        let free = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let t = Target { ip: Ipv4Addr::LOCALHOST, control_port: free, label: "lab".into() };
        let r = rtp_echo(&t, 3, false, &Cancel::new(), |_, _| {});
        assert_eq!(r.finding.level, Level::Critical);
    }

    #[test]
    fn nat_on_loopback_keeps_session() {
        let t = lab();
        let r = nat(&t, 15, &Cancel::new(), |_| {});
        assert_eq!(r.symmetric, Some(false), "{r:?}");
        assert_eq!(r.port_preserved, Some(true));
        assert_eq!(r.open_filtering, Some(true));
        assert_eq!(r.kept_up_to_s, Some(15), "{r:?}");
        assert_eq!(r.finding.level, Level::Ok, "{:?}", r.findings);
    }
}
