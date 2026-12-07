//! Uma verificação de cada tipo, com o resultado já classificado (OK / atenção / crítico).

use comunic_core::{tr, trf};
use serde::Serialize;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use comunic_core::net::{br, mtr, ping, ports, resolve_v4, speed, stun};
use comunic_core::quality::Codec;
use comunic_core::verdict::Level;
use comunic_core::voip::{self, qualify, register, transport};
use comunic_core::Cancel;

use crate::config::{Alerts, CheckSpec, Thresholds};

#[derive(Debug, Clone, Serialize, Default)]
pub struct Outcome {
    /// Respondeu / funcionou.
    pub ok: bool,
    pub level: Level,
    /// Latência ou tempo de resposta.
    pub ms: Option<f64>,
    pub loss: Option<f64>,
    pub jitter: Option<f64>,
    pub mos: Option<f64>,
    /// Frase curta: "200 OK", "sem resposta", "certificado vence em 9 dias"…
    pub detail: String,
    /// Por que não está OK (vazio quando está).
    pub reason: String,
    /// Dados extras do tipo (IP público, Mbps, dias do certificado…).
    pub extra: serde_json::Value,
}

/// Estado guardado entre verificações ("internet" e "rota").
#[derive(Debug, Clone, Default)]
pub struct Memory {
    pub public_ip: Option<String>,
    pub last_speed: Option<Instant>,
    /// Caminho da última rota ("ip1 > ip2 > …").
    pub last_path: Option<String>,
    /// SIP sem resposta: última procura de porta e o que achou (" — mas respondeu em…").
    pub port_probe_at: Option<Instant>,
    pub moved: Option<String>,
}

/// O PABX não respondeu SIP onde o item aponta: procura (no máximo a cada 10 min) se ele
/// responde em outra porta/transporte — "a porta mudou no PABX" vira uma frase no alerta.
fn moved_hint(server: &str, tr: transport::Transport, mem: &mut Memory) -> String {
    let fresh = mem.port_probe_at.is_some_and(|t| t.elapsed() < Duration::from_secs(600));
    if !fresh {
        mem.port_probe_at = Some(Instant::now());
        let cur = transport::resolve(server, tr).map(|t| t.port).unwrap_or(tr.default_port());
        use transport::Transport as T;
        let found =
            voip::discover::find_sip_ports(server, &[T::Udp, T::Tcp, T::Tls], Duration::from_millis(1200))
                .unwrap_or_default();
        mem.moved = if found.iter().any(|f| f.transport == tr && f.port == cur) {
            None
        } else {
            found.iter().find(|f| f.transport == tr).or(found.first()).map(|f| {
                trf!(
                    " — mas o PABX respondeu SIP em {}/{}: a porta pode ter mudado",
                    " — but the PBX answered SIP on {}/{}: the port may have changed",
                    " —— 但 PBX 在 {}/{} 响应了 SIP：端口可能已更改",
                    f.port,
                    f.transport.name()
                )
            })
        };
    }
    mem.moved.clone().unwrap_or_default()
}

/// Rodadas de MTR por verificação de rota.
const ROUTE_ROUNDS: u64 = 10;

