//! Ping contínuo: perda, jitter e MOS ao vivo.

use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use super::icmp::{echo, Echo, Options};
use crate::quality::{Codec, RttStats};
use crate::Cancel;

/// Estado do ping após cada resposta (ou perda).
#[derive(Debug, Clone, Serialize)]
pub struct PingUpdate {
    pub seq: u64,
    /// `None` = pacote perdido.
    pub rtt_ms: Option<f64>,
    pub sent: u64,
    pub received: u64,
    pub loss_pct: f64,
    pub last_ms: Option<f64>,
    pub best_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub worst_ms: Option<f64>,
    pub jitter_ms: f64,
    pub mos: Option<f64>,
    pub mos_label: Option<&'static str>,
}

fn snapshot(seq: u64, rtt_ms: Option<f64>, s: &RttStats) -> PingUpdate {
    let q = s.voice_quality(Codec::G711);
    PingUpdate {
        seq,
        rtt_ms,
        sent: s.sent,
        received: s.received,
        loss_pct: s.loss_pct(),
        last_ms: s.last_ms,
        best_ms: s.best_ms,
        avg_ms: s.avg_ms(),
        worst_ms: s.worst_ms,
        jitter_ms: s.jitter_ms,
        mos: q.as_ref().map(|q| q.mos),
        mos_label: q.map(|q| q.label),
    }
}

/// Pinga `target` a cada `interval` até `count` (ou até cancelar), avisando a cada resposta.
pub fn run(
    target: Ipv4Addr,
    interval: Duration,
    count: Option<u64>,
    cancel: &Cancel,
    mut on_update: impl FnMut(&PingUpdate),
) -> RttStats {
    let mut stats = RttStats::new();
    let mut seq = 0;
    while !cancel.is_cancelled() && count.is_none_or(|c| seq < c) {
        seq += 1;
        let t0 = Instant::now();
        let r = echo(target, Options { timeout: Duration::from_millis(1000), ..Default::default() });
        let rtt = match r {
            Echo::Reply { rtt_ms, .. } => Some(rtt_ms),
            _ => None,
        };
        stats.add(rtt);
        on_update(&snapshot(seq, rtt, &stats));
        if let Some(rest) = interval.checked_sub(t0.elapsed()) {
            sleep_cancellable(rest, cancel);
        }
    }
    stats
}

/// Série curta e rápida (bloqueante), usada por diagnósticos.
pub fn sample(target: Ipv4Addr, n: u64, interval: Duration) -> RttStats {
    run(target, interval, Some(n), &Cancel::new(), |_| {})
}

pub(crate) fn sleep_cancellable(d: Duration, cancel: &Cancel) {
    let end = Instant::now() + d;
    while !cancel.is_cancelled() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}
