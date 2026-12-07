//! MTR (traceroute contínuo) no estilo WinMTR: todos os saltos testados em paralelo a cada rodada,
//! com perda, latência e jitter por salto e uma interpretação automática para o técnico.

use crate::{tr, trf};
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
                tr!("O destino não respondeu", "The target did not answer", "目标无响应"),
                tr!(
                    "Nenhuma resposta ICMP do destino até agora.",
                    "No ICMP answer from the target so far.",
                    "到目前为止目标没有 ICMP 响应。"
                ),
            )
            .with_action(tr!(
                "Confirme se o destino responde a ping; servidores SIP às vezes bloqueiam ICMP.",
                "Confirm that the target answers ping; SIP servers sometimes block ICMP.",
                "请确认目标是否响应 ping；SIP 服务器有时会屏蔽 ICMP。"
            )),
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
            tr!(
                "já no primeiro salto (rede local / roteador do cliente)",
                "right at the first hop (local network / customer router)",
                "从第一跳就开始（局域网 / 客户路由器）"
            )
            .to_string()
        } else {
            trf!(
                "a partir do salto {} ({})",
                "from hop {} ({})",
                "从第 {} 跳（{}）开始",
                h.ttl,
                h.addr.map(|a| a.to_string()).unwrap_or("?".into())
            )
        };
        let level = if last.loss_pct >= 3.0 { Level::Critical } else { Level::Warning };
        out.push(
            Finding::new(
                level,
                trf!(
                    "Perda de {}% chegando ao destino",
                    "{}% loss reaching the target",
                    "到达目标时丢包 {}%",
                    br(last.loss_pct, 1)
                ),
                trf!(
                    "A perda começa {onde} e continua até o destino.",
                    "The loss starts {onde} and continues to the target.",
                    "丢包{onde}，并一直持续到目标。"
                ),
            )
            .with_action(if start == 0 {
                tr!(
                    "Verifique cabo, Wi-Fi e a carga do roteador do cliente.",
                    "Check cable, Wi-Fi and the load on the customer's router.",
                    "请检查网线、Wi-Fi 和客户路由器的负载。"
                )
            } else {
                tr!(
                    "Abra chamado na operadora com este MTR anexado.",
                    "Open a ticket with the ISP with this MTR attached.",
                    "附上此 MTR 向运营商报修。"
                )
            }),
        );
    } else if hops[..hops.len() - 1].iter().any(|h| h.loss_pct >= 10.0 && h.received > 0) {
        out.push(Finding::new(
            Level::Ok,
            tr!("Perda só em saltos intermediários", "Loss only at intermediate hops", "仅中间跳有丢包"),
            tr!("Roteadores no caminho limitam respostas ICMP; como o destino não perde pacotes, isso não afeta a voz.", "Routers along the path rate-limit ICMP replies; since the target doesn't lose packets, this doesn't affect voice.", "路径上的路由器会限制 ICMP 响应；由于目标没有丢包，这不会影响语音。"),
        ));
    }
    if let Some(avg) = last.avg_ms {
        if avg >= 150.0 {
            out.push(
                Finding::new(
                    if avg >= 250.0 { Level::Critical } else { Level::Warning },
                    trf!(
                        "Latência alta até o destino ({} ms)",
                        "High latency to the target ({} ms)",
                        "到目标的延迟高（{} ms）",
                        br(avg, 0)
                    ),
                    tr!(
                        "Acima de 150 ms a conversa começa a ter atraso perceptível.",
                        "Above 150 ms the conversation starts to have noticeable delay.",
                        "超过 150 ms 时，通话开始出现明显延迟。"
                    ),
                )
                .with_action(tr!(
                    "Procure no MTR o salto onde a latência sobe e se mantém.",
                    "Look in the MTR for the hop where latency rises and stays up.",
                    "在 MTR 中找出延迟上升并保持不降的那一跳。"
                )),
            );
        }
    }
    if last.jitter_ms >= 30.0 {
        out.push(Finding::new(
            Level::Warning,
            trf!(
                "Jitter alto até o destino ({} ms)",
                "High jitter to the target ({} ms)",
                "到目标的抖动高（{} ms）",
                br(last.jitter_ms, 0)
            ),
            tr!(
                "Variação grande no tempo de chegada causa cortes e robotização.",
                "Large variation in arrival time causes dropouts and robotic voice.",
                "到达时间变化大会导致断续和机械音。"
            ),
        ));
    }
    if out.is_empty() {
        out.push(Finding::new(
            Level::Ok,
            tr!("Caminho limpo até o destino", "Clean path to the target", "到目标的路径正常"),
            tr!(
                "Sem perda e com latência e jitter bons.",
                "No loss, with good latency and jitter.",
                "无丢包，延迟和抖动良好。"
            ),
        ));
    }
    out
}
