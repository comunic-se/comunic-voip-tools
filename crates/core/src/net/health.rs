//! Saúde da Rede: latência, jitter e perda (ICMP), velocidade, MOS, buffer de jitter recomendado e
//! quantas chamadas simultâneas o link aguenta por codec.

use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

use super::adapters;
use super::ping;
use super::speed::{self, SpeedEvent};
use super::util::br;
use crate::quality::{estimate, jitter_buffer_ms, Codec, Measurement, RttStats};
use crate::verdict::{Finding, Level};
use crate::Cancel;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "step")]
pub enum HealthEvent {
    Ping { target: String, done: u64, total: u64 },
    Speed(SpeedEvent),
}

#[derive(Debug, Clone, Serialize)]
pub struct CodecCapacity {
    pub codec: Codec,
    pub label: &'static str,
    pub kbps: f64,
    pub calls: Option<u32>,
    pub mos: Option<f64>,
    pub mos_label: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkSample {
    pub target: String,
    pub latency_ms: Option<f64>,
    pub jitter_ms: f64,
    pub loss_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthResult {
    pub internet: LinkSample,
    pub gateway: Option<LinkSample>,
    pub download_mbps: Option<f64>,
    pub upload_mbps: Option<f64>,
    pub speed_server: Option<String>,
    pub jitter_buffer_ms: u32,
    pub codecs: Vec<CodecCapacity>,
    pub findings: Vec<Finding>,
    pub errors: Vec<String>,
}

fn sample(
    target: Ipv4Addr,
    label: &str,
    n: u64,
    cancel: &Cancel,
    on: &mut impl FnMut(HealthEvent),
) -> (LinkSample, RttStats) {
    let st = ping::run(target, Duration::from_millis(150), Some(n), cancel, |u| {
        on(HealthEvent::Ping { target: label.into(), done: u.seq, total: n })
    });
    (
        LinkSample {
            target: label.into(),
            latency_ms: st.avg_ms(),
            jitter_ms: st.jitter_ms,
            loss_pct: st.loss_pct(),
        },
        st,
    )
}

pub fn run(cancel: &Cancel, mut on: impl FnMut(HealthEvent)) -> HealthResult {
    let gw = adapters::default_adapter().and_then(|a| a.gateway);
    let gateway = gw.map(|g| sample(g, &format!("Gateway {g}"), 15, cancel, &mut on).0);
    let (internet, st) = sample(Ipv4Addr::new(1, 1, 1, 1), "Internet (1.1.1.1)", 30, cancel, &mut on);
    let sp = speed::run(cancel, Duration::from_secs(8), |e| on(HealthEvent::Speed(e)));

    let codecs = Codec::ALL
        .iter()
        .map(|&c| {
            let q = st.avg_ms().map(|avg| {
                estimate(Measurement { rtt_ms: avg, jitter_ms: st.jitter_ms, loss_pct: st.loss_pct() }, c)
            });
            CodecCapacity {
                codec: c,
                label: c.label(),
                kbps: c.kbps(),
                calls: sp.download_mbps.zip(sp.upload_mbps).map(|(d, u)| c.simultaneous_calls(d, u)),
                mos: q.as_ref().map(|q| q.mos),
                mos_label: q.map(|q| q.label),
            }
        })
        .collect();
    let jitter = internet.jitter_ms.max(gateway.as_ref().map_or(0.0, |g| g.jitter_ms));
    let mut findings = Vec::new();
    if let Some(g) = &gateway {
        if g.loss_pct >= 1.0 || g.jitter_ms >= 10.0 {
            findings.push(
                Finding::new(
                    Level::Warning,
                    "Rede local instável",
                    format!(
                        "Até o gateway: perda {}% e jitter {} ms (o normal é perto de zero).",
                        br(g.loss_pct, 1),
                        br(g.jitter_ms, 1)
                    ),
                )
                .with_action("Verifique Wi-Fi, cabo e se algum equipamento está saturando a rede local."),
            );
        }
    }
    if internet.loss_pct >= 2.0 {
        findings.push(
            Finding::new(
                Level::Critical,
                format!("Perda de {}% até a internet", br(internet.loss_pct, 1)),
                "Perda acima de 1% já corta a voz.",
            )
            .with_action("Rode o MTR para ver em qual salto a perda começa."),
        );
    }
    if internet.jitter_ms >= 30.0 {
        findings.push(Finding::new(
            Level::Warning,
            format!("Jitter alto ({} ms)", br(internet.jitter_ms, 0)),
            "Causa cortes e robotização; aumente o buffer de jitter do aparelho.",
        ));
    }
    if let Some(u) = sp.upload_mbps.filter(|u| *u < 1.0) {
        findings.push(
            Finding::new(
                Level::Warning,
                format!("Upload baixo ({} Mbps)", br(u, 2)),
                "Com upload baixo, a voz de quem fala aqui corta quando outra coisa envia dados.",
            )
            .with_action("Priorize a voz (QoS) no roteador ou aumente o plano."),
        );
    }
    if findings.is_empty() && internet.latency_ms.is_some() {
        findings.push(Finding::new(
            Level::Ok,
            "Rede saudável para voz",
            "Latência, jitter e perda dentro do esperado.",
        ));
    }
    HealthResult {
        internet,
        gateway,
        download_mbps: sp.download_mbps,
        upload_mbps: sp.upload_mbps,
        speed_server: sp.server,
        jitter_buffer_ms: jitter_buffer_ms(jitter),
        codecs,
        findings,
        errors: sp.errors,
    }
}
