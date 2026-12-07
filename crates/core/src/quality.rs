//! Estatísticas de latência e qualidade de voz estimada (MOS / fator R do E-model, ITU-T G.107).
//!
//! Portado da 2.0 (`core/quality.py`) com duas melhorias:
//! * o atraso usa a fórmula do E-model (Id), não uma aproximação por trechos;
//! * a degradação por perda depende do codec (Ie e Bpl da ITU-T G.113).

use crate::{tr, trf};
use serde::{Deserialize, Serialize};

use crate::verdict::{Finding, Level};

/// Acumula RTTs de um ping/teste e calcula perda, média, extremos e jitter.
///
/// O jitter é a média móvel de |Δ| entre respostas consecutivas, suavizada por 1/16 (RFC 3550),
/// igual à 2.0.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RttStats {
    pub sent: u64,
    pub received: u64,
    pub last_ms: Option<f64>,
    pub best_ms: Option<f64>,
    pub worst_ms: Option<f64>,
    pub jitter_ms: f64,
    total_ms: f64,
}

impl RttStats {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra uma tentativa: `Some(rtt)` se respondeu, `None` se perdeu.
    pub fn add(&mut self, rtt_ms: Option<f64>) {
        self.sent += 1;
        let Some(rtt) = rtt_ms else { return };
        self.received += 1;
        if let Some(last) = self.last_ms {
            let d = (rtt - last).abs();
            self.jitter_ms += (d - self.jitter_ms) / 16.0;
        }
        self.last_ms = Some(rtt);
        self.best_ms = Some(self.best_ms.map_or(rtt, |b| b.min(rtt)));
        self.worst_ms = Some(self.worst_ms.map_or(rtt, |w| w.max(rtt)));
        self.total_ms += rtt;
    }

    pub fn loss_pct(&self) -> f64 {
        if self.sent == 0 {
            0.0
        } else {
            100.0 * (self.sent - self.received) as f64 / self.sent as f64
        }
    }

    pub fn avg_ms(&self) -> Option<f64> {
        (self.received > 0).then(|| self.total_ms / self.received as f64)
    }

    /// Qualidade de voz estimada com o codec informado.
    pub fn voice_quality(&self, codec: Codec) -> Option<VoiceQuality> {
        self.avg_ms().map(|avg| {
            estimate(Measurement { rtt_ms: avg, jitter_ms: self.jitter_ms, loss_pct: self.loss_pct() }, codec)
        })
    }
}

/// Codec de áudio: qualidade estimada e banda por chamada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    /// G.711 (PCMA/PCMU) com ocultação de perda (PLC).
    #[default]
    G711,
    /// G.722 (banda larga, HD Voice).
    G722,
    /// G.729 / G.729A.
    G729,
    /// Opus (~24 kbit/s de áudio).
    Opus,
}

impl Codec {
    pub const ALL: [Codec; 4] = [Codec::G711, Codec::G722, Codec::G729, Codec::Opus];

    /// (Ie, Bpl) — degradação do equipamento e robustez à perda, ITU-T G.113.
    /// G.722 e Opus são banda larga; aqui entram na escala de banda estreita (estimativa conservadora).
    fn impairment(self) -> (f64, f64) {
        match self {
            Codec::G711 | Codec::G722 => (0.0, 25.1),
            Codec::G729 => (11.0, 19.0),
            Codec::Opus => (0.0, 30.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Codec::G711 => "G.711",
            Codec::G722 => "G.722",
            Codec::G729 => "G.729",
            Codec::Opus => "Opus",
        }
    }

    /// Banda por chamada, por sentido (IP + UDP + RTP, pacotes de 20 ms, sem VAD).
    pub fn kbps(self) -> f64 {
        match self {
            Codec::G711 | Codec::G722 => 87.2,
            Codec::G729 => 31.2,
            Codec::Opus => 40.0,
        }
    }

    /// Chamadas simultâneas que o link aguenta, reservando 20% para o resto do tráfego.
    pub fn simultaneous_calls(self, download_mbps: f64, upload_mbps: f64) -> u32 {
        let usable_kbps = download_mbps.min(upload_mbps).max(0.0) * 1000.0 * 0.8;
        (usable_kbps / self.kbps()).floor() as u32
    }
}

/// Buffer de jitter recomendado: ~3× o jitter, mínimo 20 ms, em passos de 10 ms (igual à 2.0).
pub fn jitter_buffer_ms(jitter_ms: f64) -> u32 {
    ((jitter_ms.max(0.0) * 3.0 / 10.0).ceil() as u32 * 10).max(20)
}

/// Medição de rede usada na estimativa.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    /// Tempo de ida e volta médio (ms).
    pub rtt_ms: f64,
    pub jitter_ms: f64,
    /// Perda de pacotes (0–100).
    pub loss_pct: f64,
}

/// Resultado da estimativa.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceQuality {
    pub codec: Codec,
    /// Fator R (0–100).
    pub r_factor: f64,
    /// MOS estimado (1,0–4,5).
    pub mos: f64,
    /// "Excelente", "Boa", "Aceitável", "Ruim" ou "Péssima".
    pub label: &'static str,
    pub finding: Finding,
}

