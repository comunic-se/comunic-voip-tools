//! Uma verificação de cada tipo, com o resultado já classificado (OK / atenção / crítico).

use serde::Serialize;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use comunic_core::net::{br, ping, ports, resolve_v4, speed, stun};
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

/// Estado guardado entre verificações (só o tipo "internet" usa).
#[derive(Debug, Clone, Default)]
pub struct Memory {
    pub public_ip: Option<String>,
    pub last_speed: Option<Instant>,
}

fn lv(ms: Option<f64>, loss: Option<f64>, t: &Thresholds) -> (Level, String) {
    let l = loss.unwrap_or(0.0);
    let m = ms.unwrap_or(0.0);
    if l >= t.crit_loss {
        (Level::Critical, format!("perda de {}%", br(l, 1)))
    } else if m >= t.crit_ms {
        (Level::Critical, format!("latência de {} ms", br(m, 0)))
    } else if l >= t.warn_loss {
        (Level::Warning, format!("perda de {}%", br(l, 1)))
    } else if m >= t.warn_ms {
        (Level::Warning, format!("latência de {} ms", br(m, 0)))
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
            o.reason = "certificado vencido".into();
        } else if d < alerts.cert_warn_days as i64 && o.level == Level::Ok {
            o.level = Level::Warning;
            o.reason = format!("certificado vence em {d} dias");
        }
    }
    if !trusted && o.level == Level::Ok {
        o.level = Level::Warning;
        o.reason = "certificado não confiável".into();
    }
}

pub fn run(spec: &CheckSpec, th: &Thresholds, alerts: &Alerts, mem: &mut Memory) -> Outcome {
    match spec {
        CheckSpec::Ping { host } => {
            let Some(ip) = resolve_v4(host.trim()) else { return down("endereço não resolve (DNS)") };
            let s = ping::sample(ip, 5, Duration::from_millis(200));
            if s.received == 0 {
                return down("sem resposta ao ping");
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
                Err(e) => return down(e),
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
                    if let Some(tls) = &c.tls {
                        cert_level(None, tls.verified, alerts, &mut o);
                    }
                    o
                }
                Err(e) => down(format!("SIP sem resposta ({e})")),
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
                down(f.map_or("não registrou".into(), |f| f.title.to_lowercase()))
            }
        }
        CheckSpec::Tcp { host, port, tls } => {
            let Some(ip) = resolve_v4(host.trim()) else { return down("endereço não resolve (DNS)") };
            let proto = if *tls { ports::Proto::Tls } else { ports::Proto::Tcp };
            let r = ports::check(host.trim(), IpAddr::V4(ip), *port, proto, Duration::from_secs(4));
            if r.state != ports::PortState::Open {
                return down(format!("porta {} {}", port, r.state_label.to_lowercase()));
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
                Err(e) if e.is_timeout() => return down("sem resposta em 10 s"),
                Err(e) if e.is_connect() => return down("não conectou (porta fechada, DNS ou firewall)"),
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
        CheckSpec::Internet { speed_every_min } => {
            let Some(ip) = stun::public_ip().map(|i| i.to_string()) else {
                return down("sem IP público (STUN não respondeu)");
            };
            let mut o = Outcome {
                ok: true,
                level: Level::Ok,
                detail: format!("IP público {ip}"),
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
                        o.reason = format!("bufferbloat nota {}", b.grade);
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
