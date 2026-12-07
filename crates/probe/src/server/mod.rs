//! Servidor de testes: eco RTP, espelho SIP ALG, DSCP e expiração de NAT.
//!
//! Threads simples (sem runtime assíncrono): uma por socket UDP, uma para aceitar TCP (mais uma por
//! conexão, com limite), uma para os retornos agendados do teste de NAT e uma de manutenção.

pub mod rtp;
pub mod sip;
pub mod sock;

use crate::wire::{
    self, Cookie, EchoTrailer, ErrorCode, Msg, RtpHeader, Stats, COOKIE_LEN, MAX_NAT_DELAY_S, MIN_REQUEST,
    MIN_RTP_PAYLOAD, RTP_HEADER_LEN,
};
use sha2::{Digest, Sha256};
use sock::TosSocket;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Limites de uso (o servidor é público).
#[derive(Debug, Clone)]
pub struct Limits {
    /// Pacotes UDP por segundo por IP (eco + controle). 50 = uma chamada de 20 ms; 600 ≈ 12 fluxos.
    pub pps_per_ip: f64,
    pub burst_per_ip: f64,
    /// Mensagens SIP por segundo por IP (UDP e TCP).
    pub sip_per_ip: f64,
    pub sip_burst: f64,
    pub flows_per_ip: usize,
    pub flows_total: usize,
    pub nat_per_ip: usize,
    pub nat_total: usize,
    pub tcp_per_ip: usize,
    pub tcp_total: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            pps_per_ip: 600.0,
            burst_per_ip: 1200.0,
            sip_per_ip: 2.0,
            sip_burst: 20.0,
            flows_per_ip: 16,
            flows_total: 20_000,
            nat_per_ip: 16,
            nat_total: 4096,
            tcp_per_ip: 8,
            tcp_total: 512,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bind: Ipv4Addr,
    /// 0 = porta livre qualquer (testes).
    pub sip_port: u16,
    pub control_port: u16,
    pub alt_port: u16,
    pub rtp_port: u16,
    /// Chave dos cookies. Sem chave, uma aleatória a cada início (cookies antigos deixam de valer).
    pub secret: Option<Vec<u8>>,
    pub limits: Limits,
    /// Resumo de uso no log a cada intervalo (None = sem resumo).
    pub report_every: Option<Duration>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: Ipv4Addr::UNSPECIFIED,
            sip_port: wire::DEFAULT_SIP_PORT,
            control_port: wire::DEFAULT_CONTROL_PORT,
            alt_port: wire::DEFAULT_ALT_PORT,
            rtp_port: wire::DEFAULT_RTP_PORT,
            secret: None,
            limits: Limits::default(),
            report_every: Some(Duration::from_secs(300)),
        }
    }
}

/// Portas efetivamente abertas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    pub sip: u16,
    pub control: u16,
    pub alt: u16,
    pub rtp: u16,
}

#[derive(Default)]
struct Counters {
    hello: AtomicU64,
    echo: AtomicU64,
    stats: AtomicU64,
    nat: AtomicU64,
    sip: AtomicU64,
    limited: AtomicU64,
    bad_cookie: AtomicU64,
}

struct Bucket {
    tokens: f64,
    last: Instant,
}

/// Balde de fichas por IP.
struct Limiter {
    rate: f64,
    burst: f64,
    map: HashMap<Ipv4Addr, Bucket>,
}

impl Limiter {
    fn new(rate: f64, burst: f64) -> Self {
        Self { rate, burst, map: HashMap::new() }
    }

