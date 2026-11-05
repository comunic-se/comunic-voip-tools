//! RTP (RFC 3550): cabeçalho, estatística de recepção (perda, jitter) e RTCP SR/RR para medir o
//! RTT e saber como o outro lado está recebendo o nosso áudio.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub pt: u8,
    pub marker: bool,
    pub seq: u16,
    pub ts: u32,
    pub ssrc: u32,
}

impl Header {
    pub fn write(&self, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(12 + payload.len() + 10);
        v.push(0x80);
        v.push((self.pt & 0x7F) | if self.marker { 0x80 } else { 0 });
        v.extend_from_slice(&self.seq.to_be_bytes());
        v.extend_from_slice(&self.ts.to_be_bytes());
        v.extend_from_slice(&self.ssrc.to_be_bytes());
        v.extend_from_slice(payload);
        v
    }
}

/// Tamanho do cabeçalho (com CSRC e extensão), para o SRTP saber onde começa o payload.
pub fn header_len(b: &[u8]) -> Option<usize> {
    if b.len() < 12 || b[0] >> 6 != 2 {
        return None;
    }
    let cc = (b[0] & 0x0F) as usize;
    let mut n = 12 + cc * 4;
    if b[0] & 0x10 != 0 {
        if b.len() < n + 4 {
            return None;
        }
        let words = u16::from_be_bytes([b[n + 2], b[n + 3]]) as usize;
        n += 4 + words * 4;
    }
    (b.len() >= n).then_some(n)
}

/// Cabeçalho e payload (sem padding).
pub fn parse(b: &[u8]) -> Option<(Header, &[u8])> {
    let n = header_len(b)?;
    let mut end = b.len();
    if b[0] & 0x20 != 0 {
        let pad = *b.last()? as usize;
        if pad == 0 || pad > end - n {
            return None;
        }
        end -= pad;
    }
    let h = Header {
        pt: b[1] & 0x7F,
        marker: b[1] & 0x80 != 0,
        seq: u16::from_be_bytes([b[2], b[3]]),
        ts: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        ssrc: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
    };
    Some((h, &b[n..end]))
}

/// É RTCP (PT 200–204) e não RTP — para portas com rtcp-mux.
pub fn is_rtcp(b: &[u8]) -> bool {
    b.len() >= 8 && b[0] >> 6 == 2 && (200..=204).contains(&b[1])
}

// ───────────────────────────────────────── recepção

/// Estatística de recepção conforme o apêndice A da RFC 3550.
#[derive(Debug, Clone, Default)]
pub struct RxStats {
    pub ssrc: Option<u32>,
    base_seq: u32,
    max_seq: u16,
    cycles: u32,
    pub received: u64,
    pub bytes: u64,
    /// Jitter interarrival em unidades do relógio RTP (×16, como na RFC).
    jitter_q4: u32,
    transit: Option<i64>,
    // para o relatório RTCP (intervalo)
    expected_prior: u32,
    received_prior: u64,
    /// Instante do último pacote.
    pub last: Option<Instant>,
    pub started: Option<Instant>,
    /// Último SR recebido: (NTP do meio, instante local).
    pub last_sr: Option<(u32, Instant)>,
}

impl RxStats {
    /// Registra um pacote. `clock` = Hz do relógio RTP. Devolve o número de sequência estendido.
    pub fn update(&mut self, h: &Header, len: usize, clock: u32, now: Instant) -> u32 {
        if self.ssrc != Some(h.ssrc) {
            *self = RxStats {
                ssrc: Some(h.ssrc),
                base_seq: h.seq as u32,
                max_seq: h.seq,
                started: Some(now),
                ..Default::default()
            };
        }
        let delta = h.seq.wrapping_sub(self.max_seq);
        if self.received > 0 && delta != 0 && delta < 0x8000 {
            if h.seq < self.max_seq {
                self.cycles += 1 << 16;
            }
            self.max_seq = h.seq;
        }
        self.received += 1;
        self.bytes += len as u64;
        let start = *self.started.get_or_insert(now);
        let arrival = (now.duration_since(start).as_secs_f64() * clock as f64) as i64;
        let transit = arrival - h.ts as i64;
        if let Some(prev) = self.transit {
            let d = (transit - prev).unsigned_abs().min(u32::MAX as u64 / 32) as u32;
            // J += (|D| - J) / 16, em ponto fixo ×16
            self.jitter_q4 = (self.jitter_q4 as i64 + d as i64 - ((self.jitter_q4 as i64 + 8) >> 4)) as u32;
        }
        self.transit = Some(transit);
        self.last = Some(now);
        // pacote atrasado conta para trás a partir do maior já visto
        let d = h.seq.wrapping_sub(self.max_seq) as i16 as i64;
        (self.extended_max() as i64 + d) as u32
    }

