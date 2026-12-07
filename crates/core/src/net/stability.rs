//! Teste de estabilidade: vários destinos pingados em paralelo por minutos ou horas.
//!
//! Pingar o gateway, o DNS, a internet e o PABX ao mesmo tempo isola a camada do problema:
//! se o gateway perde junto, é a rede local (cabo, Wi-Fi, switch); se só a internet perde,
//! é o link/operadora; se só o PABX perde, é o caminho até ele.

use crate::{tr, trf};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::icmp::{echo, Options};
use super::ping::sleep_cancellable;
use super::util::{br, resolve_v4};
use super::{adapters, dns};
use crate::quality::{Codec, RttStats};
use crate::verdict::{Finding, Level};
use crate::Cancel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Gateway,
    Dns,
    Internet,
    Pabx,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetSpec {
    pub label: String,
    pub host: String,
    pub role: Role,
}

/// Gateway, DNS do sistema e dois destinos da internet (Cloudflare e Google).
pub fn default_targets() -> Vec<TargetSpec> {
    let mut v = Vec::new();
    if let Some(g) = adapters::default_adapter().and_then(|a| a.gateway) {
        v.push(TargetSpec { label: "Gateway".into(), host: g.to_string(), role: Role::Gateway });
    }
    // DNS público (1.1.1.1/8.8.8.8) já é coberto pelos destinos da internet
    if let Some(d) = dns::system_servers().into_iter().find(|d| d.is_ipv4()) {
        let host = d.to_string();
        if !v.iter().any(|t| t.host == host) && host != "1.1.1.1" && host != "8.8.8.8" {
            v.push(TargetSpec {
                label: tr!("DNS do sistema", "System DNS", "系统 DNS").into(),
                host,
                role: Role::Dns,
            });
        }
    }
    v.push(TargetSpec { label: "Cloudflare".into(), host: "1.1.1.1".into(), role: Role::Internet });
    v.push(TargetSpec { label: "Google".into(), host: "8.8.8.8".into(), role: Role::Internet });
    v
}