    fn allow(&mut self, ip: Ipv4Addr, now: Instant) -> bool {
        let b = self.map.entry(ip).or_insert(Bucket { tokens: self.burst, last: now });
        b.tokens = (b.tokens + now.duration_since(b.last).as_secs_f64() * self.rate).min(self.burst);
        b.last = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    fn prune(&mut self, now: Instant) {
        let full = Duration::from_secs_f64(self.burst / self.rate) + Duration::from_secs(1);
        self.map.retain(|_, b| now.duration_since(b.last) < full);
    }
}

struct FlowEntry {
    flow: rtp::Flow,
    cookie: Cookie,
    last: Instant,
}

#[derive(Default)]
struct Flows {
    map: HashMap<(SocketAddrV4, u32), FlowEntry>,
    per_ip: HashMap<Ipv4Addr, usize>,
}

/// Estatísticas continuam disponíveis por este tempo depois do último pacote.
const FLOW_IDLE: Duration = Duration::from_secs(120);

struct NatJob {
    at: Instant,
    seq: u64,
    to: SocketAddrV4,
    id: u32,
    waited_s: u16,
    via_alt: bool,
}

impl PartialEq for NatJob {
    fn eq(&self, o: &Self) -> bool {
        (self.at, self.seq) == (o.at, o.seq)
    }
}
impl Eq for NatJob {}
impl PartialOrd for NatJob {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for NatJob {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.at, self.seq).cmp(&(o.at, o.seq))
    }
}

#[derive(Default)]
struct NatQueue {
    heap: BinaryHeap<Reverse<NatJob>>,
    per_ip: HashMap<Ipv4Addr, usize>,
    seq: u64,
}

struct State {
    key: [u8; 32],
    ports: Ports,
    limits: Limits,
    udp_limit: Mutex<Limiter>,
    sip_limit: Mutex<Limiter>,
    flows: Mutex<Flows>,
    nat: Mutex<NatQueue>,
    nat_wake: Condvar,
    tcp_open: AtomicUsize,
    tcp_per_ip: Mutex<HashMap<Ipv4Addr, usize>>,
    n: Counters,
}

/// Trava tolerante: se uma thread caiu segurando a trava, segue com os dados como estão.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

fn hmac_sha256(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    k[..32].copy_from_slice(key);
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(msg);
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// Janela de validade do cookie: 5 minutos (vale a atual e a anterior).
const COOKIE_WINDOW_S: u64 = 300;

impl State {
    fn cookie_for(&self, ip: Ipv4Addr, window: u64) -> Cookie {
        let mut m = [0u8; 12];
        m[..4].copy_from_slice(&ip.octets());
        m[4..].copy_from_slice(&window.to_be_bytes());
        let mut c = [0u8; COOKIE_LEN];
        c.copy_from_slice(&hmac_sha256(&self.key, &m)[..COOKIE_LEN]);
        c
    }

    fn window() -> u64 {
        now_us() / 1_000_000 / COOKIE_WINDOW_S
    }

    fn cookie_ok(&self, ip: Ipv4Addr, c: &[u8]) -> bool {
        let w = Self::window();
        [w, w.saturating_sub(1)].iter().any(|w| ct_eq(&self.cookie_for(ip, *w), c))
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut k)).is_ok() {
        return k;
    }
    // sem /dev/urandom (Windows): mistura hora, PID e endereços — só invalida cookies, não é segredo de longo prazo
    let seed = format!("{:?}{}{:p}", SystemTime::now(), std::process::id(), &k);
    Sha256::digest(seed.as_bytes()).into()
}

pub struct Running {
    pub ports: Ports,
}