fn route(host: &str, th: &Thresholds, mem: &mut Memory) -> Outcome {
    let Some(ip) = resolve_v4(host.trim()) else {
        return down(tr!(
            "endereço não resolve (DNS)",
            "address doesn't resolve (DNS)",
            "地址无法解析（DNS）"
        ));
    };
    let cancel = Cancel::new();
    let mut last: Option<mtr::MtrSnapshot> = None;
    mtr::run(ip, 30, Duration::from_millis(500), &cancel, |s| {
        if s.round >= ROUTE_ROUNDS {
            cancel.cancel();
        }
        last = Some(s.clone());
    });
    let Some(s) = last else { return down(tr!("rota não medida", "route not measured", "未测量路由")) };
    let hops: Vec<serde_json::Value> = s
        .hops
        .iter()
        .map(|h| {
            serde_json::json!({
                "ttl": h.ttl, "addr": h.addr.map(|a| a.to_string()), "host": h.host,
                "loss": h.loss_pct, "avg": h.avg_ms, "worst": h.worst_ms,
            })
        })
        .collect();
    let path = s
        .hops
        .iter()
        .map(|h| h.addr.map_or("?".to_string(), |a| a.to_string()))
        .collect::<Vec<_>>()
        .join(" > ");
    let mut extra = serde_json::json!({ "hops": hops, "path": path, "ip": ip.to_string() });
    if let Some(old) = &mem.last_path {
        // compara só os saltos que responderam (os "?" variam de rodada em rodada)
        let known = |p: &str| p.split(" > ").filter(|x| *x != "?").map(String::from).collect::<Vec<_>>();
        if s.reached && known(old) != known(&path) {
            extra["path_changed_from"] = old.clone().into();
        }
    }
    if s.reached {
        mem.last_path = Some(path);
    }
    let Some(dest) = s.hops.last().filter(|_| s.reached) else {
        let mut o = down(trf!(
            "destino não respondeu ({} saltos)",
            "target did not answer ({} hops)",
            "目标无响应（{} 跳）",
            s.hops.len()
        ));
        o.extra = extra;
        return o;
    };
    let (mut level, mut reason) = lv(dest.avg_ms, Some(dest.loss_pct), th);
    // o MTR aponta onde começa o problema
    if level != Level::Ok {
        if let Some(f) = s.findings.iter().find(|f| f.level >= Level::Warning) {
            reason = format!("{reason} — {}", f.title.to_lowercase());
        }
    } else if let Some(f) = s.findings.iter().find(|f| f.level >= Level::Warning) {
        level = Level::Warning;
        reason = f.title.to_lowercase();
    }
    Outcome {
        ok: true,
        level,
        ms: dest.avg_ms,
        loss: Some(dest.loss_pct),
        jitter: Some(dest.jitter_ms),
        mos: None,
        detail: format!(
            "{} {} · {} ms",
            s.hops.len(),
            if s.hops.len() == 1 { "salto" } else { "saltos" },
            br(dest.avg_ms.unwrap_or(0.0), 0)
        ),
        reason,
        extra,
    }
}

fn lv(ms: Option<f64>, loss: Option<f64>, t: &Thresholds) -> (Level, String) {
    let l = loss.unwrap_or(0.0);
    let m = ms.unwrap_or(0.0);
    if l >= t.crit_loss {
        (Level::Critical, trf!("perda de {}%", "{}% loss", "丢包 {}%", br(l, 1)))
    } else if m >= t.crit_ms {
        (Level::Critical, trf!("latência de {} ms", "{} ms latency", "延迟 {} ms", br(m, 0)))
    } else if l >= t.warn_loss {
        (Level::Warning, trf!("perda de {}%", "{}% loss", "丢包 {}%", br(l, 1)))
    } else if m >= t.warn_ms {
        (Level::Warning, trf!("latência de {} ms", "{} ms latency", "延迟 {} ms", br(m, 0)))
    } else {
        (Level::Ok, String::new())
    }
}

fn down(reason: impl Into<String>) -> Outcome {
    let r = reason.into();
    Outcome { ok: false, level: Level::Critical, detail: r.clone(), reason: r, ..Default::default() }
}

fn cert_level(days: Option<i64>, trusted: bool, alerts: &Alerts, o: &mut Outcome) {
    if let Some(d) = days {
        o.extra["cert_days"] = d.into();
        if d < 0 {
            o.level = Level::Critical;
            o.reason = tr!("certificado vencido", "certificate expired", "证书已过期").into();
        } else if d < alerts.cert_warn_days as i64 && o.level == Level::Ok {
            o.level = Level::Warning;
            o.reason =
                trf!("certificado vence em {d} dias", "certificate expires in {d} days", "证书 {d} 天后过期");
        }
    }
    if !trusted && o.level == Level::Ok {
        o.level = Level::Warning;
        o.reason = tr!("certificado não confiável", "untrusted certificate", "证书不受信任").into();
    }
}