#[derive(Debug, Clone, Serialize)]
pub struct Bucket {
    /// Início do intervalo, em segundos desde o começo do teste.
    pub t_s: u64,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub sent: u32,
    pub lost: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Outage {
    pub start_s: u64,
    pub duration_s: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetReport {
    pub label: String,
    pub host: String,
    pub ip: Option<Ipv4Addr>,
    pub role: Role,
    pub sent: u64,
    pub received: u64,
    pub loss_pct: f64,
    pub avg_ms: Option<f64>,
    pub best_ms: Option<f64>,
    pub worst_ms: Option<f64>,
    pub jitter_ms: f64,
    pub mos: Option<f64>,
    pub spikes: u32,
    pub outages: Vec<Outage>,
    pub buckets: Vec<Bucket>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StabilityEvent {
    pub t_s: u64,
    pub target: String,
    /// "queda" ou "pico".
    pub kind: &'static str,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StabilityReport {
    pub started_ms: u64,
    pub elapsed_s: u64,
    /// 0 = até parar.
    pub duration_s: u64,
    pub bucket_s: u64,
    pub targets: Vec<TargetReport>,
    pub events: Vec<StabilityEvent>,
    pub findings: Vec<Finding>,
    pub done: bool,
}

/// Uma amostra por segundo: `None` = perdida.
type Samples = Arc<Mutex<Vec<Option<f64>>>>;

/// Roda o teste por `duration` (zero = até cancelar), avisando a cada segundo.
pub fn run(
    targets: Vec<TargetSpec>,
    duration: Duration,
    cancel: &Cancel,
    mut on: impl FnMut(&StabilityReport),
) -> StabilityReport {
    let started_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let ips: Vec<Option<Ipv4Addr>> = targets.iter().map(|t| resolve_v4(t.host.trim())).collect();
    let samples: Vec<Samples> = targets.iter().map(|_| Samples::default()).collect();
    let start = Instant::now();
    let end = (!duration.is_zero()).then(|| start + duration);
    let finished = |c: &Cancel| c.is_cancelled() || end.is_some_and(|e| Instant::now() >= e);

    let mut last = None;
    std::thread::scope(|s| {
        for (ip, smp) in ips.iter().zip(&samples) {
            let Some(ip) = *ip else { continue };
            let smp = Arc::clone(smp);
            let cancel = cancel.clone();
            s.spawn(move || {
                let o = Options { timeout: Duration::from_millis(900), ..Default::default() };
                let mut n = 0u32;
                while !finished(&cancel) {
                    let rtt = echo(ip, o).rtt_ms();
                    smp.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(rtt);
                    n += 1;
                    // passo fixo de 1 s a partir do início, sem acumular atraso
                    let next = start + Duration::from_secs(n as u64);
                    sleep_cancellable(next.saturating_duration_since(Instant::now()), &cancel);
                }
            });
        }
        loop {
            sleep_cancellable(Duration::from_secs(1), cancel);
            let done = finished(cancel);
            let r = report(&targets, &ips, &samples, started_ms, start.elapsed(), duration, done);
            on(&r);
            if done {
                last = Some(r);
                break;
            }
        }
    });
    last.unwrap_or_else(|| report(&targets, &ips, &samples, started_ms, start.elapsed(), duration, true))
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

fn summarize(
    spec: &TargetSpec,
    ip: Option<Ipv4Addr>,
    s: &[Option<f64>],
    bucket_s: u64,
) -> (TargetReport, Vec<StabilityEvent>) {
    let mut st = RttStats::new();
    s.iter().for_each(|r| st.add(*r));
    let mut ok: Vec<f64> = s.iter().flatten().copied().collect();
    let base = median(&mut ok);
    let mut events = Vec::new();

    // Picos: mais que o dobro da mediana e pelo menos +30 ms
    let mut spikes = 0;
    if let Some(m) = base {
        let limit = (m * 2.0).max(m + 30.0);
        for (i, r) in s.iter().enumerate() {
            if let Some(r) = r.filter(|r| *r > limit) {
                spikes += 1;
                events.push(StabilityEvent {
                    t_s: i as u64,
                    target: spec.label.clone(),
                    kind: "pico",
                    detail: format!("{} ms (normal {} ms)", br(r, 0), br(m, 0)),
                });
            }
        }
    }
    // Quedas: 3 ou mais perdas seguidas
    let mut outages = Vec::new();
    let mut run_start = None;
    for (i, r) in s.iter().chain(std::iter::once(&Some(0.0))).enumerate() {
        match (r, run_start) {
            (None, None) => run_start = Some(i),
            (Some(_), Some(b)) => {
                if i - b >= 3 {
                    outages.push(Outage { start_s: b as u64, duration_s: (i - b) as u64 });
                }
                run_start = None;
            }
            _ => {}
        }
    }
    for o in &outages {
        events.push(StabilityEvent {
            t_s: o.start_s,
            target: spec.label.clone(),
            kind: "queda",
            detail: trf!("sem resposta por {} s", "no answer for {} s", "{} 秒无响应", o.duration_s),
        });
    }
    let buckets = s
        .chunks(bucket_s as usize)
        .enumerate()
        .map(|(i, c)| {
            let ok: Vec<f64> = c.iter().flatten().copied().collect();
            Bucket {
                t_s: i as u64 * bucket_s,
                avg_ms: (!ok.is_empty()).then(|| ok.iter().sum::<f64>() / ok.len() as f64),
                max_ms: ok.iter().copied().reduce(f64::max),
                sent: c.len() as u32,
                lost: (c.len() - ok.len()) as u32,
            }
        })
        .collect();
    let rep = TargetReport {
        label: spec.label.clone(),
        host: spec.host.clone(),
        ip,
        role: spec.role,
        sent: st.sent,
        received: st.received,
        loss_pct: st.loss_pct(),
        avg_ms: st.avg_ms(),
        best_ms: st.best_ms,
        worst_ms: st.worst_ms,
        jitter_ms: st.jitter_ms,
        mos: st.voice_quality(Codec::G711).map(|q| q.mos),
        spikes,
        outages,
        buckets,
    };
    (rep, events)
}

fn report(
    targets: &[TargetSpec],
    ips: &[Option<Ipv4Addr>],
    samples: &[Samples],
    started_ms: u64,
    elapsed: Duration,
    duration: Duration,
    done: bool,
) -> StabilityReport {
    let elapsed_s = elapsed.as_secs();
    // ~120 colunas no gráfico, qualquer que seja a duração
    // interrompido antes do fim: o gráfico mostra só o que foi medido
    let span = if duration.is_zero() || done { elapsed_s } else { duration.as_secs() };
    let bucket_s = span.div_ceil(120).max(1);
    let mut reps = Vec::new();
    let mut events = Vec::new();
    for ((spec, ip), smp) in targets.iter().zip(ips).zip(samples) {
        let s = smp.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let (r, e) = summarize(spec, *ip, &s, bucket_s);
        reps.push(r);
        events.extend(e);
    }
    events.sort_by_key(|e| e.t_s);
    // só os mais recentes vão para a tela (testes longos acumulam milhares)
    let cut = events.len().saturating_sub(300);
    events.drain(..cut);
    let findings = analyze(&reps, elapsed_s);
    StabilityReport {
        started_ms,
        elapsed_s,
        duration_s: duration.as_secs(),
        bucket_s,
        targets: reps,
        events,
        findings,
        done,
    }
}

fn bad(t: &TargetReport) -> bool {
    t.sent >= 5 && (t.loss_pct >= 1.0 || !t.outages.is_empty())
}

fn overlaps(a: &Outage, b: &Outage) -> bool {
    a.start_s < b.start_s + b.duration_s + 2 && b.start_s < a.start_s + a.duration_s + 2
}

fn mins(s: u64) -> String {
    if s < 120 {
        format!("{s} s")
    } else {
        format!("{} min", s / 60)
    }
}

/// Isola a camada do problema comparando os destinos.
pub fn analyze(t: &[TargetReport], elapsed_s: u64) -> Vec<Finding> {
    let mut f = Vec::new();
    for x in t.iter().filter(|x| x.ip.is_none()) {
        f.push(Finding::new(
            Level::Warning,
            trf!("{}: endereço inválido", "{}: invalid address", "{}：地址无效", x.label),
            trf!("Não foi possível resolver \"{}\".", "Could not resolve \"{}\".", "无法解析“{}”。", x.host),
        ));
    }
    let measured: Vec<&TargetReport> = t.iter().filter(|x| x.sent >= 5).collect();
    if measured.is_empty() {
        return f;
    }
    let by = |r: Role| measured.iter().filter(move |x| x.role == r).copied();
    let gw_bad = by(Role::Gateway).any(bad);
    let net: Vec<&TargetReport> = by(Role::Internet).collect();
    let net_bad: Vec<&TargetReport> = net.iter().filter(|x| bad(x)).copied().collect();
    let pabx_bad: Vec<&TargetReport> = by(Role::Pabx).filter(|x| bad(x)).collect();

    if gw_bad {
        let g = by(Role::Gateway).next().unwrap();
        f.push(
            Finding::new(
                Level::Critical,
                tr!("Problema na rede local", "Problem on the local network", "局域网有问题"),
                trf!(
                    "O próprio gateway perdeu {}% dos pacotes ({} queda(s)). Quando a rede interna falha, tudo depois dela falha junto.", "The gateway itself lost {}% of packets ({} outage(s)). When the internal network fails, everything after it fails too.", "网关本身丢失了 {}% 的数据包（{} 次中断）。内部网络出故障时，其后的一切都会随之中断。",
                    br(g.loss_pct, 1),
                    g.outages.len()
                ),
            )
            .with_action(tr!("Teste por cabo, troque o cabo/porta do switch, verifique interferência no Wi-Fi e a CPU do roteador.", "Test over cable, replace the cable/switch port, check Wi-Fi interference and the router's CPU.", "使用有线测试，更换网线/交换机端口，检查 Wi-Fi 干扰和路由器 CPU。")),
        );
    } else if !net.is_empty() && net.iter().all(|x| x.received == 0) {
        f.push(
            Finding::new(
                Level::Critical,
                tr!("Internet sem resposta", "Internet not answering", "互联网无响应"),
                tr!("Nenhum destino da internet respondeu ao ping durante o teste, com a rede local funcionando: sem internet ou ICMP bloqueado pelo firewall.", "No internet target answered ping during the test while the local network was working: no internet or ICMP blocked by the firewall.", "测试期间局域网正常，但没有任何互联网目标响应 ping：无互联网或 ICMP 被防火墙阻断。"),
            )
            .with_action(tr!("Confirme o acesso à internet; se navegar normalmente, libere ICMP (ping) de saída no firewall.", "Confirm internet access; if browsing works normally, allow outgoing ICMP (ping) on the firewall.", "请确认互联网访问；如果可以正常上网，请在防火墙上放行 ICMP（ping）出站。")),
        );
    } else if !net.is_empty() && net_bad.len() == net.len() {
        // As quedas da internet acontecem ao mesmo tempo nos dois destinos?
        let together = net.len() > 1
            && net[0]
                .outages
                .iter()
                .any(|a| net[1..].iter().all(|n| n.outages.iter().any(|b| overlaps(a, b))));
        let worst = net.iter().map(|x| x.loss_pct).fold(0.0, f64::max);
        f.push(
            Finding::new(
                Level::Critical,
                tr!("Instabilidade no link de internet", "Unstable internet link", "互联网链路不稳定"),
                if together {
                    trf!("Todos os destinos da internet caíram ao mesmo tempo, com a rede local estável (perda de até {}%).", "All internet targets dropped at the same time while the local network was stable (up to {}% loss).", "所有互联网目标同时中断，而局域网稳定（丢包最高 {}%）。", br(worst, 1))
                } else {
                    trf!("A internet perde até {}% dos pacotes enquanto a rede local está estável.", "The internet loses up to {}% of packets while the local network is stable.", "局域网稳定时，互联网丢包最高达 {}%。", br(worst, 1))
                },
            )
            .with_action(tr!("Abra chamado na operadora com este relatório (horários das quedas) e verifique o modem/ONT.", "Open a ticket with the ISP with this report (outage times) and check the modem/ONT.", "附上此报告（中断时间）向运营商报修，并检查调制解调器/光猫。")),
        );
    } else {
        for x in &net_bad {
            f.push(Finding::new(
                Level::Warning,
                trf!("Perda só até {}", "Loss only to {}", "仅到 {} 有丢包", x.label),
                trf!("{}% de perda até {} com os outros destinos estáveis: problema na rota até ele, não na sua rede.", "{}% loss to {} while the other targets are stable: a problem on the route to it, not on your network.", "到 {1} 丢包 {0}%，其他目标稳定：问题出在到它的路由上，而不是你的网络。", br(x.loss_pct, 1), x.host),
            ));
        }
    }
    if !gw_bad && net_bad.is_empty() {
        for x in &pabx_bad {
            f.push(
                Finding::new(
                    Level::Critical,
                    tr!(
                        "Problema no caminho até o PABX",
                        "Problem on the path to the PBX",
                        "到 PBX 的路径有问题"
                    ),
                    trf!(
                        "A internet está estável, mas o PABX perdeu {}% dos pacotes ({} queda(s)).",
                        "The internet is stable, but the PBX lost {}% of packets ({} outage(s)).",
                        "互联网稳定，但 PBX 丢失了 {}% 的数据包（{} 次中断）。",
                        br(x.loss_pct, 1),
                        x.outages.len()
                    ),
                )
                .with_action(tr!(
                    "Rode um MTR até o PABX e verifique o provedor/datacenter dele e regras de firewall.",
                    "Run an MTR to the PBX and check its provider/datacenter and firewall rules.",
                    "对 PBX 运行 MTR，并检查其服务商/数据中心和防火墙规则。"
                )),
            );
        }
    }
    for x in by(Role::Dns).filter(|x| bad(x)) {
        // DNS fora da rede local caindo junto com a internet tem a mesma causa
        if !gw_bad && net_bad.len() < net.len().max(1) {
            f.push(
                Finding::new(
                    Level::Warning,
                    tr!("Servidor DNS instável", "Unstable DNS server", "DNS 服务器不稳定"),
                    trf!(
                        "{} perdeu {}% dos pacotes.",
                        "{} lost {}% of packets.",
                        "{} 丢失了 {}% 的数据包。",
                        x.host,
                        br(x.loss_pct, 1)
                    ),
                )
                .with_action(tr!(
                    "Use outro DNS (ex.: 1.1.1.1) se o registro dos ramais por domínio falhar.",
                    "Use another DNS (e.g. 1.1.1.1) if extension registration by domain fails.",
                    "如果分机按域名注册失败，请使用其他 DNS（例如 1.1.1.1）。"
                )),
            );
        }
    }
    // Jitter alto sem perda
    for x in measured.iter().filter(|x| !bad(x) && x.jitter_ms >= 30.0) {
        f.push(
            Finding::new(
                Level::Warning,
                trf!("Jitter alto até {}", "High jitter to {}", "到 {} 的抖动高", x.label),
                trf!(
                    "Jitter de {} ms: a voz pode picotar.",
                    "Jitter of {} ms: voice may break up.",
                    "抖动 {} ms：语音可能断续。",
                    br(x.jitter_ms, 0)
                ),
            )
            .with_action(tr!(
                "Verifique bufferbloat no teste de velocidade e o uso do link durante o teste.",
                "Check bufferbloat in the speed test and link usage during the test.",
                "请在测速中检查缓冲膨胀，以及测试期间的链路占用。"
            )),
        );
    }
    if f.iter().all(|x| x.level == Level::Ok || x.level == Level::NoData) {
        let spikes: u32 = measured.iter().map(|x| x.spikes).sum();
        f.push(Finding::new(
            Level::Ok,
            tr!("Conexão estável", "Stable connection", "连接稳定"),
            if spikes > 0 {
                trf!(
                    "Sem quedas em {} de teste; {} pico(s) de latência isolado(s).",
                    "No outages in {} of testing; {} isolated latency spike(s).",
                    "测试 {} 内无中断；有 {} 次孤立的延迟尖峰。",
                    mins(elapsed_s),
                    spikes
                )
            } else {
                trf!(
                    "Sem quedas nem picos em {} de teste.",
                    "No outages or spikes in {} of testing.",
                    "测试 {} 内无中断也无尖峰。",
                    mins(elapsed_s)
                )
            },
        ));
    }
    f.sort_by_key(|x| std::cmp::Reverse(x.level));
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(label: &str, role: Role) -> TargetSpec {
        TargetSpec { label: label.into(), host: "10.0.0.1".into(), role }
    }

    #[test]
    fn detects_outages_and_spikes() {
        let mut s = vec![Some(10.0); 30];
        s[5] = Some(90.0);
        s[10] = None;
        s[11] = None;
        s[12] = None;
        s[13] = None;
        s[20] = None;
        let (r, e) = summarize(&spec("x", Role::Internet), Some(Ipv4Addr::LOCALHOST), &s, 1);
        assert_eq!(r.spikes, 1);
        assert_eq!(r.outages.len(), 1);
        assert_eq!(r.outages[0].start_s, 10);
        assert_eq!(r.outages[0].duration_s, 4);
        assert_eq!(e.len(), 2);
        // queda no final também conta
        let s = [Some(1.0), None, None, None];
        let (r, _) = summarize(&spec("x", Role::Internet), None, &s, 2);
        assert_eq!(r.outages.len(), 1);
        assert_eq!(r.buckets.len(), 2);
        assert_eq!(r.buckets[1].lost, 2);
    }

    #[test]
    fn isolates_layer() {
        let mut lossy = vec![Some(10.0); 60];
        lossy[20..26].fill(None);
        let clean = vec![Some(10.0); 60];
        let ip = Some(Ipv4Addr::LOCALHOST);
        let mk = |n, r, s: &[Option<f64>]| summarize(&spec(n, r), ip, s, 1).0;

        // só a internet perde → link
        let t = [
            mk("gw", Role::Gateway, &clean),
            mk("a", Role::Internet, &lossy),
            mk("b", Role::Internet, &lossy),
        ];
        let f = analyze(&t, 60);
        assert_eq!(f[0].title, "Instabilidade no link de internet");
        assert!(f[0].detail.contains("mesmo tempo"));

        // gateway perde → rede local
        let t = [mk("gw", Role::Gateway, &lossy), mk("a", Role::Internet, &lossy)];
        assert_eq!(analyze(&t, 60)[0].title, "Problema na rede local");

        // só o PABX perde
        let t =
            [mk("gw", Role::Gateway, &clean), mk("a", Role::Internet, &clean), mk("p", Role::Pabx, &lossy)];
        assert_eq!(analyze(&t, 60)[0].title, "Problema no caminho até o PABX");

        // tudo limpo
        let t = [mk("gw", Role::Gateway, &clean), mk("a", Role::Internet, &clean)];
        let f = analyze(&t, 60);
        assert_eq!(f[0].level, Level::Ok);
    }
}
