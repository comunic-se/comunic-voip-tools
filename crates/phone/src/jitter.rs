//! Buffer de jitter adaptativo: reordena os pacotes pela sequência e segura alguns milissegundos
//! (proporcional ao jitter medido) antes de tocar. Pacote que não chega a tempo vira perda e o
//! tocador disfarça (repetição atenuada).

use std::collections::BTreeMap;

#[derive(Debug)]
pub enum Pop {
    /// Pacote na ordem.
    Packet { payload: Vec<u8>, pt: u8 },
    /// O pacote esperado não chegou (mas há outros depois dele).
    Lost,
    /// Nada para tocar (início, silêncio do outro lado ou rede parada).
    Empty,
}

#[derive(Debug)]
struct Slot {
    ts: u32,
    pt: u8,
    payload: Vec<u8>,
}

#[derive(Debug)]
pub struct JitterBuffer {
    slots: BTreeMap<u32, Slot>,
    /// Próxima sequência estendida a tocar.
    next: Option<u32>,
    buffering: bool,
    /// Atraso alvo (ms).
    pub target_ms: u32,
    pub min_ms: u32,
    pub max_ms: u32,
    /// Pacotes que chegaram depois da hora (descartados).
    pub late: u64,
    /// Pacotes descartados para recuperar atraso.
    pub dropped: u64,
    /// Ms por pacote (do último pacote observado).
    frame_ms: u32,
}

impl Default for JitterBuffer {
    fn default() -> Self {
        Self::new(40, 20, 300)
    }
}

impl JitterBuffer {
    pub fn new(target_ms: u32, min_ms: u32, max_ms: u32) -> Self {
        JitterBuffer {
            slots: BTreeMap::new(),
            next: None,
            buffering: true,
            target_ms,
            min_ms,
            max_ms,
            late: 0,
            dropped: 0,
            frame_ms: 20,
        }
    }

    /// Ajusta o alvo pelo jitter medido (3× o jitter, em múltiplos de 10 ms).
    pub fn adapt(&mut self, jitter_ms: f64) {
        let t = comunic_core::quality::jitter_buffer_ms(jitter_ms) + 20;
        self.target_ms = t.clamp(self.min_ms, self.max_ms);
    }

    /// Quanto áudio (ms) está guardado, pelo relógio RTP de 8 kHz.
    pub fn depth_ms(&self) -> u32 {
        match (self.slots.first_key_value(), self.slots.last_key_value()) {
            (Some((_, a)), Some((_, b))) => b.ts.wrapping_sub(a.ts) / 8 + self.frame_ms,
            _ => 0,
        }
    }

    pub fn push(&mut self, ext_seq: u32, ts: u32, pt: u8, payload: Vec<u8>) {
        if let Some(n) = self.next {
            if ext_seq < n {
                self.late += 1;
                return;
            }
            // salto grande (o outro lado reiniciou a sequência): recomeça
            if ext_seq - n > 500 {
                self.reset();
            }
        }
        if payload.is_empty() {
            return;
        }
        self.slots.insert(ext_seq, Slot { ts, pt, payload });
        if self.slots.len() >= 2 {
            let mut it = self.slots.iter().rev();
            if let (Some((sa, a)), Some((sb, b))) = (it.next(), it.next()) {
                let span = sa - sb;
                if let Some(ms) = (a.ts.wrapping_sub(b.ts) / 8).checked_div(span) {
                    if (10..=60).contains(&ms) {
                        self.frame_ms = ms;
                    }
                }
            }
        }
        // excesso: descarta o mais antigo para não acumular atraso
        while self.depth_ms() > self.max_ms + self.frame_ms && self.slots.len() > 1 {
            if let Some((k, _)) = self.slots.pop_first() {
                self.next = Some(k + 1);
                self.dropped += 1;
            }
        }
    }

    pub fn reset(&mut self) {
        self.slots.clear();
        self.next = None;
        self.buffering = true;
    }

    pub fn pop(&mut self) -> Pop {
        if self.buffering {
            if self.slots.is_empty() || self.depth_ms() < self.target_ms {
                return Pop::Empty;
            }
            self.buffering = false;
            if self.next.is_none_or(|n| self.slots.first_key_value().is_some_and(|(k, _)| *k > n + 50)) {
                self.next = self.slots.first_key_value().map(|(k, _)| *k);
            }
        }
        let Some(n) = self.next else { return Pop::Empty };
        // muito acima do alvo (rajada depois de um travamento): pula um pacote
        if self.depth_ms() > self.target_ms * 2 + 60 && self.slots.len() > 2 {
            if let Some((k, _)) = self.slots.pop_first() {
                self.dropped += 1;
                self.next = Some(k + 1);
            }
        }
        let n = self.next.unwrap_or(n);
        if let Some(s) = self.slots.remove(&n) {
            self.next = Some(n + 1);
            return Pop::Packet { payload: s.payload, pt: s.pt };
        }
        if self.slots.is_empty() {
            self.buffering = true;
            return Pop::Empty;
        }
        self.next = Some(n + 1);
        Pop::Lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorders_and_detects_loss() {
        let mut j = JitterBuffer::new(80, 20, 300);
        let order = [0u32, 2, 1, 3, 5, 6, 7];
        for s in order {
            j.push(s, s * 160, 0, vec![s as u8]);
        }
        let mut got = Vec::new();
        for _ in 0..8 {
            match j.pop() {
                Pop::Packet { payload, .. } => got.push(payload[0] as i32),
                Pop::Lost => got.push(-1),
                Pop::Empty => got.push(-2),
            }
        }
        assert_eq!(got, vec![0, 1, 2, 3, -1, 5, 6, 7]);
        assert!(matches!(j.pop(), Pop::Empty));
        // atrasado
        j.push(4, 640, 0, vec![4]);
        assert_eq!(j.late, 1);
    }

    #[test]
    fn waits_for_target() {
        let mut j = JitterBuffer::new(60, 20, 300);
        j.push(10, 1600, 0, vec![1]);
        assert!(matches!(j.pop(), Pop::Empty));
        j.push(11, 1760, 0, vec![1]);
        assert!(matches!(j.pop(), Pop::Empty));
        j.push(12, 1920, 0, vec![1]);
        assert!(matches!(j.pop(), Pop::Packet { .. }));
    }
}