/// Abre todas as portas e inicia as threads. Erro se alguma porta não abrir (já em uso, sem permissão).
pub fn start(cfg: Config) -> io::Result<Running> {
    let bind = |port: u16| SocketAddr::V4(SocketAddrV4::new(cfg.bind, port));
    let ctx = |what: &'static str, port: u16| {
        move |e: io::Error| {
            io::Error::new(e.kind(), format!("não foi possível abrir {what} na porta {port}: {e}"))
        }
    };
    let control =
        TosSocket::bind(bind(cfg.control_port)).map_err(ctx("o controle (UDP)", cfg.control_port))?;
    let alt = TosSocket::bind(bind(cfg.alt_port)).map_err(ctx("a porta alternativa (UDP)", cfg.alt_port))?;
    let rtp_sock = TosSocket::bind(bind(cfg.rtp_port)).map_err(ctx("o eco RTP (UDP)", cfg.rtp_port))?;
    let sip_udp = UdpSocket::bind(bind(cfg.sip_port)).map_err(ctx("o SIP (UDP)", cfg.sip_port))?;
    let sip_port = sip_udp.local_addr()?.port();
    let sip_tcp = TcpListener::bind(bind(sip_port)).map_err(ctx("o SIP (TCP)", sip_port))?;
    let ports = Ports {
        sip: sip_port,
        control: control.local_addr()?.port(),
        alt: alt.local_addr()?.port(),
        rtp: rtp_sock.local_addr()?.port(),
    };

    let key = match &cfg.secret {
        Some(s) => Sha256::digest(s).into(),
        None => random_key(),
    };
    let l = cfg.limits.clone();
    let st = Arc::new(State {
        key,
        ports,
        udp_limit: Mutex::new(Limiter::new(l.pps_per_ip, l.burst_per_ip)),
        sip_limit: Mutex::new(Limiter::new(l.sip_per_ip, l.sip_burst)),
        limits: l,
        flows: Mutex::new(Flows::default()),
        nat: Mutex::new(NatQueue::default()),
        nat_wake: Condvar::new(),
        tcp_open: AtomicUsize::new(0),
        tcp_per_ip: Mutex::new(HashMap::new()),
        n: Counters::default(),
    });

    let nat_main = control.try_clone()?;
    let nat_alt = alt.try_clone()?;
    for (name, s) in [("controle", control), ("alternativa", alt), ("rtp", rtp_sock)] {
        let st = st.clone();
        spawn(&format!("udp-{name}"), move || udp_loop(&st, &s));
    }
    {
        let st = st.clone();
        spawn("nat", move || nat_loop(&st, &nat_main, &nat_alt));
    }
    {
        let st = st.clone();
        spawn("sip-udp", move || sip_udp_loop(&st, &sip_udp));
    }
    {
        let st = st.clone();
        spawn("sip-tcp", move || sip_tcp_accept(&st, &sip_tcp));
    }
    {
        let st = st.clone();
        let every = cfg.report_every;
        spawn("manutencao", move || housekeeping(&st, every));
    }
    Ok(Running { ports })
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(f).expect("thread");
}

fn udp_loop(st: &State, s: &TosSocket) {
    let mut buf = [0u8; 2048];
    loop {
        let (n, from, tos) = match s.recv(&mut buf) {
            Ok(x) => x,
            Err(_) => continue, // ICMP de porta inalcançável volta como erro no Linux: ignora
        };
        let Some(from) = wire::v4(from) else { continue };
        let now = Instant::now();
        if !lock(&st.udp_limit).allow(*from.ip(), now) {
            st.n.limited.fetch_add(1, Relaxed);
            continue;
        }
        if let Some((reply, tos_out)) = handle_udp(st, &mut buf[..n], from, tos, now) {
            let _ = s.send_to(&reply, SocketAddr::V4(from), tos_out);
        }
    }
}

