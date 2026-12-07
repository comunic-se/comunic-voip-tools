//! Motor de mídia: um fluxo RTP por chamada e um relógio de 20 ms que junta microfone, fone,
//! tons e a conferência (cada participante ouve o microfone + os outros).

use comunic_core::{tr, trf};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::audio::{AudioIo, FRAME, RATE};
use crate::codec::{Codec, CodecId};
use crate::jitter::{JitterBuffer, Pop};
use crate::resample::Resampler;
use crate::rtp::{self, Header, RemoteReport, RxStats};
use crate::sdp::{Direction, Negotiated};
use crate::srtp;

#[derive(Debug, Clone)]
pub enum MediaEvent {
    /// Tecla DTMF recebida (RFC 4733) numa chamada.
    Dtmf { stream: u64, key: char },
    /// Problema no microfone/fone.
    AudioError(String),
}

/// Par de portas RTP/RTCP reservado antes de montar o SDP.
pub struct Ports {
    pub rtp: UdpSocket,
    pub rtcp: Option<UdpSocket>,
    pub port: u16,
}

/// Reserva uma porta par (RTP) e a seguinte (RTCP) na faixa.
pub fn allocate(range: (u16, u16)) -> Result<Ports, String> {
    let (lo, hi) = (range.0.max(1024) & !1, range.1.max(range.0 + 2));
    let span = ((hi - lo) / 2).max(1) as u64;
    let mut seed = [0u8; 8];
    let _ = getrandom::getrandom(&mut seed);
    let start = u64::from_le_bytes(seed) % span;
    for k in 0..span.min(200) {
        let port = lo + (((start + k) % span) * 2) as u16;
        let Ok(rtp) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port)) else {
            continue;
        };
        let Ok(rtcp) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port + 1)) else {
            continue;
        };
        return Ok(Ports { rtp, rtcp: Some(rtcp), port });
    }
    Err(trf!(
        "nenhuma porta RTP livre entre {lo} e {hi}",
        "no free RTP port between {lo} and {hi}",
        "{lo} 到 {hi} 之间没有空闲的 RTP 端口"
    ))
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MediaStats {
    pub codec: String,
    pub pt: u8,
    pub srtp: bool,
    pub local: String,
    pub remote: String,
    pub rx_packets: u64,
    pub rx_lost: i64,
    /// Perda no último intervalo (%).
    pub rx_loss_pct: f64,
    pub rx_loss_total_pct: f64,
    pub rx_jitter_ms: f64,
    pub buffer_ms: u32,
    pub buffer_target_ms: u32,
    /// Quadros disfarçados (perda/atraso).
    pub plc: u64,
    pub late: u64,
    pub tx_packets: u64,
    pub tx_kbps: f64,
    pub rx_kbps: f64,
    /// Como o outro lado recebe o nosso áudio (RTCP).
    pub remote_loss_pct: Option<f64>,
    pub remote_jitter_ms: Option<f64>,
    pub rtt_ms: Option<f64>,
    pub mos: Option<f64>,
    pub mos_label: Option<String>,
    /// Segundos sem receber RTP (com a chamada ativa). Áudio mudo de um lado.
    pub no_rtp_s: Option<f64>,
    pub srtp_fail: u64,
    pub direction: Direction,
}

struct DtmfTx {
    code: u8,
    start_ts: u32,
    dur: u16,
    ends: u8,
}

struct State {
    remote: SocketAddr,
    remote_rtcp: Option<SocketAddr>,
    latched: bool,
    last_from_remote: Option<Instant>,
    neg: Negotiated,
    direction: Direction,
    enc: Codec,
    dec: Codec,
    down: Resampler,
    up: Resampler,
    tx_buf: Vec<i16>,
    seq: u16,
    ts: u32,
    ssrc: u32,
    marker: bool,
    sent_packets: u32,
    sent_octets: u32,
    srtp_tx: Option<srtp::Context>,
    srtp_rx: Option<srtp::Context>,
    jb: JitterBuffer,
    rx: RxStats,
    dtmf_rx: crate::dtmf::Receiver,
    pcm: VecDeque<i16>,
    last_frame: Vec<i16>,
    plc_run: u32,
    plc: u64,
    dtmf_q: VecDeque<char>,
    dtmf_cur: Option<DtmfTx>,
    remote_report: Option<RemoteReport>,
    rtt_ms: Option<f64>,
    last_rtcp: Instant,
    srtp_fail: u64,
    started: Instant,
    // janela das estatísticas
    win_expected: u32,
    win_received: u64,
    win_rx_bytes: u64,
    win_tx_bytes: u32,
    win_at: Instant,
    mos_sum: f64,
    mos_n: u32,
}