pub fn run(spec: &CheckSpec, th: &Thresholds, alerts: &Alerts, mem: &mut Memory) -> Outcome {
    match spec {
        CheckSpec::Ping { host } => {
            let Some(ip) = resolve_v4(host.trim()) else {
                return down(tr!(
                    "endereço não resolve (DNS)",
                    "address doesn't resolve (DNS)",
                    "地址无法解析（DNS）"
                ));
            };
            let s = ping::sample(ip, 5, Duration::from_millis(200));
            if s.received == 0 {
                return down(tr!("sem resposta ao ping", "no answer to ping", "ping 无响应"));
            }
            let (level, reason) = lv(s.avg_ms(), Some(s.loss_pct()), th);
            Outcome {
                ok: true,
                level,
                ms: s.avg_ms(),
                loss: Some(s.loss_pct()),
                jitter: Some(s.jitter_ms),
                mos: s.voice_quality(Codec::G711).map(|q| q.mos),
                detail: format!("{} ms", br(s.avg_ms().unwrap_or(0.0), 0)),
                reason,
                extra: serde_json::json!({ "ip": ip.to_string() }),
            }
        }
        CheckSpec::Sip { server, transport: tr } => {
            let t = match transport::resolve(server, *tr) {
                Ok(t) => t,
                Err(e) => return down(e),
            };
            let mut c = match voip::Conn::open(&t, *tr, Duration::from_secs(4)) {
                Ok(c) => c,
                Err(e) => return down(format!("{e}{}", moved_hint(server, *tr, mem))),
            };
            match qualify::probe(&mut c, &t.host, Duration::from_secs(4)) {
                Ok((ms, status, agent, _)) => {
                    let (level, reason) = lv(Some(ms), None, th);
                    let mut o = Outcome {
                        ok: true,
                        level,
                        ms: Some(ms),
                        detail: status,
                        reason,
                        ..Default::default()
                    };
                    o.extra = serde_json::json!({ "agent": agent, "target": format!("{}:{}", t.ip, t.port) });
                    mem.moved = None;
                    if let Some(tls) = &c.tls {
                        cert_level(None, tls.verified, alerts, &mut o);
                    }
                    o
                }
                Err(e) if e == tr!("sem resposta", "no answer", "无响应") => down(trf!(
                    "o PABX não respondeu SIP (OPTIONS){}",
                    "the PBX did not answer SIP (OPTIONS){}",
                    "PBX 未响应 SIP（OPTIONS）{}",
                    moved_hint(server, *tr, mem)
                )),
                Err(e) => down(format!("SIP: {e}")),
            }
        }
        CheckSpec::Register { server, transport: tr, user, auth_user, domain, password } => {
            let acc = voip::Account {
                server: server.clone(),
                transport: *tr,
                user: user.clone(),
                auth_user: auth_user.clone(),
                domain: domain.clone(),
                password: password.clone(),
                display_name: String::new(),
            };
            let r = register::test(&acc, 60, true);
            if r.ok {
                let (level, reason) = lv(r.total_ms, None, th);
                Outcome {
                    ok: true,
                    level,
                    ms: r.total_ms,
                    detail: r.status.unwrap_or_else(|| "registrado".into()),
                    reason,
                    extra: serde_json::json!({ "agent": r.agent, "public": r.public }),
                    ..Default::default()
                }
            } else {
                let f = r.findings.first();
                let why = f.map_or(tr!("não registrou", "didn't register", "未注册").into(), |f| {
                    f.title.to_lowercase()
                });
                // nenhuma resposta SIP: pode ser porta mudada no PABX
                let hint = if r.status.is_none() { moved_hint(server, *tr, mem) } else { String::new() };
                down(format!("{why}{hint}"))
            }
        }
        CheckSpec::Tcp { host, port, tls } => {
            let Some(ip) = resolve_v4(host.trim()) else {
                return down(tr!(
                    "endereço não resolve (DNS)",
                    "address doesn't resolve (DNS)",
                    "地址无法解析（DNS）"
                ));
            };
            let proto = if *tls { ports::Proto::Tls } else { ports::Proto::Tcp };
            let r = ports::check(host.trim(), IpAddr::V4(ip), *port, proto, Duration::from_secs(4));
            if r.state != ports::PortState::Open {
                return down(trf!(
                    "porta {} {}",
                    "port {} {}",
                    "端口 {} {}",
                    port,
                    r.state_label.to_lowercase()
                ));
            }
            let (level, reason) = lv(r.rtt_ms, None, th);
            let mut o = Outcome {
                ok: true,
                level,
                ms: r.rtt_ms,
                detail: r.detail.clone().unwrap_or_else(|| "aberta".into()),
                reason,
                ..Default::default()
            };
            o.extra = serde_json::json!({});
            if let Some(c) = &r.cert {
                cert_level(c.days_left, c.trusted, alerts, &mut o);
            }
            o
        }
        CheckSpec::Http { url, expect } => {
            let client = match reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(10))
                .user_agent(concat!("Comunic-Voip-Tools-Monitor/", env!("CARGO_PKG_VERSION")))
                .build()
            {
                Ok(c) => c,
                Err(e) => return down(e.to_string()),
            };
            let t0 = Instant::now();
            let resp = client.get(url.trim()).send();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let mut o = match resp {
                Ok(r) => {
                    let code = r.status().as_u16();
                    let good = expect.map_or(code < 400, |e| e == code);
                    if !good {
                        return down(format!("HTTP {code}"));
                    }
                    let (level, reason) = lv(Some(ms), None, th);
                    Outcome {
                        ok: true,
                        level,
                        ms: Some(ms),
                        detail: format!("HTTP {code}"),
                        reason,
                        extra: serde_json::json!({}),
                        ..Default::default()
                    }
                }
                Err(e) if e.is_timeout() => {
                    return down(tr!("sem resposta em 10 s", "no answer in 10 s", "10 秒内无响应"))
                }
                Err(e) if e.is_connect() => {
                    return down(tr!(
                        "não conectou (porta fechada, DNS ou firewall)",
                        "didn't connect (port closed, DNS or firewall)",
                        "未连接（端口关闭、DNS 或防火墙）"
                    ))
                }
                Err(e) => return down(e.to_string()),
            };
            // certificado
            if let Some(rest) = url.trim().strip_prefix("https://") {
                let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
                let (host, port) = match hostport.rsplit_once(':') {
                    Some((h, p)) => (h, p.parse().unwrap_or(443)),
                    None => (hostport, 443),
                };
                if let Some(ip) = resolve_v4(host) {
                    let r =
                        ports::check(host, IpAddr::V4(ip), port, ports::Proto::Tls, Duration::from_secs(4));
                    if let Some(c) = &r.cert {
                        cert_level(c.days_left, c.trusted, alerts, &mut o);
                    }
                }
            }
            o
        }
        CheckSpec::Route { host } => route(host, th, mem),
        CheckSpec::Internet { speed_every_min } => {
            let Some(ip) = stun::public_ip().map(|i| i.to_string()) else {
                return down(tr!(
                    "sem IP público (STUN não respondeu)",
                    "no public IP (STUN did not answer)",
                    "无公网 IP（STUN 无响应）"
                ));
            };
            let mut o = Outcome {
                ok: true,
                level: Level::Ok,
                detail: trf!("IP público {ip}", "Public IP {ip}", "公网 IP {ip}"),
                ..Default::default()
            };
            o.extra = serde_json::json!({ "public_ip": ip });
            if let Some(old) = &mem.public_ip {
                if *old != ip {
                    o.extra["ip_changed_from"] = old.clone().into();
                }
            }
            mem.public_ip = Some(ip);
            let due = *speed_every_min > 0
                && mem
                    .last_speed
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(*speed_every_min as u64 * 60));
            if due {
                mem.last_speed = Some(Instant::now());
                let s = speed::run(&Cancel::new(), Duration::from_secs(8), |_| {});
                o.ms = s.latency_ms;
                o.jitter = s.jitter_ms;
                o.extra["download_mbps"] = s.download_mbps.into();
                o.extra["upload_mbps"] = s.upload_mbps.into();
                if let Some(b) = &s.bufferbloat {
                    o.extra["bufferbloat"] = b.grade.into();
                    if b.increase_ms >= 200.0 {
                        o.level = Level::Warning;
                        o.reason =
                            trf!("bufferbloat nota {}", "bufferbloat grade {}", "缓冲膨胀评分 {}", b.grade);
                    }
                }
                if let (Some(d), Some(u)) = (s.download_mbps, s.upload_mbps) {
                    o.detail = format!(
                        "{} ↓ / {} ↑ Mbps · IP {}",
                        br(d, 0),
                        br(u, 0),
                        mem.public_ip.clone().unwrap_or_default()
                    );
                }
            }
            o
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_classify() {
        let t = Thresholds::default();
        assert_eq!(lv(Some(20.0), Some(0.0), &t).0, Level::Ok);
        assert_eq!(lv(Some(180.0), Some(0.0), &t).0, Level::Warning);
        assert_eq!(lv(Some(20.0), Some(6.0), &t).0, Level::Critical);
    }

    #[test]
    fn ping_loopback_and_closed_port() {
        let a = Alerts::default();
        let mut m = Memory::default();
        let o = run(
            &CheckSpec::Tcp { host: "127.0.0.1".into(), port: 1, tls: false },
            &Thresholds::default(),
            &a,
            &mut m,
        );
        assert!(!o.ok && o.level == Level::Critical, "{o:?}");
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let o = run(
            &CheckSpec::Tcp { host: "127.0.0.1".into(), port, tls: false },
            &Thresholds::default(),
            &a,
            &mut m,
        );
        assert!(o.ok, "{o:?}");
    }
}