/// Trata um datagrama; devolve a resposta e o TOS com que ela sai.
fn handle_udp(
    st: &State,
    pkt: &mut [u8],
    from: SocketAddrV4,
    tos: Option<u8>,
    now: Instant,
) -> Option<(Vec<u8>, u8)> {
    if wire::is_control(pkt) {
        if pkt.len() < MIN_REQUEST {
            return None; // sem resposta para pedido curto: nada de amplificação
        }
        let msg = Msg::decode(pkt).filter(wire::is_request)?;
        return Some((handle_control(st, msg, from, now).encode(), 0));
    }
    // eco RTP
    let h = RtpHeader::parse(pkt)?;
    if pkt.len() < RTP_HEADER_LEN + MIN_RTP_PAYLOAD {
        return None;
    }
    let slot = RTP_HEADER_LEN..RTP_HEADER_LEN + COOKIE_LEN;
    let cookie: Cookie = pkt[slot.clone()].try_into().ok()?;
    let key = (from, h.ssrc);
    let received = {
        let mut f = lock(&st.flows);
        let known = f.map.get(&key).is_some_and(|e| ct_eq(&e.cookie, &cookie));
        if !known {
            if !st.cookie_ok(*from.ip(), &cookie) {
                st.n.bad_cookie.fetch_add(1, Relaxed);
                return None; // RTP com cookie errado: silêncio (pode ser IP forjado)
            }
            if let Some(e) = f.map.get_mut(&key) {
                // mesmo SSRC com cookie novo (renovado): continua o mesmo fluxo
                e.cookie = cookie;
            } else {
                let per_ip = f.per_ip.get(from.ip()).copied().unwrap_or(0);
                if per_ip >= st.limits.flows_per_ip || f.map.len() >= st.limits.flows_total {
                    st.n.limited.fetch_add(1, Relaxed);
                    return None;
                }
                f.map.insert(key, FlowEntry { flow: rtp::Flow::new(h.ssrc, h.seq), cookie, last: now });
                *f.per_ip.entry(*from.ip()).or_default() += 1;
            }
        }
        let e = f.map.get_mut(&key)?;
        e.last = now;
        e.flow.add(h.seq, h.timestamp, now_us(), tos)
    };
    st.n.echo.fetch_add(1, Relaxed);
    EchoTrailer { received, rx_time_us: now_us() }.write(&mut pkt[slot]);
    // volta com a mesma marcação com que chegou: o técnico vê se o DSCP sobrevive nos dois sentidos
    Some((pkt.to_vec(), tos.unwrap_or(0)))
}

fn handle_control(st: &State, msg: Msg, from: SocketAddrV4, now: Instant) -> Msg {
    match msg {
        Msg::Hello => {
            st.n.hello.fetch_add(1, Relaxed);
            Msg::Cookie {
                cookie: st.cookie_for(*from.ip(), State::window()),
                seen: from,
                server_time_us: now_us(),
                control_port: st.ports.control,
                alt_port: st.ports.alt,
                rtp_port: st.ports.rtp,
            }
        }
        Msg::StatsReq { cookie, ssrc } => {
            if !st.cookie_ok(*from.ip(), &cookie) {
                st.n.bad_cookie.fetch_add(1, Relaxed);
                return Msg::Error(ErrorCode::BadCookie);
            }
            st.n.stats.fetch_add(1, Relaxed);
            let f = lock(&st.flows);
            Msg::Stats(
                f.map
                    .get(&(from, ssrc))
                    .map(|e| e.flow.stats())
                    .unwrap_or(Stats { ssrc, ..Default::default() }),
            )
        }
        Msg::NatSchedule { cookie, id, delay_s, from_alt } => {
            if !st.cookie_ok(*from.ip(), &cookie) {
                st.n.bad_cookie.fetch_add(1, Relaxed);
                return Msg::Error(ErrorCode::BadCookie);
            }
            if delay_s == 0 || delay_s > MAX_NAT_DELAY_S {
                return Msg::Error(ErrorCode::Invalid);
            }
            let mut q = lock(&st.nat);
            let per_ip = q.per_ip.get(from.ip()).copied().unwrap_or(0);
            if per_ip >= st.limits.nat_per_ip || q.heap.len() >= st.limits.nat_total {
                st.n.limited.fetch_add(1, Relaxed);
                return Msg::Error(ErrorCode::Busy);
            }
            q.seq += 1;
            let seq = q.seq;
            q.heap.push(Reverse(NatJob {
                at: now + Duration::from_secs(delay_s as u64),
                seq,
                to: from,
                id,
                waited_s: delay_s,
                via_alt: from_alt,
            }));
            *q.per_ip.entry(*from.ip()).or_default() += 1;
            drop(q);
            st.nat_wake.notify_one();
            st.n.nat.fetch_add(1, Relaxed);
            Msg::NatAck { id, seen: from }
        }
        _ => Msg::Error(ErrorCode::Invalid),
    }
}