/// Fluxo de áudio de uma chamada.
pub struct MediaStream {
    pub id: u64,
    sock: UdpSocket,
    rtcp: Option<UdpSocket>,
    st: Mutex<State>,
    stop: AtomicBool,
    pub audible: AtomicBool,
    pub conference: AtomicBool,
    pub muted: AtomicBool,
    cname: String,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub struct StartParams {
    pub remote: SocketAddr,
    pub remote_rtcp: Option<SocketAddr>,
    pub neg: Negotiated,
    pub direction: Direction,
    /// Nossa chave SRTP (a que foi no nosso SDP).
    pub local_key: Option<String>,
}

fn rtcp_addr(remote: SocketAddr, explicit: Option<SocketAddr>, mux: bool) -> Option<SocketAddr> {
    if mux {
        return Some(remote);
    }
    explicit.or_else(|| (remote.port() > 0).then(|| SocketAddr::new(remote.ip(), remote.port() + 1)))
}

impl MediaStream {
    pub fn start(
        ports: Ports,
        p: StartParams,
        events: Sender<MediaEvent>,
    ) -> Result<Arc<MediaStream>, String> {
        let (srtp_tx, srtp_rx) = match (&p.local_key, &p.neg.remote_crypto) {
            (Some(l), Some(r)) => (Some(srtp::Context::from_b64(l)?), Some(srtp::Context::from_b64(&r.key)?)),
            (None, None) => (None, None),
            _ => {
                return Err(tr!(
                    "SRTP combinado só de um lado",
                    "SRTP agreed by one side only",
                    "仅一方协商了 SRTP"
                )
                .into())
            }
        };
        let rate = p.neg.codec.sample_rate();
        let mut ssrc = [0u8; 4];
        let _ = getrandom::getrandom(&mut ssrc);
        let mut seq = [0u8; 2];
        let _ = getrandom::getrandom(&mut seq);
        let now = Instant::now();
        let st = State {
            remote: p.remote,
            remote_rtcp: rtcp_addr(p.remote, p.remote_rtcp, false),
            latched: false,
            last_from_remote: None,
            enc: Codec::new(p.neg.codec),
            dec: Codec::new(p.neg.codec),
            down: Resampler::new(RATE, rate),
            up: Resampler::new(rate, RATE),
            neg: p.neg,
            direction: p.direction,
            tx_buf: Vec::new(),
            seq: u16::from_le_bytes(seq) & 0x7FFF,
            ts: u32::from_le_bytes(ssrc).rotate_left(7) & 0x0FFF_FFFF,
            ssrc: u32::from_le_bytes(ssrc),
            marker: true,
            sent_packets: 0,
            sent_octets: 0,
            srtp_tx,
            srtp_rx,
            jb: JitterBuffer::default(),
            rx: RxStats::default(),
            dtmf_rx: Default::default(),
            pcm: VecDeque::new(),
            last_frame: vec![0; FRAME],
            plc_run: 0,
            plc: 0,
            dtmf_q: VecDeque::new(),
            dtmf_cur: None,
            remote_report: None,
            rtt_ms: None,
            last_rtcp: now,
            srtp_fail: 0,
            started: now,
            win_expected: 0,
            win_received: 0,
            win_rx_bytes: 0,
            win_tx_bytes: 0,
            win_at: now,
            mos_sum: 0.0,
            mos_n: 0,
        };
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let s = Arc::new(MediaStream {
            id,
            sock: ports.rtp,
            rtcp: ports.rtcp,
            st: Mutex::new(st),
            stop: AtomicBool::new(false),
            audible: AtomicBool::new(true),
            conference: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            cname: format!("comunic-{id}"),
        });
        let _ = s.sock.set_read_timeout(Some(Duration::from_millis(200)));
        let a = Arc::clone(&s);
        let ev = events.clone();
        std::thread::Builder::new()
            .name(format!("rtp-{id}"))
            .spawn(move || a.recv_loop(ev, false))
            .map_err(|e| e.to_string())?;
        if s.rtcp.is_some() {
            let a = Arc::clone(&s);
            std::thread::Builder::new()
                .name(format!("rtcp-{id}"))
                .spawn(move || a.recv_loop(events, true))
                .map_err(|e| e.to_string())?;
        }
        Ok(s)
    }