    pub fn extended_max(&self) -> u32 {
        self.cycles + self.max_seq as u32
    }
    pub fn expected(&self) -> u32 {
        if self.ssrc.is_none() {
            return 0;
        }
        self.extended_max().wrapping_sub(self.base_seq) + 1
    }
    pub fn lost(&self) -> i64 {
        self.expected() as i64 - self.received as i64
    }
    /// Jitter em ms.
    pub fn jitter_ms(&self, clock: u32) -> f64 {
        (self.jitter_q4 >> 4) as f64 * 1000.0 / clock as f64
    }
    pub fn jitter_units(&self) -> u32 {
        self.jitter_q4 >> 4
    }
    pub fn loss_pct(&self) -> f64 {
        let e = self.expected();
        if e == 0 {
            0.0
        } else {
            (self.lost().max(0) as f64 * 100.0 / e as f64).min(100.0)
        }
    }

    /// Fração perdida desde o último relatório (0–255) e perda acumulada (24 bits).
    fn report_block(&mut self) -> (u8, u32) {
        let expected = self.expected();
        let exp_int = expected.wrapping_sub(self.expected_prior);
        self.expected_prior = expected;
        let rec_int = (self.received - self.received_prior) as i64;
        self.received_prior = self.received;
        let lost_int = exp_int as i64 - rec_int;
        let fraction =
            if exp_int == 0 || lost_int <= 0 { 0 } else { ((lost_int << 8) / exp_int as i64).min(255) as u8 };
        let cum = self.lost().clamp(-0x80_0000, 0x7F_FFFF) as u32 & 0xFF_FFFF;
        (fraction, cum)
    }
}

// ───────────────────────────────────────── RTCP

/// NTP de 64 bits do relógio do sistema.
pub fn ntp_now() -> u64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() + 2_208_988_800;
    let frac = ((d.subsec_nanos() as u64) << 32) / 1_000_000_000;
    (secs << 32) | frac
}

/// Relatório recebido do outro lado sobre o nosso fluxo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RemoteReport {
    /// Perda que o outro lado viu no que enviamos (%), último intervalo.
    pub loss_pct: f64,
    pub cum_lost: i64,
    /// Jitter visto pelo outro lado (ms).
    pub jitter_ms: f64,
    /// RTT calculado pelo LSR/DLSR (ms).
    pub rtt_ms: Option<f64>,
}

/// Monta um SR (quando enviamos áudio) com um bloco de recepção, seguido do SDES CNAME.
pub fn build_report(ssrc: u32, sent: Option<(u32, u32, u32)>, rx: &mut RxStats, cname: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(80);
    let has_block = rx.ssrc.is_some();
    let rc = has_block as u8;
    let ntp = ntp_now();
    match sent {
        Some((rtp_ts, packets, octets)) => {
            let words = 6 + 6 * rc as u16;
            v.extend_from_slice(&[0x80 | rc, 200]);
            v.extend_from_slice(&words.to_be_bytes());
            v.extend_from_slice(&ssrc.to_be_bytes());
            v.extend_from_slice(&ntp.to_be_bytes());
            v.extend_from_slice(&rtp_ts.to_be_bytes());
            v.extend_from_slice(&packets.to_be_bytes());
            v.extend_from_slice(&octets.to_be_bytes());
        }
        None => {
            let words = 1 + 6 * rc as u16;
            v.extend_from_slice(&[0x80 | rc, 201]);
            v.extend_from_slice(&words.to_be_bytes());
            v.extend_from_slice(&ssrc.to_be_bytes());
        }
    }
    if has_block {
        let (fraction, cum) = rx.report_block();
        v.extend_from_slice(&rx.ssrc.unwrap_or(0).to_be_bytes());
        v.push(fraction);
        v.extend_from_slice(&cum.to_be_bytes()[1..]);
        v.extend_from_slice(&rx.extended_max().to_be_bytes());
        v.extend_from_slice(&rx.jitter_units().to_be_bytes());
        let (lsr, dlsr) = match rx.last_sr {
            Some((mid, at)) => (mid, (at.elapsed().as_secs_f64() * 65536.0) as u32),
            None => (0, 0),
        };
        v.extend_from_slice(&lsr.to_be_bytes());
        v.extend_from_slice(&dlsr.to_be_bytes());
    }
    // SDES com CNAME
    let name = cname.as_bytes();
    let name = &name[..name.len().min(255)];
    let item_len = 2 + name.len();
    let chunk = 4 + item_len + 1; // ssrc + item + END
    let padded = chunk.div_ceil(4) * 4;
    v.extend_from_slice(&[0x81, 202]);
    v.extend_from_slice(&((padded / 4) as u16).to_be_bytes());
    v.extend_from_slice(&ssrc.to_be_bytes());
    v.push(1);
    v.push(name.len() as u8);
    v.extend_from_slice(name);
    v.resize(v.len() + padded - (4 + item_len), 0);
    v
}