fn nat_loop(st: &State, main: &TosSocket, alt: &TosSocket) {
    let mut q = lock(&st.nat);
    loop {
        let now = Instant::now();
        match q.heap.peek().map(|j| j.0.at) {
            Some(at) if at <= now => {
                let Reverse(job) = q.heap.pop().expect("peek");
                if let Some(c) = q.per_ip.get_mut(job.to.ip()) {
                    *c = c.saturating_sub(1);
                    if *c == 0 {
                        q.per_ip.remove(job.to.ip());
                    }
                }
                drop(q);
                let msg = Msg::NatBack { id: job.id, waited_s: job.waited_s, via_alt: job.via_alt }.encode();
                let s = if job.via_alt { alt } else { main };
                let _ = s.send_to(&msg, SocketAddr::V4(job.to), 0);
                q = lock(&st.nat);
            }
            Some(at) => {
                q = st
                    .nat_wake
                    .wait_timeout(q, at - now)
                    .map(|(g, _)| g)
                    .unwrap_or_else(|e| e.into_inner().0);
            }
            None => {
                q = st.nat_wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

fn sip_udp_loop(st: &State, s: &UdpSocket) {
    let mut buf = [0u8; sip::MAX_MESSAGE + 1];
    loop {
        let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
        let Some(v4) = wire::v4(from) else { continue };
        if !lock(&st.sip_limit).allow(*v4.ip(), Instant::now()) {
            st.n.limited.fetch_add(1, Relaxed);
            continue;
        }
        st.n.sip.fetch_add(1, Relaxed);
        for r in sip::respond(&buf[..n], SocketAddr::V4(v4)) {
            let _ = s.send_to(r.as_bytes(), from);
        }
    }
}

fn sip_tcp_accept(st: &Arc<State>, l: &TcpListener) {
    for conn in l.incoming() {
        let Ok(c) = conn else { continue };
        let Some(peer) = c.peer_addr().ok().and_then(wire::v4) else { continue };
        let ip = *peer.ip();
        {
            let mut per = lock(&st.tcp_per_ip);
            let n = per.entry(ip).or_default();
            if *n >= st.limits.tcp_per_ip || st.tcp_open.load(Relaxed) >= st.limits.tcp_total {
                st.n.limited.fetch_add(1, Relaxed);
                continue; // fecha ao sair do escopo
            }
            *n += 1;
            st.tcp_open.fetch_add(1, Relaxed);
        }
        let st = st.clone();
        spawn("sip-tcp-conn", move || {
            let _ = sip_tcp_conn(&st, c, peer);
            st.tcp_open.fetch_sub(1, Relaxed);
            let mut per = lock(&st.tcp_per_ip);
            if let Some(n) = per.get_mut(&ip) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    per.remove(&ip);
                }
            }
        });
    }
}

/// Uma conexão SIP/TCP: no máximo 2 min de vida e 15 s sem dados.
fn sip_tcp_conn(st: &State, mut c: TcpStream, peer: SocketAddrV4) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(120);
    c.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while Instant::now() < end {
        c.set_read_timeout(Some(
            Duration::from_secs(15).min(end - Instant::now()).max(Duration::from_millis(10)),
        ))?;
        let n = c.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(msgs) = sip::split_stream(&mut buf) else { break };
        for m in msgs {
            if !lock(&st.sip_limit).allow(*peer.ip(), Instant::now()) {
                st.n.limited.fetch_add(1, Relaxed);
                return Ok(());
            }
            st.n.sip.fetch_add(1, Relaxed);
            for r in sip::respond(&m, SocketAddr::V4(peer)) {
                c.write_all(r.as_bytes())?;
            }
        }
    }
    Ok(())
}

fn housekeeping(st: &State, every: Option<Duration>) {
    let mut last_report = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(10));
        let now = Instant::now();
        lock(&st.udp_limit).prune(now);
        lock(&st.sip_limit).prune(now);
        {
            let mut f = lock(&st.flows);
            let Flows { map, per_ip } = &mut *f;
            map.retain(|(addr, _), e| {
                let keep = now.duration_since(e.last) < FLOW_IDLE;
                if !keep {
                    if let Some(c) = per_ip.get_mut(addr.ip()) {
                        *c = c.saturating_sub(1);
                    }
                }
                keep
            });
            per_ip.retain(|_, c| *c > 0);
        }
        if let Some(every) = every {
            if now.duration_since(last_report) >= every {
                last_report = now;
                report(st, every);
            }
        }
    }
}