    pub fn local_port(&self) -> u16 {
        self.sock.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Nova negociação (re-INVITE: espera, troca de codec ou de endereço).
    pub fn update(
        &self,
        remote: SocketAddr,
        remote_rtcp: Option<SocketAddr>,
        neg: Negotiated,
        direction: Direction,
    ) {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if st.remote != remote && !st.latched {
            st.remote = remote;
        } else if st.remote.ip() != remote.ip() {
            st.remote = remote;
            st.latched = false;
        }
        st.remote_rtcp = rtcp_addr(remote, remote_rtcp, false);
        if st.neg.codec != neg.codec {
            st.enc = Codec::new(neg.codec);
            st.dec = Codec::new(neg.codec);
            st.down = Resampler::new(RATE, neg.codec.sample_rate());
            st.up = Resampler::new(neg.codec.sample_rate(), RATE);
            st.tx_buf.clear();
            st.pcm.clear();
            st.jb.reset();
        }
        if let (Some(old), Some(new)) = (&st.neg.remote_crypto, &neg.remote_crypto) {
            if old.key != new.key {
                st.srtp_rx = srtp::Context::from_b64(&new.key).ok();
            }
        }
        if direction.sends() && !st.direction.sends() {
            st.marker = true;
        }
        st.neg = neg;
        st.direction = direction;
    }

    pub fn direction(&self) -> Direction {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direction
    }

    pub fn codec(&self) -> CodecId {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).neg.codec
    }