/// Lê um pacote RTCP composto: registra o SR do outro lado e devolve o bloco sobre o nosso SSRC.
pub fn parse_rtcp(
    b: &[u8],
    our_ssrc: u32,
    rx: &mut RxStats,
    now: Instant,
    clock: u32,
) -> Option<RemoteReport> {
    let mut i = 0;
    let mut out = None;
    while i + 4 <= b.len() {
        let rc = (b[i] & 0x1F) as usize;
        let pt = b[i + 1];
        let len = (u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize + 1) * 4;
        if i + len > b.len() {
            break;
        }
        let p = &b[i..i + len];
        let blocks = match pt {
            200 if p.len() >= 28 => {
                let ntp = u64::from_be_bytes(p[8..16].try_into().ok()?);
                rx.last_sr = Some(((ntp >> 16) as u32, now));
                Some(28)
            }
            201 if p.len() >= 8 => Some(8),
            _ => None,
        };
        if let Some(off) = blocks {
            for k in 0..rc {
                let o = off + k * 24;
                if o + 24 > p.len() {
                    break;
                }
                let bl = &p[o..o + 24];
                if u32::from_be_bytes(bl[0..4].try_into().ok()?) != our_ssrc {
                    continue;
                }
                let fraction = bl[4];
                let cum = i32::from_be_bytes([if bl[5] & 0x80 != 0 { 0xFF } else { 0 }, bl[5], bl[6], bl[7]]);
                let jitter = u32::from_be_bytes(bl[12..16].try_into().ok()?);
                let lsr = u32::from_be_bytes(bl[16..20].try_into().ok()?);
                let dlsr = u32::from_be_bytes(bl[20..24].try_into().ok()?);
                let rtt_ms = (lsr != 0).then(|| {
                    let a = (ntp_now() >> 16) as u32;
                    let r = a.wrapping_sub(lsr).wrapping_sub(dlsr);
                    r as f64 * 1000.0 / 65536.0
                });
                out = Some(RemoteReport {
                    loss_pct: fraction as f64 * 100.0 / 256.0,
                    cum_lost: cum as i64,
                    jitter_ms: jitter as f64 * 1000.0 / clock as f64,
                    rtt_ms: rtt_ms.filter(|r| *r < 10_000.0),
                });
            }
        }
        i += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn header_roundtrip() {
        let h = Header { pt: 8, marker: true, seq: 65535, ts: 0xDEAD_BEEF, ssrc: 42 };
        let b = h.write(&[1, 2, 3]);
        let (g, p) = parse(&b).unwrap();
        assert_eq!(g, h);
        assert_eq!(p, &[1, 2, 3]);
    }

    #[test]
    fn stats_loss_and_wrap() {
        let mut s = RxStats::default();
        let t0 = Instant::now();
        let mut seq: u16 = 65530;
        for i in 0..20u32 {
            if i == 10 || i == 11 {
                seq = seq.wrapping_add(1);
                continue; // dois perdidos, atravessando o limite de 16 bits
            }
            let h = Header { pt: 0, marker: false, seq, ts: i * 160, ssrc: 7 };
            s.update(&h, 172, 8000, t0 + Duration::from_millis(i as u64 * 20));
            seq = seq.wrapping_add(1);
        }
        assert_eq!(s.expected(), 20);
        assert_eq!(s.lost(), 2);
        assert!((s.loss_pct() - 10.0).abs() < 0.01);
        assert!(s.jitter_ms(8000) < 1.0);
    }

    #[test]
    fn rtcp_roundtrip() {
        let mut a = RxStats::default();
        let mut b = RxStats::default();
        let t0 = Instant::now();
        for i in 0..50u16 {
            if i % 10 == 3 {
                continue;
            }
            let h = Header { pt: 0, marker: false, seq: i, ts: i as u32 * 160, ssrc: 111 };
            b.update(&h, 172, 8000, t0);
        }
        // b recebe de "111" (a) e manda SR para a
        let sr = build_report(222, Some((0, 10, 1600)), &mut b, "teste");
        let r = parse_rtcp(&sr, 111, &mut a, Instant::now(), 8000).unwrap();
        assert!((r.loss_pct - 10.0).abs() < 1.0, "{r:?}");
        assert_eq!(r.cum_lost, 5);
        assert!(a.last_sr.is_some());
    }
}