fn report(st: &State, every: Duration) {
    let take = |a: &AtomicU64| a.swap(0, Relaxed);
    let (h, e, s, n, sip, lim, bad) = (
        take(&st.n.hello),
        take(&st.n.echo),
        take(&st.n.stats),
        take(&st.n.nat),
        take(&st.n.sip),
        take(&st.n.limited),
        take(&st.n.bad_cookie),
    );
    if h + e + s + n + sip + lim + bad == 0 {
        return;
    }
    let flows = lock(&st.flows).map.len();
    let pending = lock(&st.nat).heap.len();
    eprintln!(
        "últimos {} min: {h} hello, {e} ecos RTP ({flows} fluxos ativos), {s} estatísticas, {n} testes de NAT ({pending} aguardando), {sip} mensagens SIP, {lim} descartes por limite, {bad} cookies inválidos",
        every.as_secs() / 60
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(limits: Limits) -> Ports {
        start(Config {
            bind: Ipv4Addr::LOCALHOST,
            sip_port: 0,
            control_port: 0,
            alt_port: 0,
            rtp_port: 0,
            secret: Some(b"teste".to_vec()),
            limits,
            report_every: None,
        })
        .unwrap()
        .ports
    }

    fn client() -> UdpSocket {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s
    }

    fn ask(s: &UdpSocket, port: u16, m: &Msg) -> Msg {
        s.send_to(&m.encode(), ("127.0.0.1", port)).unwrap();
        let mut b = [0u8; 2048];
        let n = s.recv(&mut b).unwrap();
        Msg::decode(&b[..n]).unwrap()
    }

    fn hello(s: &UdpSocket, port: u16) -> Cookie {
        match ask(s, port, &Msg::Hello) {
            Msg::Cookie { cookie, seen, .. } => {
                assert_eq!(seen, wire::v4(s.local_addr().unwrap()).unwrap());
                cookie
            }
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn echo_and_stats() {
        let p = server(Limits::default());
        let s = client();
        let cookie = hello(&s, p.control);
        let mut b = [0u8; 2048];
        for seq in [0u16, 1, 3] {
            let mut pkt = [0xaau8; 12 + 160];
            RtpHeader { marker: false, payload_type: 0, seq, timestamp: seq as u32 * 160, ssrc: 77 }
                .write(&mut pkt);
            pkt[12..28].copy_from_slice(&cookie);
            s.send_to(&pkt, ("127.0.0.1", p.rtp)).unwrap();
            let n = s.recv(&mut b).unwrap();
            assert_eq!(n, pkt.len(), "eco do mesmo tamanho");
            assert_eq!(&b[..12], &pkt[..12]);
            assert!(b[28..n].iter().all(|x| *x == 0xaa));
            let t = EchoTrailer::read(&b[12..28]).unwrap();
            assert!(t.rx_time_us > 0);
        }
        match ask(&s, p.rtp, &Msg::StatsReq { cookie, ssrc: 77 }) {
            Msg::Stats(st) => {
                assert_eq!((st.received, st.expected), (3, 4));
            }
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn wrong_cookie_and_short_requests_get_silence() {
        let p = server(Limits::default());
        let s = client();
        s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut pkt = [0u8; 12 + 160];
        RtpHeader { marker: false, payload_type: 0, seq: 1, timestamp: 0, ssrc: 1 }.write(&mut pkt);
        s.send_to(&pkt, ("127.0.0.1", p.rtp)).unwrap();
        let mut b = [0u8; 2048];
        assert!(s.recv(&mut b).is_err(), "RTP sem cookie não volta");
        s.send_to(&Msg::Hello.encode()[..20], ("127.0.0.1", p.control)).unwrap();
        assert!(s.recv(&mut b).is_err(), "Hello curto não tem resposta");
        assert_eq!(
            ask(&s, p.control, &Msg::StatsReq { cookie: [0; 16], ssrc: 1 }),
            Msg::Error(ErrorCode::BadCookie)
        );
    }

    #[test]
    fn nat_callback_from_main_and_alt() {
        let p = server(Limits::default());
        let s = client();
        let cookie = hello(&s, p.control);
        for (id, alt) in [(1u32, false), (2, true)] {
            assert!(matches!(
                ask(&s, p.control, &Msg::NatSchedule { cookie, id, delay_s: 1, from_alt: alt }),
                Msg::NatAck { id: i, .. } if i == id
            ));
        }
        let mut got = vec![];
        let mut b = [0u8; 256];
        for _ in 0..2 {
            let (n, from) = s.recv_from(&mut b).unwrap();
            if let Some(Msg::NatBack { id, via_alt, waited_s }) = Msg::decode(&b[..n]) {
                assert_eq!(waited_s, 1);
                assert_eq!(from.port(), if via_alt { p.alt } else { p.control });
                got.push(id);
            }
        }
        got.sort();
        assert_eq!(got, [1, 2]);
        assert_eq!(
            ask(
                &s,
                p.control,
                &Msg::NatSchedule { cookie, id: 3, delay_s: MAX_NAT_DELAY_S + 1, from_alt: false }
            ),
            Msg::Error(ErrorCode::Invalid)
        );
    }

    #[test]
    fn rate_limit_drops() {
        let p = server(Limits { pps_per_ip: 1.0, burst_per_ip: 3.0, ..Limits::default() });
        let s = client();
        s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut ok = 0;
        let mut b = [0u8; 256];
        for _ in 0..6 {
            s.send_to(&Msg::Hello.encode(), ("127.0.0.1", p.control)).unwrap();
            if s.recv(&mut b).is_ok() {
                ok += 1;
            }
        }
        assert_eq!(ok, 3);
    }

    #[test]
    fn sip_mirror_over_udp_and_tcp() {
        let p = server(Limits::default());
        let inv = "INVITE sip:x@127.0.0.1 SIP/2.0\r\nVia: SIP/2.0/UDP 10.0.0.1:5060;branch=z9hG4bK1\r\nTo: <sip:x@127.0.0.1>\r\nFrom: <sip:y@z>;tag=1\r\nCall-ID: a@b\r\nCSeq: 1 INVITE\r\nContent-Length: 4\r\n\r\nv=0\n";
        let s = client();
        s.send_to(inv.as_bytes(), ("127.0.0.1", p.sip)).unwrap();
        let mut b = [0u8; 4096];
        let n = s.recv(&mut b).unwrap();
        assert!(String::from_utf8_lossy(&b[..n]).starts_with("SIP/2.0 180 Body contains mirrored"));
        let mut t = TcpStream::connect(("127.0.0.1", p.sip)).unwrap();
        t.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        t.write_all(inv.as_bytes()).unwrap();
        let mut got = String::new();
        while !got.contains("500 Body contains mirrored request body") {
            let n = t.read(&mut b).unwrap();
            assert!(n > 0);
            got.push_str(&String::from_utf8_lossy(&b[..n]));
        }
    }

    #[test]
    fn hmac_matches_rfc4231_style_vector() {
        // HMAC-SHA256 com chave de 32 bytes 0x0b e "Hi There" (calculado com a implementação de referência do Python)
        let mac = hmac_sha256(&[0x0b; 32], b"Hi There");
        assert_eq!(&mac[..4], &[0x19, 0x8a, 0x60, 0x7e]);
    }
}