    /// Enfileira teclas DTMF. Sem telephone-event negociado devolve `false` (usar SIP INFO).
    pub fn send_dtmf(&self, keys: &str) -> bool {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if st.neg.dtmf_pt.is_none() {
            return false;
        }
        st.dtmf_q.extend(keys.chars().filter(|c| crate::dtmf::event_code(*c).is_some()));
        true
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn recv_loop(self: Arc<Self>, events: Sender<MediaEvent>, rtcp_sock: bool) {
        let sock = if rtcp_sock { self.rtcp.as_ref().unwrap() } else { &self.sock };
        let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
        let mut buf = vec![0u8; 2048];
        while !self.stop.load(Ordering::Relaxed) {
            let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
            let now = Instant::now();
            let pkt = &buf[..n];
            let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if rtcp_sock || rtp::is_rtcp(pkt) {
                let plain = match st.srtp_rx.as_mut() {
                    Some(c) => c.unprotect_rtcp(pkt),
                    None => Some(pkt.to_vec()),
                };
                if let Some(p) = plain {
                    let (ssrc, clock) = (st.ssrc, st.neg.codec.rtp_clock());
                    if let Some(r) = rtp::parse_rtcp(&p, ssrc, &mut st.rx, now, clock) {
                        if r.rtt_ms.is_some() {
                            st.rtt_ms = r.rtt_ms;
                        }
                        st.remote_report = Some(r);
                    }
                    if rtcp_sock && st.remote_rtcp != Some(from) && st.latched {
                        st.remote_rtcp = Some(from);
                    }
                }
                continue;
            }
            let plain = match st.srtp_rx.as_mut() {
                Some(c) => match c.unprotect(pkt) {
                    Some(p) => p,
                    None => {
                        st.srtp_fail += 1;
                        continue;
                    }
                },
                None => pkt.to_vec(),
            };
            let Some((h, payload)) = rtp::parse(&plain) else { continue };
            // RTP simétrico: responde para de onde o áudio vem (atravessa NAT do outro lado)
            if from != st.remote {
                let stale =
                    st.last_from_remote.is_none_or(|t| now.duration_since(t) > Duration::from_secs(1));
                if !st.latched || stale {
                    st.remote = from;
                    st.latched = true;
                } else {
                    continue;
                }
            }
            st.latched = true;
            st.last_from_remote = Some(now);
            let clock = st.neg.codec.rtp_clock();
            let ext = st.rx.update(&h, n, clock, now);
            if Some(h.pt) == st.neg.dtmf_pt {
                if let Some(key) = st.dtmf_rx.feed(h.ts, payload) {
                    let _ = events.send(MediaEvent::Dtmf { stream: self.id, key });
                }
            }
            if st.direction.receives() {
                let p = payload.to_vec();
                st.jb.push(ext, h.ts, h.pt, p);
            }
        }
    }

    /// Próximo quadro (20 ms a 16 kHz) do áudio recebido.
    fn pull(&self, out: &mut [i16]) {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let st = &mut *st;
        if !st.direction.receives() {
            out.fill(0);
            return;
        }
        let jit = st.rx.jitter_ms(8000);
        st.jb.adapt(jit);
        let codec_pt = st.neg.pt;
        while st.pcm.len() < out.len() {
            match st.jb.pop() {
                Pop::Packet { payload, pt } if pt == codec_pt => {
                    let pcm = st.dec.decode(&payload);
                    let up = st.up.process_i16(&pcm);
                    st.last_frame = up.clone();
                    st.plc_run = 0;
                    st.pcm.extend(up);
                }
                Pop::Packet { .. } => {
                    // DTMF / ruído de conforto: silêncio do tamanho de um quadro
                    st.pcm.extend(std::iter::repeat_n(0, FRAME));
                }
                Pop::Lost => {
                    st.plc += 1;
                    st.plc_run += 1;
                    let g = 0.6f32.powi(st.plc_run as i32);
                    let lf = st.last_frame.clone();
                    st.pcm.extend(lf.iter().map(|&x| (x as f32 * g) as i16));
                }
                Pop::Empty => {
                    let missing = out.len() - st.pcm.len();
                    st.pcm.extend(std::iter::repeat_n(0, missing));
                }
            }
        }
        let n = out.len();
        for (o, v) in out.iter_mut().zip(st.pcm.drain(..n)) {
            *o = v;
        }
    }

    fn send_raw(&self, st: &mut State, pkt: Vec<u8>) {
        let data = match st.srtp_tx.as_mut() {
            Some(c) => match c.protect(&pkt) {
                Some(p) => p,
                None => return,
            },
            None => pkt,
        };
        if st.remote.port() != 0 && !st.remote.ip().is_unspecified() {
            let _ = self.sock.send_to(&data, st.remote);
        }
    }

    /// Envia um quadro (20 ms, 16 kHz) do que o outro lado deve ouvir.
    fn push(&self, frame: &[i16]) {
        let mut guard = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let st = &mut *guard;
        if !st.direction.sends() {
            return;
        }
        let step = 8 * st.neg.ptime; // relógio RTP de 8 kHz
        if st.dtmf_cur.is_none() {
            if let Some(k) = st.dtmf_q.pop_front() {
                // termina o áudio pendente e começa o evento
                st.tx_buf.clear();
                st.dtmf_cur = Some(DtmfTx {
                    code: crate::dtmf::event_code(k).unwrap_or(0),
                    start_ts: st.ts,
                    dur: 0,
                    ends: 0,
                });
            }
        }
        if let (Some(d), Some(pt)) = (st.dtmf_cur.as_mut(), st.neg.dtmf_pt) {
            let first = d.dur == 0;
            d.dur = d.dur.saturating_add(160);
            let end = d.dur >= 800; // 100 ms de tecla
            if end {
                d.ends += 1;
            }
            let payload = crate::dtmf::payload(d.code, end, 10, d.dur.min(800));
            let h = Header { pt, marker: first, seq: st.seq, ts: d.start_ts, ssrc: st.ssrc };
            st.seq = st.seq.wrapping_add(1);
            let pkt = h.write(&payload);
            st.sent_packets += 1;
            st.sent_octets += 4;
            st.win_tx_bytes += pkt.len() as u32;
            let done = d.ends >= 3;
            let next_ts = d.start_ts.wrapping_add(d.dur as u32);
            self.send_raw(st, pkt);
            if done {
                st.dtmf_cur = None;
                // pausa entre teclas
                st.ts = next_ts.wrapping_add(800);
                st.marker = true;
            }
            return;
        }
        let pcm = st.down.process_i16(frame);
        st.tx_buf.extend(pcm);
        let spp = st.neg.codec.sample_rate() as usize * st.neg.ptime as usize / 1000;
        while st.tx_buf.len() >= spp {
            let chunk: Vec<i16> = st.tx_buf.drain(..spp).collect();
            let payload = st.enc.encode(&chunk);
            let h = Header { pt: st.neg.pt, marker: st.marker, seq: st.seq, ts: st.ts, ssrc: st.ssrc };
            st.marker = false;
            st.seq = st.seq.wrapping_add(1);
            st.ts = st.ts.wrapping_add(step);
            st.sent_packets += 1;
            st.sent_octets += payload.len() as u32;
            let pkt = h.write(&payload);
            st.win_tx_bytes += pkt.len() as u32;
            self.send_raw(st, pkt);
        }
    }

    /// RTCP a cada 5 s.
    fn maybe_rtcp(&self) {
        let mut guard = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let st = &mut *guard;
        if st.last_rtcp.elapsed() < Duration::from_secs(5) {
            return;
        }
        st.last_rtcp = Instant::now();
        let sent = (st.sent_packets > 0).then_some((st.ts, st.sent_packets, st.sent_octets));
        let ssrc = st.ssrc;
        let pkt = rtp::build_report(ssrc, sent, &mut st.rx, &self.cname);
        let data = match st.srtp_tx.as_mut() {
            Some(c) => match c.protect_rtcp(&pkt) {
                Some(p) => p,
                None => return,
            },
            None => pkt,
        };
        if let (Some(sock), Some(dst)) = (self.rtcp.as_ref(), st.remote_rtcp) {
            let _ = sock.send_to(&data, dst);
        }
    }

    /// Estatística do intervalo desde a última chamada (o discador pede a cada segundo).
    pub fn stats(&self) -> MediaStats {
        let mut guard = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let st = &mut *guard;
        let now = Instant::now();
        let secs = now.duration_since(st.win_at).as_secs_f64().max(0.001);
        let expected = st.rx.expected();
        let exp_int = expected.wrapping_sub(st.win_expected) as i64;
        let rec_int = st.rx.received as i64 - st.win_received as i64;
        let loss_int = if exp_int > 0 {
            ((exp_int - rec_int).max(0) as f64 * 100.0 / exp_int as f64).min(100.0)
        } else {
            0.0
        };
        let rx_bytes = st.rx.bytes - st.win_rx_bytes;
        let tx_bytes = st.win_tx_bytes;
        st.win_expected = expected;
        st.win_received = st.rx.received;
        st.win_rx_bytes = st.rx.bytes;
        st.win_tx_bytes = 0;
        st.win_at = now;
        let jitter = st.rx.jitter_ms(8000);
        let receiving = st.direction.receives();
        let no_rtp = match st.rx.last {
            Some(t) => now.duration_since(t).as_secs_f64(),
            None => now.duration_since(st.started).as_secs_f64(),
        };
        let mos = (st.rx.received > 10 && rec_int > 0).then(|| {
            let m = comunic_core::quality::Measurement {
                rtt_ms: st.rtt_ms.unwrap_or(20.0),
                jitter_ms: jitter,
                loss_pct: loss_int,
            };
            comunic_core::quality::estimate(m, st.neg.codec.quality())
        });
        if let Some(m) = &mos {
            st.mos_sum += m.mos;
            st.mos_n += 1;
        }
        MediaStats {
            codec: st.neg.codec.label().into(),
            pt: st.neg.pt,
            srtp: st.srtp_tx.is_some(),
            local: self.sock.local_addr().map(|a| a.to_string()).unwrap_or_default(),
            remote: st.remote.to_string(),
            rx_packets: st.rx.received,
            rx_lost: st.rx.lost().max(0),
            rx_loss_pct: (loss_int * 10.0).round() / 10.0,
            rx_loss_total_pct: (st.rx.loss_pct() * 10.0).round() / 10.0,
            rx_jitter_ms: (jitter * 10.0).round() / 10.0,
            buffer_ms: st.jb.depth_ms(),
            buffer_target_ms: st.jb.target_ms,
            plc: st.plc,
            late: st.jb.late,
            tx_packets: st.sent_packets as u64,
            tx_kbps: (tx_bytes as f64 * 8.0 / secs / 1000.0 * 10.0).round() / 10.0,
            rx_kbps: (rx_bytes as f64 * 8.0 / secs / 1000.0 * 10.0).round() / 10.0,
            remote_loss_pct: st.remote_report.map(|r| (r.loss_pct * 10.0).round() / 10.0),
            remote_jitter_ms: st.remote_report.map(|r| (r.jitter_ms * 10.0).round() / 10.0),
            rtt_ms: st.rtt_ms.map(|r| r.round()),
            mos: mos.as_ref().map(|m| m.mos),
            mos_label: mos.map(|m| m.label.to_string()),
            no_rtp_s: (receiving && no_rtp >= 2.0).then_some(no_rtp.floor()),
            srtp_fail: st.srtp_fail,
            direction: st.direction,
        }
    }

    /// MOS médio da chamada (para o histórico).
    pub fn mos_avg(&self) -> Option<f64> {
        let st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (st.mos_n > 0).then(|| (st.mos_sum / st.mos_n as f64 * 100.0).round() / 100.0)
    }
}

impl Drop for MediaStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

// ───────────────────────────────────────── tons

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// Chamando (425 Hz, 1 s ligado / 4 s desligado — padrão brasileiro).
    Ringback,
    /// Ocupado (425 Hz, 250 ms / 250 ms).
    Busy,
    /// Toque de chamada recebida.
    Ring,
    /// Bipe de chamada em espera.
    Waiting,
    Dtmf(char),
}

struct ToneState {
    tone: Tone,
    n: u64,
    until: Option<Instant>,
}

impl ToneState {
    fn render(&mut self, out: &mut [i16]) {
        let tau = 2.0 * std::f32::consts::PI;
        for o in out.iter_mut() {
            let t = self.n as f32 / RATE as f32;
            let ms = (self.n * 1000 / RATE as u64) as u32;
            let v = match self.tone {
                Tone::Ringback => {
                    if ms % 5000 < 1000 {
                        (tau * 425.0 * t).sin() * 0.25
                    } else {
                        0.0
                    }
                }
                Tone::Busy => {
                    if ms % 500 < 250 {
                        (tau * 425.0 * t).sin() * 0.25
                    } else {
                        0.0
                    }
                }
                Tone::Ring => {
                    // dois bipes curtos de dois tons, a cada 3 s
                    let p = ms % 3000;
                    if p < 400 || (600..1000).contains(&p) {
                        ((tau * 784.0 * t).sin() + (tau * 1046.0 * t).sin()) * 0.22
                    } else {
                        0.0
                    }
                }
                Tone::Waiting => {
                    let p = ms % 4000;
                    if p < 120 || (300..420).contains(&p) {
                        (tau * 425.0 * t).sin() * 0.15
                    } else {
                        0.0
                    }
                }
                Tone::Dtmf(k) => match crate::dtmf::freqs(k) {
                    Some((a, b)) => ((tau * a * t).sin() + (tau * b * t).sin()) * 0.12,
                    None => 0.0,
                },
            };
            *o = (*o as f32 + v * 32767.0).clamp(-32768.0, 32767.0) as i16;
            self.n += 1;
        }
    }
}

// ───────────────────────────────────────── motor

struct EngineState {
    streams: Vec<Arc<MediaStream>>,
    tones: Vec<(String, ToneState)>,
    audio: Box<dyn AudioIo>,
    audio_on: bool,
    audio_error_at: Option<Instant>,
    audio_error: Option<String>,
    level: f32,
    /// Microfone mudo para todas as chamadas.
    mic_muted: bool,
}

pub struct Engine {
    st: Arc<Mutex<EngineState>>,
    stop: Arc<AtomicBool>,
    events: Sender<MediaEvent>,
}

impl Engine {
    pub fn new(audio: Box<dyn AudioIo>, events: Sender<MediaEvent>) -> Engine {
        let st = Arc::new(Mutex::new(EngineState {
            streams: Vec::new(),
            tones: Vec::new(),
            audio,
            audio_on: false,
            audio_error_at: None,
            audio_error: None,
            level: 0.0,
            mic_muted: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, k, ev) = (Arc::clone(&st), Arc::clone(&stop), events.clone());
        let _ = std::thread::Builder::new().name("media".into()).spawn(move || tick_loop(s, k, ev));
        Engine { st, stop, events }
    }

    pub fn events(&self) -> Sender<MediaEvent> {
        self.events.clone()
    }

    pub fn add(&self, s: Arc<MediaStream>) {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !st.streams.iter().any(|x| x.id == s.id) {
            st.streams.push(s);
        }
    }

    pub fn remove(&self, id: u64) {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        st.streams.retain(|s| {
            if s.id == id {
                s.close();
            }
            s.id != id
        });
    }

    /// Liga (ou desliga, com `None`) um tom identificado por `slot`.
    pub fn tone(&self, slot: &str, tone: Option<Tone>, duration: Option<Duration>) {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let existing = st.tones.iter().position(|(s, _)| s == slot);
        match (tone, existing) {
            (None, Some(i)) => {
                st.tones.remove(i);
            }
            (Some(t), Some(i)) if st.tones[i].1.tone == t && duration.is_none() => {}
            (Some(t), i) => {
                if let Some(i) = i {
                    st.tones.remove(i);
                }
                st.tones.push((
                    slot.into(),
                    ToneState { tone: t, n: 0, until: duration.map(|d| Instant::now() + d) },
                ));
            }
            (None, None) => {}
        }
    }

    pub fn set_audio(&self, audio: Box<dyn AudioIo>) {
        let mut st = self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = st.audio.set_active(false);
        st.audio = audio;
        st.audio_on = false;
        st.audio_error_at = None;
        st.audio_error = None;
    }

    pub fn set_mic_muted(&self, m: bool) {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mic_muted = m;
    }

    pub fn level(&self) -> f32 {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).level
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn tick_loop(st: Arc<Mutex<EngineState>>, stop: Arc<AtomicBool>, events: Sender<MediaEvent>) {
    let period = Duration::from_millis(20);
    let mut next = Instant::now() + period;
    let mut mic = vec![0i16; FRAME];
    while !stop.load(Ordering::Relaxed) {
        {
            let mut g = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let e = &mut *g;
            let now = Instant::now();
            e.tones.retain(|(_, t)| t.until.is_none_or(|u| u > now));
            let need = !e.streams.is_empty() || !e.tones.is_empty();
            if need != e.audio_on {
                let retry = e.audio_error_at.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
                if !need || retry {
                    match e.audio.set_active(need) {
                        Ok(()) => {
                            e.audio_on = need;
                            e.audio_error_at = None;
                            e.audio_error = None;
                        }
                        Err(err) => {
                            e.audio_error_at = Some(Instant::now());
                            // avisa uma vez por problema (tenta de novo a cada 5 s em silêncio)
                            if e.audio_error.as_deref() != Some(&err) {
                                e.audio_error = Some(err.clone());
                                let _ = events.send(MediaEvent::AudioError(err));
                            }
                        }
                    }
                }
            }
            if e.audio_on || !e.streams.is_empty() {
                e.audio.capture(&mut mic);
                e.level = e.audio.level();
                if e.mic_muted {
                    mic.fill(0);
                }
                let n = e.streams.len();
                let mut rx = vec![vec![0i16; FRAME]; n];
                for (i, s) in e.streams.iter().enumerate() {
                    s.pull(&mut rx[i]);
                }
                let audible: Vec<bool> =
                    e.streams.iter().map(|s| s.audible.load(Ordering::Relaxed)).collect();
                let conf: Vec<bool> = e
                    .streams
                    .iter()
                    .map(|s| s.conference.load(Ordering::Relaxed) && s.audible.load(Ordering::Relaxed))
                    .collect();
                // fone: tudo que é audível + tons
                let mut spk = vec![0i32; FRAME];
                for i in 0..n {
                    if audible[i] {
                        for (a, b) in spk.iter_mut().zip(&rx[i]) {
                            *a += *b as i32;
                        }
                    }
                }
                let mut out: Vec<i16> = spk.iter().map(|&x| x.clamp(-32768, 32767) as i16).collect();
                for (_, t) in e.tones.iter_mut() {
                    t.render(&mut out);
                }
                e.audio.play(&out);
                // para cada chamada: microfone (+ os outros da conferência)
                for (i, s) in e.streams.iter().enumerate() {
                    let mut tx = vec![0i32; FRAME];
                    if audible[i] && !s.muted.load(Ordering::Relaxed) {
                        for (a, b) in tx.iter_mut().zip(&mic) {
                            *a += *b as i32;
                        }
                    }
                    if conf[i] {
                        for j in 0..n {
                            if j != i && conf[j] {
                                for (a, b) in tx.iter_mut().zip(&rx[j]) {
                                    *a += *b as i32;
                                }
                            }
                        }
                    }
                    let tx: Vec<i16> = tx.iter().map(|&x| x.clamp(-32768, 32767) as i16).collect();
                    s.push(&tx);
                    s.maybe_rtcp();
                }
            }
        }
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
            next += period;
        } else {
            // atrasou (máquina ocupada): não tenta compensar em rajada
            next = now + period;
        }
    }
    let _ = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).audio.set_active(false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{dominant_hz, TestAudio};

    fn neg(codec: CodecId, key: Option<String>) -> Negotiated {
        Negotiated {
            codec,
            pt: codec.pt(),
            dtmf_pt: Some(101),
            remote_crypto: key.map(|k| crate::sdp::Crypto { tag: 1, suite: srtp::SUITE.into(), key: k }),
            ptime: 20,
        }
    }

    /// Dois motores (dois "telefones") trocando áudio por RTP/SRTP em localhost.
    fn exchange(codec: CodecId, secure: bool) {
        let (ta, rec_a) = TestAudio::new(440.0);
        let (tb, rec_b) = TestAudio::new(1000.0);
        let (eva, evra) = std::sync::mpsc::channel();
        let (evb, evrb) = std::sync::mpsc::channel();
        let ea = Engine::new(Box::new(ta), eva.clone());
        let eb = Engine::new(Box::new(tb), evb.clone());
        let pa = allocate((30000, 30100)).unwrap();
        let pb = allocate((30200, 30300)).unwrap();
        let (porta, portb) = (pa.port, pb.port);
        let (ka, kb) =
            if secure { (Some(srtp::new_master_key()), Some(srtp::new_master_key())) } else { (None, None) };
        let lo = |p: u16| SocketAddr::from(([127, 0, 0, 1], p));
        let sa = MediaStream::start(
            pa,
            StartParams {
                remote: lo(portb),
                remote_rtcp: None,
                neg: neg(codec, kb.clone()),
                direction: Direction::SendRecv,
                local_key: ka.clone(),
            },
            eva,
        )
        .unwrap();
        let sb = MediaStream::start(
            pb,
            StartParams {
                remote: lo(porta),
                remote_rtcp: None,
                neg: neg(codec, ka),
                direction: Direction::SendRecv,
                local_key: kb,
            },
            evb,
        )
        .unwrap();
        ea.add(Arc::clone(&sa));
        eb.add(Arc::clone(&sb));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(sa.send_dtmf("5#"));
        std::thread::sleep(Duration::from_millis(1000));
        let st = sb.stats();
        assert!(st.rx_packets > 60, "{st:?}");
        assert_eq!(st.srtp, secure);
        assert_eq!(st.srtp_fail, 0);
        // b ouviu o tom de a (440 Hz) e a ouviu o de b (1 kHz)
        let a_heard = rec_a.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let b_heard = rec_b.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let tail = |v: &Vec<i16>| v[v.len().saturating_sub(8000)..].to_vec();
        let (fa, _) = dominant_hz(&tail(&a_heard), RATE).unwrap();
        let (fb, _) = dominant_hz(&b_heard[RATE as usize / 2..RATE as usize], RATE).unwrap();
        assert!((fa - 1000.0).abs() <= 20.0, "a ouviu {fa}");
        assert!((fb - 440.0).abs() <= 20.0, "b ouviu {fb}");
        let keys: Vec<char> = evrb
            .try_iter()
            .filter_map(|e| if let MediaEvent::Dtmf { key, .. } = e { Some(key) } else { None })
            .collect();
        assert_eq!(keys, vec!['5', '#']);
        assert!(evra.try_iter().all(|e| !matches!(e, MediaEvent::AudioError(_))));
        // RTCP chegou (a cada 5 s) — não espera aqui; só confere que o MOS existe
        assert!(st.mos.is_some(), "{st:?}");
    }

    #[test]
    fn rtp_g711() {
        exchange(CodecId::Pcma, false);
    }

    #[test]
    fn srtp_g722() {
        exchange(CodecId::G722, true);
    }
}
