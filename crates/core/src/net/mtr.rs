//! MTR (traceroute contínuo) no estilo WinMTR: todos os saltos testados em paralelo a cada rodada,
//! com perda, latência e jitter por salto e uma interpretação automática para o técnico.

use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::icmp::{echo, Echo, Options};
use super::ping::sleep_cancellable;
use super::util::br;
use crate::quality::RttStats;
use crate::verdict::{Finding, Level};
use crate::Cancel;

#[derive(Debug, Clone, Serialize)]
pub struct Hop {
    pub ttl: u8,
    pub addr: Option<Ipv4Addr>,
    pub host: Option<String>,
    pub sent: u64,
    pub received: u64,
    pub loss_pct: f64,
    pub last_ms: Option<f64>,
    pub best_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub worst_ms: Option<f64>,
    pub jitter_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MtrSnapshot {
    pub target: Ipv4Addr,
    pub round: u64,
    /// O destino respondeu em algum salto.
    pub reached: bool,
    pub hops: Vec<Hop>,
    pub findings: Vec<Finding>,
}

#[derive(Default)]
struct HopState {
    addr: Option<Ipv4Addr>,
    stats: RttStats,
}

/// Roda até cancelar, avisando ao fim de cada rodada.
pub fn run(
    target: Ipv4Addr,
    max_hops: u8,
    interval: Duration,
    cancel: &Cancel,
    mut on_round: impl FnMut(&MtrSnapshot),
) {
    let mut hops: Vec<HopState> = (0..max_hops).map(|_| HopState::default()).collect();
    let names: Arc<Mutex<HashMap<Ipv4Addr, Option<String>>>> = Arc::default();
    let mut last_ttl = max_hops;
    let mut round = 0;
    while !cancel.is_cancelled() {
        round += 1;
        let t0 = Instant::now();
        let results: Vec<Echo> = std::thread::scope(|s| {
            let handles: Vec<_> = (1..=last_ttl)
                .map(|ttl| {
                    s.spawn(move || {
                        echo(
                            target,
                            Options { ttl, timeout: Duration::from_millis(1500), ..Default::default() },
                        )
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap_or(Echo::Timeout)).collect()
        });
        for (i, r) in results.iter().enumerate() {
            let h = &mut hops[i];
            if let Some(from) = r.from() {
                h.addr.get_or_insert(from);
                resolve_name(from, &names);
            }
            h.stats.add(r.rtt_ms());
            if r.is_reply() && (i as u8 + 1) < last_ttl {
                last_ttl = i as u8 + 1; // destino alcançado: não precisa de TTL maior
            }
        }
        let snap = snapshot(target, round, &hops[..last_ttl as usize], &names);
        on_round(&snap);
        if let Some(rest) = interval.checked_sub(t0.elapsed()) {
            sleep_cancellable(rest, cancel);
        }
    }
}

fn resolve_name(ip: Ipv4Addr, names: &Arc<Mutex<HashMap<Ipv4Addr, Option<String>>>>) {
    let mut m = names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if m.contains_key(&ip) {
        return;
    }
    m.insert(ip, None);
    let names = Arc::clone(names);
    std::thread::spawn(move || {
        if let Ok(n) = dns_lookup::lookup_addr(&IpAddr::V4(ip)) {
            if n != ip.to_string() {
                names.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(ip, Some(n));
            }
        }
    });
}

fn snapshot(
    target: Ipv4Addr,
    round: u64,
    hops: &[HopState],
    names: &Arc<Mutex<HashMap<Ipv4Addr, Option<String>>>>,
) -> MtrSnapshot {
    let names = names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let hops: Vec<Hop> = hops
        .iter()
        .enumerate()
        .map(|(i, h)| Hop {
            ttl: i as u8 + 1,
            addr: h.addr,
            host: h.addr.and_then(|a| names.get(&a).cloned().flatten()),
            sent: h.stats.sent,
            received: h.stats.received,
            loss_pct: h.stats.loss_pct(),
            last_ms: h.stats.last_ms,
            best_ms: h.stats.best_ms,
            avg_ms: h.stats.avg_ms(),
            worst_ms: h.stats.worst_ms,
            jitter_ms: h.stats.jitter_ms,
        })
        .collect();
    let reached = hops.last().is_some_and(|h| h.addr == Some(target) && h.received > 0);
    // Destino mudo: mostra até o último salto que respondeu + um "???" (como o WinMTR).
    let mut hops = hops;
    if !reached {
        let last_seen = hops.iter().rposition(|h| h.addr.is_some()).map_or(0, |i| i + 1);
        hops.truncate((last_seen + 1).min(hops.len()));
    }
    let findings = diagnose(&hops, reached);
    MtrSnapshot { target, round, reached, hops, findings }
}

/// Interpretação para o técnico. Regra de ouro do MTR: perda que não continua até o destino
/// é limitação de ICMP do roteador, não problema de rede.
pub fn diagnose(hops: &[Hop], reached: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some(last) = hops.last() else { return out };
    if last.sent < 5 {
        return out; // ainda coletando
    }
    if !reached {
        out.push(
            Finding::new(
                Level::Critical,
                "O destino não respondeu",
                "Nenhuma resposta ICMP do destino até agora.",
            )
            .with_action("Confirme se o destino responde a ping; servidores SIP às vezes bloqueiam ICMP."),
        );
        return out;
    }
    if last.loss_pct >= 1.0 {
        // primeiro salto a partir do qual a perda persiste até o destino
        let start = hops
            .iter()
            .position(|h| {
                let i = h.ttl as usize - 1;
                hops[i..]
                    .iter()
                    .filter(|x| x.received > 0 || x.addr.is_some())
                    .all(|x| x.loss_pct >= last.loss_pct * 0.5)
            })
            .unwrap_or(hops.len() - 1);
        let h = &hops[start];
        let onde = if start == 0 {
            "já no primeiro salto (rede local / roteador do cliente)".to_string()
        } else {
            format!("a partir do salto {} ({})", h.ttl, h.addr.map(|a| a.to_string()).unwrap_or("?".into()))
        };
        let level = if last.loss_pct >= 3.0 { Level::Critical } else { Level::Warning };
        out.push(
            Finding::new(
                level,
                format!("Perda de {}% chegando ao destino", br(last.loss_pct, 1)),
                format!("A perda começa {onde} e continua até o destino."),
            )
            .with_action(if start == 0 {
                "Verifique cabo, Wi-Fi e a carga do roteador do cliente."
            } else {
                "Abra chamado na operadora com este MTR anexado."
            }),
        );
    } else if hops[..hops.len() - 1].iter().any(|h| h.loss_pct >= 10.0 && h.received > 0) {
        out.push(Finding::new(
            Level::Ok,
            "Perda só em saltos intermediários",
            "Roteadores no caminho limitam respostas ICMP; como o destino não perde pacotes, isso não afeta a voz.",
        ));
    }
    if let Some(avg) = last.avg_ms {
        if avg >= 150.0 {
            out.push(
                Finding::new(
                    if avg >= 250.0 { Level::Critical } else { Level::Warning },
                    format!("Latência alta até o destino ({} ms)", br(avg, 0)),
                    "Acima de 150 ms a conversa começa a ter atraso perceptível.",
                )
                .with_action("Procure no MTR o salto onde a latência sobe e se mantém."),
            );
        }
    }
    if last.jitter_ms >= 30.0 {
        out.push(Finding::new(
            Level::Warning,
            format!("Jitter alto até o destino ({} ms)", br(last.jitter_ms, 0)),
            "Variação grande no tempo de chegada causa cortes e robotização.",
        ));
    }
    if out.is_empty() {
        out.push(Finding::new(
            Level::Ok,
            "Caminho limpo até o destino",
            "Sem perda e com latência e jitter bons.",
        ));
    }
    out
}
