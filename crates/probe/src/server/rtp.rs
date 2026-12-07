//! Estatísticas de um fluxo RTP recebido (sentido computador → servidor), no estilo da RFC 3550.

use crate::wire::{Stats, DSCP_EF};

/// Relógio RTP do teste: 8 kHz (G.711) = 125 µs por tique.
const US_PER_TICK: i64 = 125;

#[derive(Debug, Clone)]
pub struct Flow {
    ssrc: u32,
    /// Maior número de sequência estendido visto.
    max_ext: u64,
    base_ext: u64,
    received: u32,
    duplicates: u32,
    reordered: u32,
    /// Janela dos últimos números vistos (para detectar duplicados).
    seen: Vec<u64>,
    last_transit: Option<i64>,
    jitter_us: f64,
    last_tos: u8,
    ef: u32,
    other: u32,
}

const SEEN_WINDOW: usize = 512;

impl Flow {
    pub fn new(ssrc: u32, seq: u16) -> Self {
        Self {
            ssrc,
            max_ext: seq as u64,
            base_ext: seq as u64,
            received: 0,
            duplicates: 0,
            reordered: 0,
            seen: Vec::with_capacity(SEEN_WINDOW),
            last_transit: None,
            jitter_us: 0.0,
            last_tos: 255,
            ef: 0,
            other: 0,
        }
    }

    /// Número de sequência estendido mais provável para `seq`.
    fn extend(&self, seq: u16) -> u64 {
        let max_seq = (self.max_ext & 0xffff) as u16;
        let delta = seq.wrapping_sub(max_seq) as i16 as i64;
        (self.max_ext as i64 + delta).max(0) as u64
    }

    /// Registra um pacote. `arrival_us` = hora de chegada; `tos` = byte TOS (None se o sistema não informa).
    /// Devolve quantos pacotes (sem duplicados) já chegaram.
    pub fn add(&mut self, seq: u16, timestamp: u32, arrival_us: u64, tos: Option<u8>) -> u32 {
        let ext = self.extend(seq);
        if self.seen.contains(&ext) {
            self.duplicates += 1;
            return self.received;
        }
        if self.seen.len() == SEEN_WINDOW {
            self.seen.remove(0);
        }
        self.seen.push(ext);
        if ext > self.max_ext {
            self.max_ext = ext;
        } else if self.received > 0 {
            self.reordered += 1;
        }
        self.base_ext = self.base_ext.min(ext);
        self.received += 1;

        let transit = arrival_us as i64 - timestamp as i64 * US_PER_TICK;
        if let Some(last) = self.last_transit {
            // diferença entre pacotes; o salto de 32 bits do timestamp vira um valor enorme e é ignorado
            let d = (transit - last).abs();
            if d < 10_000_000 {
                self.jitter_us += (d as f64 - self.jitter_us) / 16.0;
            }
        }
        self.last_transit = Some(transit);

        if let Some(t) = tos {
            self.last_tos = t;
            if t >> 2 == DSCP_EF {
                self.ef += 1;
            } else {
                self.other += 1;
            }
        }
        self.received
    }

    pub fn stats(&self) -> Stats {
        Stats {
            ssrc: self.ssrc,
            received: self.received,
            expected: (self.max_ext - self.base_ext + 1).min(u32::MAX as u64) as u32,
            duplicates: self.duplicates,
            reordered: self.reordered,
            jitter_us: self.jitter_us.round() as u32,
            last_tos: self.last_tos,
            ef_packets: self.ef,
            other_packets: self.other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_loss_and_reorder() {
        let mut f = Flow::new(1, 100);
        // 100..110 sem o 105, e o 103 chega depois do 104
        for (i, s) in [100u16, 101, 102, 104, 103, 106, 107, 108, 109].iter().enumerate() {
            f.add(*s, *s as u32 * 160, 1_000_000 + i as u64 * 20_000, Some(0xb8));
        }
        let s = f.stats();
        assert_eq!(s.received, 9);
        assert_eq!(s.expected, 10);
        assert_eq!(s.reordered, 1);
        assert_eq!(s.ef_packets, 9);
        assert_eq!(s.last_tos >> 2, 46);
    }

    #[test]
    fn handles_wraparound_and_duplicates() {
        let mut f = Flow::new(1, 65534);
        for s in [65534u16, 65535, 0, 1, 1] {
            f.add(s, 0, 0, None);
        }
        let s = f.stats();
        assert_eq!(s.received, 4);
        assert_eq!(s.expected, 4);
        assert_eq!(s.duplicates, 1);
        assert_eq!(s.last_tos, 255);
    }

    #[test]
    fn steady_stream_has_no_jitter_and_bumpy_has() {
        let mut f = Flow::new(1, 0);
        for i in 0..50u32 {
            f.add(i as u16, i * 160, i as u64 * 20_000, None);
        }
        assert_eq!(f.stats().jitter_us, 0);
        let mut g = Flow::new(1, 0);
        for i in 0..200u32 {
            let wobble = if i % 2 == 0 { 0 } else { 8_000 };
            g.add(i as u16, i * 160, i as u64 * 20_000 + wobble, None);
        }
        // |D| = 8 ms a cada pacote → jitter converge para 8000 µs
        assert!((7_500..=8_000).contains(&g.stats().jitter_us), "{}", g.stats().jitter_us);
    }
}