/// Estima o MOS pelo E-model simplificado.
///
/// Atraso efetivo (boca a ouvido) = RTT/2 + 2 × jitter (buffer) + 10 ms (codec), como na 2.0.
pub fn estimate(m: Measurement, codec: Codec) -> VoiceQuality {
    let ta = (m.rtt_ms / 2.0 + 2.0 * m.jitter_ms.max(0.0) + 10.0).max(0.0);
    let id = 0.024 * ta + if ta > 177.3 { 0.11 * (ta - 177.3) } else { 0.0 };
    let (ie, bpl) = codec.impairment();
    let ppl = m.loss_pct.clamp(0.0, 100.0);
    let ie_eff = ie + (95.0 - ie) * ppl / (ppl + bpl);
    let r = (93.2 - id - ie_eff).clamp(0.0, 100.0);
    let mos = (1.0 + 0.035 * r + 7e-6 * r * (r - 60.0) * (100.0 - r)).clamp(1.0, 4.5);
    let label = mos_label(mos);
    VoiceQuality { codec, r_factor: round1(r), mos: round2(mos), label, finding: finding(mos, codec) }
}

/// Faixas de MOS usadas em toda a interface (iguais à 2.0).
pub fn mos_label(mos: f64) -> &'static str {
    match mos {
        m if m >= 4.3 => tr!("Excelente", "Excellent", "优秀"),
        m if m >= 4.0 => tr!("Boa", "Good", "良好"),
        m if m >= 3.6 => tr!("Aceitável", "Fair", "一般"),
        m if m >= 3.1 => tr!("Ruim", "Poor", "差"),
        _ => tr!("Péssima", "Bad", "很差"),
    }
}

fn finding(mos: f64, codec: Codec) -> Finding {
    let mos_txt = format!("{mos:.1}").replace('.', ",");
    let title = trf!(
        "Qualidade de voz {} (MOS {mos_txt})",
        "Voice quality {} (MOS {mos_txt})",
        "语音质量{}（MOS {mos_txt}）",
        mos_label(mos).to_lowercase()
    );
    let c = codec.label();
    if mos >= 4.0 {
        Finding::new(
            Level::Ok,
            title,
            trf!(
                "Chamadas em {c} devem soar limpas.",
                "Calls on {c} should sound clean.",
                "使用 {c} 的通话应清晰无杂音。"
            ),
        )
    } else if mos >= 3.6 {
        Finding::new(
            Level::Warning,
            title,
            trf!(
                "Chamadas em {c} funcionam, mas podem ter cortes curtos ou atraso perceptível.",
                "Calls on {c} work, but may have short dropouts or noticeable delay.",
                "使用 {c} 的通话可用，但可能有短暂断续或明显延迟。"
            ),
        )
        .with_action(tr!(
            "Verifique jitter e perda no MTR e se há tráfego concorrente no link.",
            "Check jitter and loss in the MTR and whether there is competing traffic on the link.",
            "在 MTR 中检查抖动和丢包，并确认链路上是否有其他流量竞争。"
        ))
    } else {
        Finding::new(
            Level::Critical,
            title,
            trf!("Chamadas em {c} terão cortes, robotização ou atraso que atrapalha a conversa.", "Calls on {c} will have dropouts, robotic voice or delay that gets in the way of the conversation.", "使用 {c} 的通话会出现断续、机械音或影响交谈的延迟。"),
        )
        .with_action(
            tr!("Rode o MTR para achar onde está a perda ou o atraso e priorize a voz (QoS) no roteador.", "Run the MTR to find where the loss or delay is and prioritize voice (QoS) on the router.", "运行 MTR 找出丢包或延迟出现的位置，并在路由器上为语音设置优先级（QoS）。"),
        )
    }
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(rtt: f64, jitter: f64, loss: f64) -> Measurement {
        Measurement { rtt_ms: rtt, jitter_ms: jitter, loss_pct: loss }
    }

    #[test]
    fn perfect_link_is_excellent() {
        let q = estimate(m(20.0, 1.0, 0.0), Codec::G711);
        assert!(q.mos >= 4.3, "{q:?}");
        assert_eq!(q.label, "Excelente");
        assert_eq!(q.finding.level, Level::Ok);
    }

    #[test]
    fn loss_hurts_more_than_latency() {
        let lossy = estimate(m(40.0, 2.0, 5.0), Codec::G711);
        let slow = estimate(m(120.0, 2.0, 0.0), Codec::G711);
        assert!(lossy.mos < slow.mos);
    }

    #[test]
    fn g729_scores_below_g711() {
        let a = estimate(m(40.0, 3.0, 1.0), Codec::G711);
        let b = estimate(m(40.0, 3.0, 1.0), Codec::G729);
        assert!(b.mos < a.mos);
    }

    #[test]
    fn calls_and_buffer() {
        assert_eq!(Codec::G711.simultaneous_calls(100.0, 10.0), 91);
        assert_eq!(Codec::G729.simultaneous_calls(100.0, 10.0), 256);
        assert_eq!(jitter_buffer_ms(2.0), 20);
        assert_eq!(jitter_buffer_ms(12.0), 40);
    }

    #[test]
    fn terrible_link_is_critical() {
        let q = estimate(m(600.0, 80.0, 15.0), Codec::G711);
        assert_eq!(q.finding.level, Level::Critical);
        assert!(q.mos < 3.1);
    }

    #[test]
    fn stats_follow_rfc3550_smoothing() {
        let mut s = RttStats::new();
        for r in [Some(10.0), Some(26.0), None, Some(10.0)] {
            s.add(r);
        }
        assert_eq!(s.sent, 4);
        assert_eq!(s.received, 3);
        assert!((s.loss_pct() - 25.0).abs() < 1e-9);
        assert_eq!(s.best_ms, Some(10.0));
        assert_eq!(s.worst_ms, Some(26.0));
        // 16/16 = 1,0 ; depois 1 + (16 - 1)/16 = 1,9375
        assert!((s.jitter_ms - 1.9375).abs() < 1e-9);
        assert!(s.voice_quality(Codec::G711).is_some());
    }
}
