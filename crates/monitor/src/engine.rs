//! O agendador: roda cada verificação no seu intervalo, guarda o histórico, decide quando um item
//! caiu/normalizou (com N verificações seguidas, para não alertar por um pacote perdido) e avisa.

use comunic_core::{tr, trf};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use comunic_core::verdict::Level;

use crate::alerts::Subject;
use crate::checks::{self, Memory, Outcome};
use crate::config::{Alerts, Config, Target};
use crate::store::{Event, Store, Summary};

/// Verificações rodando ao mesmo tempo, no máximo.
const MAX_PARALLEL: usize = 16;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Chamado a cada evento (o app mostra a notificação e atualiza a bandeja).
pub type EventHook = Box<dyn Fn(&Subject, &Event) + Send + Sync>;

struct State {
    status: Level,
    reason: String,
    since: i64,
    pending: Option<(Level, u32)>,
    last: Option<Outcome>,
    last_ts: Option<i64>,
    next_due: Instant,
    running: bool,
    mem: Memory,
}

impl State {
    fn new() -> Self {
        State {
            status: Level::NoData,
            reason: String::new(),
            since: now(),
            pending: None,
            last: None,
            last_ts: None,
            next_due: Instant::now(),
            running: false,
            mem: Memory::default(),
        }
    }
}

/// Mudança de estado que vira evento.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub level: Level,
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
}

fn ago(secs: i64) -> String {
    match secs {
        s if s < 90 => format!("{s} s"),
        s if s < 5400 => trf!("{} min", "{} min", "{} 分钟", s / 60),
        s if s < 172_800 => trf!("{} h {} min", "{} h {} min", "{} 小时 {} 分钟", s / 3600, (s % 3600) / 60),
        s => trf!("{} dias", "{} days", "{} 天", s / 86_400),
    }
}

/// Decide se o resultado muda o estado do item (com histerese).
fn observe(st: &mut State, name: &str, o: &Outcome, alerts: &Alerts, ts: i64) -> Option<Transition> {
    let cand = o.level;
    if cand == st.status {
        st.pending = None;
        if !o.reason.is_empty() {
            st.reason = o.reason.clone();
        }
        return None;
    }
    let first = st.status == Level::NoData;
    let needed = if first && cand == Level::Ok {
        1
    } else if cand > st.status || first {
        alerts.fail_after
    } else {
        alerts.recover_after
    };
    let count = match st.pending {
        Some((l, n)) if l == cand => n + 1,
        _ => 1,
    };
    st.pending = Some((cand, count));
    if count < needed.max(1) {
        return None;
    }
    let prev = st.status;
    let lasted = ts - st.since;
    st.status = cand;
    st.since = ts;
    st.pending = None;
    st.reason = o.reason.clone();
    if prev == Level::NoData && cand == Level::Ok {
        return None;
    }
    let reason = if o.reason.is_empty() { o.detail.clone() } else { o.reason.clone() };
    Some(match cand {
        Level::Critical if !o.ok => Transition {
            level: cand,
            kind: "down",
            title: trf!("{name} caiu", "{name} is down", "{name} 已中断"),
            detail: reason,
        },
        Level::Critical => Transition {
            level: cand,
            kind: "degraded",
            title: trf!("{name} crítico", "{name} critical", "{name} 严重"),
            detail: reason,
        },
        Level::Warning if prev == Level::Critical => Transition {
            level: cand,
            kind: "improved",
            title: trf!(
                "{name} voltou, com atenção",
                "{name} is back, with warnings",
                "{name} 已恢复，但有警告"
            ),
            detail: trf!("{reason} (após {})", "{reason} (after {})", "{reason}（持续 {}）", ago(lasted)),
        },
        Level::Warning => Transition {
            level: cand,
            kind: "degraded",
            title: trf!("{name} em atenção", "{name} in warning", "{name} 处于注意状态"),
            detail: reason,
        },
        _ => Transition {
            level: Level::Ok,
            kind: "recovered",
            title: trf!("{name} normalizou", "{name} recovered", "{name} 已恢复"),
            detail: trf!(
                "{} após {}",
                "{} after {}",
                "{}（持续 {}）",
                if o.detail.is_empty() { "respondendo".into() } else { o.detail.clone() },
                ago(lasted)
            ),
        },
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetView {
    pub id: String,
    pub name: String,
    pub group: String,
    pub kind: &'static str,
    pub address: String,
    pub enabled: bool,
    pub interval_s: u32,
    pub status: Level,
    pub reason: String,
    pub since: i64,
    pub last: Option<Outcome>,
    pub last_ts: Option<i64>,
    pub spark: Vec<Option<f64>>,
    pub day: Summary,
    /// Gerado por um PABX Yeastar (id): edita-se no menu Yeastar.
    pub owner: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusReport {
    pub version: &'static str,
    pub host: String,
    pub started: i64,
    pub targets: Vec<TargetView>,
    pub last_event_id: i64,
    pub webhook: bool,
    pub email: bool,
}

pub struct Monitor {
    pub dir: PathBuf,
    pub started: i64,
    pub host: String,
    pub store: Store,
    cfg: RwLock<Config>,
    states: Mutex<HashMap<String, State>>,
    running: AtomicUsize,
    stop: AtomicBool,
    alerts_tx: Mutex<mpsc::Sender<(Subject, Event)>>,
    hook: RwLock<Option<EventHook>>,
    /// PABX Yeastar acompanhados pela API.
    pub pbx: crate::pbx::Manager,
}

pub fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "computador".into())
}

impl Monitor {
    /// Abre configuração e histórico da pasta e começa a agendar.
    pub fn start(dir: &Path) -> Result<Arc<Monitor>, String> {
        let store = Store::open(&dir.join("monitor.db"))?;
        let cfg = Config::load(dir);
        let (tx, rx) = mpsc::channel();
        let m = Arc::new(Monitor {
            dir: dir.to_path_buf(),
            started: now(),
            host: hostname(),
            store,
            cfg: RwLock::new(cfg),
            states: Mutex::new(HashMap::new()),
            running: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            alerts_tx: Mutex::new(tx),
            hook: RwLock::new(None),
            pbx: crate::pbx::Manager::default(),
        });
        m.pbx.sync(&m.config().pbx, Arc::downgrade(&m));
        let me = Arc::clone(&m);
        std::thread::Builder::new()
            .name("monitor-alerts".into())
            .spawn(move || me.alert_loop(rx))
            .map_err(|e| e.to_string())?;
        let me = Arc::clone(&m);
        std::thread::Builder::new()
            .name("monitor".into())
            .spawn(move || me.scheduler())
            .map_err(|e| e.to_string())?;
        Ok(m)
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.pbx.stop_all();
    }

    /// Situação de cada PABX Yeastar.
    pub fn pbx_views(&self) -> Vec<crate::pbx::PbxView> {
        let mut views = self.pbx.views(&self.config().pbx);
        let status = self.status();
        for v in &mut views {
            v.infra = status
                .targets
                .iter()
                .filter(|t| t.owner.as_deref() == Some(v.id.as_str()))
                .cloned()
                .collect();
            // o pior entre API/troncos/ramais e a infraestrutura
            if let Some(worst) = v.infra.iter().filter(|t| t.status > v.status).max_by_key(|t| t.status) {
                v.status = worst.status;
                v.reason = format!(
                    "{}: {}",
                    worst.name.split(" · ").last().unwrap_or(""),
                    if worst.reason.is_empty() {
                        tr!("sem resposta", "no answer", "无响应")
                    } else {
                        &worst.reason
                    }
                );
            }
        }
        views
    }

    /// Registra quem recebe cada evento (notificação do app).
    pub fn on_event(&self, f: EventHook) {
        *self.hook.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(f);
    }

    /// Webhook na hora; e-mail agrupando o que acontecer em 20 s.
    fn alert_loop(&self, rx: mpsc::Receiver<(Subject, Event)>) {
        while let Ok(first) = rx.recv() {
            let mut batch = vec![first];
            let end = Instant::now() + Duration::from_secs(20);
            let cfg = self.config();
            for (t, e) in &batch {
                self.webhook(&cfg.alerts, t, e);
            }
            if cfg.alerts.email.enabled {
                while let Ok(x) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    self.webhook(&cfg.alerts, &x.0, &x.1);
                    batch.push(x);
                }
                let (s, txt, html) =
                    crate::alerts::events_email(&self.host, &batch, cfg.alerts.email.tz_offset_min);
                if let Err(e) = crate::alerts::send_email(&cfg.alerts.email, &s, &txt, &html) {
                    log::error!("e-mail de alerta não enviado: {e}");
                    self.store.add_event(
                        "_monitor",
                        now(),
                        Level::Warning,
                        "alert_failed",
                        tr!("E-mail de alerta não enviado", "Alert email not sent", "告警邮件未发送"),
                        &e,
                    );
                }
            }
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
        }
    }

    fn webhook(&self, a: &Alerts, t: &Subject, e: &Event) {
        if a.webhook_url.is_empty() {
            return;
        }
        if let Err(err) = crate::alerts::post(&a.webhook_url, &self.payload(t, e)) {
            log::error!("webhook não enviado: {err}");
            self.store.add_event(
                "_monitor",
                now(),
                Level::Warning,
                "alert_failed",
                tr!("Webhook não respondeu", "Webhook did not answer", "Webhook 无响应"),
                &err,
            );
        }
    }

    /// Resumo das últimas 24 h (texto, HTML).
    pub fn report(&self) -> (String, String, String) {
        let st = self.status();
        let tz = self.config().alerts.email.tz_offset_min;
        let day = now() - 86_400;
        let events = self.store.events(None, None, 500);
        let events: Vec<_> = events.into_iter().filter(|e| e.ts >= day && e.target != "_monitor").collect();
        let bad = st.targets.iter().filter(|t| t.enabled && t.status >= Level::Warning).count();
        let subject = trf!(
            "{} Relatório do Monitor {} — {} itens, {} com problema, {} eventos em 24 h",
            "{} Monitor report {} — {} items, {} with problems, {} events in 24 h",
            "{} 监控报告 {} — {} 项，{} 项有问题，24 小时内 {} 个事件",
            if bad > 0 { "🟡" } else { "🟢" },
            st.host,
            st.targets.len(),
            bad,
            events.len()
        );
        let mut text = trf!(
            "Monitor do Comunic - Voip Tools em {}\nÚltimas 24 horas\n\n",
            "Comunic - Voip Tools Monitor on {}\nLast 24 hours\n\n",
            "Comunic - Voip Tools 监控（{}）\n最近 24 小时\n\n",
            st.host
        );
        let mut rows = String::new();
        for t in &st.targets {
            let up = t
                .day
                .uptime
                .map(|u| format!("{}%", comunic_core::net::br(u, if u > 0.0 && u < 100.0 { 2 } else { 0 })))
                .unwrap_or("—".into());
            let ms =
                t.day.avg_ms.map(|m| format!("{} ms", comunic_core::net::br(m, 0))).unwrap_or("—".into());
            text.push_str(&trf!(
                "• {} ({}) — disponibilidade {up}, média {ms}\n",
                "• {} ({}) — availability {up}, average {ms}\n",
                "• {}（{}）— 可用性 {up}，平均 {ms}\n",
                t.name,
                t.address
            ));
            rows.push_str(&format!(
                "<tr><td style=\"padding:7px 10px;border-bottom:1px solid #E3E8EF\"><span style=\"display:inline-block;width:9px;height:9px;border-radius:50%;background:{}\"></span> <b>{}</b><br><span style=\"color:#5B6B82;font-family:monospace\">{}</span></td>\
                 <td style=\"padding:7px 10px;border-bottom:1px solid #E3E8EF;text-align:right\">{up}</td><td style=\"padding:7px 10px;border-bottom:1px solid #E3E8EF;text-align:right\">{ms}</td></tr>",
                match t.status { Level::Critical => "#E5484D", Level::Warning => "#F5A524", Level::Ok => "#2BB673", Level::NoData => "#8A94A6" },
                t.name.replace('<', "&lt;"),
                t.address.replace('<', "&lt;")
            ));
        }
        let mut ev = String::new();
        if !events.is_empty() {
            text.push_str(tr!("\nEventos:\n", "\nEvents:\n", "\n事件：\n"));
            for e in events.iter().take(50) {
                let when = crate::alerts::fmt_time_tz(e.ts, tz);
                text.push_str(&format!("  {when}  {} — {}\n", e.title, e.detail));
                ev.push_str(&format!(
                    "<li><span style=\"color:#5B6B82\">{when}</span> <b>{}</b> — {}</li>",
                    e.title.replace('<', "&lt;"),
                    e.detail.replace('<', "&lt;")
                ));
            }
        }
        let html = crate::alerts::wrap(
            &trf!("Relatório diário · {}", "Daily report · {}", "每日报告 · {}", st.host),
            &format!(
                "<table style=\"border-collapse:collapse;width:100%;font-size:14px\"><tr style=\"color:#5B6B82;font-size:12px;text-align:left\"><th style=\"padding:6px 10px\">{}</th><th style=\"padding:6px 10px;text-align:right\">{}</th><th style=\"padding:6px 10px;text-align:right\">{}</th></tr>{rows}</table>{}",
                tr!("Item", "Item", "项目"),
                tr!("Disponibilidade 24 h", "24 h availability", "24 小时可用性"),
                tr!("Média", "Average", "平均"),
                if ev.is_empty() {
                    format!(
                        "<p style=\"color:#2BB673\">{}</p>",
                        tr!(
                            "Nenhuma queda ou alerta nas últimas 24 horas.",
                            "No outages or alerts in the last 24 hours.",
                            "最近 24 小时内没有中断或告警。"
                        )
                    )
                } else {
                    format!(
                        "<h3 style=\"font-size:15px;margin:18px 0 6px\">{}</h3><ul style=\"padding-left:18px;font-size:14px\">{ev}</ul>",
                        tr!("Eventos", "Events", "事件")
                    )
                }
            ),
        );
        (subject, text, html)
    }

    /// Envia o relatório diário na hora marcada (uma vez por dia).
    fn maybe_report(&self, cfg: &Config) {
        let e = &cfg.alerts.email;
        if !e.enabled || !e.daily_report {
            return;
        }
        let local = now() + e.tz_offset_min as i64 * 60;
        let (day, hour) = (local.div_euclid(86_400), local.rem_euclid(86_400) / 3600);
        if hour != e.report_hour as i64 {
            return;
        }
        let mark = self.dir.join("relatorio-dia");
        if std::fs::read_to_string(&mark).ok().and_then(|s| s.trim().parse::<i64>().ok()) == Some(day) {
            return;
        }
        let _ = std::fs::write(&mark, day.to_string());
        let (s, txt, html) = self.report();
        if let Err(err) = crate::alerts::send_email(e, &s, &txt, &html) {
            log::error!("relatório diário não enviado: {err}");
            self.store.add_event(
                "_monitor",
                now(),
                Level::Warning,
                "alert_failed",
                tr!("Relatório diário não enviado", "Daily report not sent", "每日报告未发送"),
                &err,
            );
        }
    }

    pub fn config(&self) -> Config {
        self.cfg.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Salva a configuração e religa os acompanhamentos de PABX.
    pub fn apply_config(self: &Arc<Self>, new: Config) -> Result<Config, String> {
        let c = self.set_config(new)?;
        self.pbx.sync(&c.pbx, Arc::downgrade(self));
        Ok(c)
    }

    pub fn set_config(&self, new: Config) -> Result<Config, String> {
        let old = self.config();
        let c = Config::accept(new, &old)?;
        c.save(&self.dir)?;
        *self.cfg.write().unwrap_or_else(std::sync::PoisonError::into_inner) = c.clone();
        // alvos alterados recomeçam do zero
        let mut st = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (all, old_all) = (c.all_targets(), old.all_targets());
        for t in &all {
            if old_all.iter().find(|o| o.id == t.id).is_some_and(|o| o.check != t.check) {
                st.remove(&t.id);
            }
        }
        st.retain(|id, _| all.iter().any(|t| &t.id == id));
        Ok(c)
    }

    /// Verifica agora (fora do agendamento).
    pub fn check_now(&self, id: &str) {
        if let Some(s) = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_mut(id) {
            s.next_due = Instant::now();
        }
    }

    fn scheduler(self: Arc<Self>) {
        let mut last_prune = Instant::now() - Duration::from_secs(3000);
        while !self.stop.load(Ordering::Relaxed) {
            let cfg = self.config();
            if last_prune.elapsed() >= Duration::from_secs(3600) {
                last_prune = Instant::now();
                let keep: Vec<String> = cfg.all_targets().iter().map(|t| t.id.clone()).collect();
                let mut keep = keep;
                keep.push("_monitor".into());
                keep.extend(cfg.pbx.iter().map(|p| format!("pbx:{}", p.id)));
                self.store.prune(now(), cfg.retention_days, &keep);
            }
            self.maybe_report(&cfg);
            for t in cfg.all_targets().iter().filter(|t| t.enabled) {
                if self.running.load(Ordering::Relaxed) >= MAX_PARALLEL {
                    break;
                }
                let mem = {
                    let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let s = states.entry(t.id.clone()).or_insert_with(State::new);
                    if s.running || Instant::now() < s.next_due {
                        continue;
                    }
                    s.running = true;
                    s.next_due = Instant::now() + Duration::from_secs(t.interval() as u64);
                    std::mem::take(&mut s.mem)
                };
                self.running.fetch_add(1, Ordering::Relaxed);
                let me = Arc::clone(&self);
                let t = t.clone();
                let alerts = cfg.alerts.clone();
                std::thread::spawn(move || me.run_one(t, alerts, mem));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn run_one(&self, t: Target, alerts: Alerts, mut mem: Memory) {
        let o = checks::run(&t.check, &t.thresholds, &alerts, &mut mem);
        let ts = now();
        self.store.add_sample(&t.id, ts, &o);
        let mut events = Vec::new();
        {
            let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(s) = states.get_mut(&t.id) {
                s.running = false;
                s.mem = mem;
                if let Some(tr) = observe(s, &t.name, &o, &alerts, ts) {
                    events.push(tr);
                }
                s.last = Some(o.clone());
                s.last_ts = Some(ts);
            }
        }
        self.running.fetch_sub(1, Ordering::Relaxed);
        if let Some(from) = o.extra.get("path_changed_from").and_then(|v| v.as_str()) {
            let to = o.extra.get("path").and_then(|v| v.as_str()).unwrap_or("?");
            events.push(Transition {
                level: Level::Warning,
                kind: "route_changed",
                title: trf!("{}: a rota mudou", "{}: the route changed", "{}：路由已变化", t.name),
                detail: trf!("antes {from}; agora {to}", "before {from}; now {to}", "之前 {from}；现在 {to}"),
            });
        }
        if let Some(from) = o.extra.get("ip_changed_from").and_then(|v| v.as_str()) {
            let to = o.extra.get("public_ip").and_then(|v| v.as_str()).unwrap_or("?");
            events.push(Transition {
                level: Level::Warning,
                kind: "ip_changed",
                title: trf!("{}: IP público mudou", "{}: public IP changed", "{}：公网 IP 已变化", t.name),
                detail: trf!(
                    "de {from} para {to} (troca de IP, link de backup ou queda do link principal)",
                    "from {from} to {to} (IP change, backup link or main link down)",
                    "从 {from} 变为 {to}（IP 更换、备用链路或主链路中断）"
                ),
            });
        }
        let subject = Subject::from(&t);
        for e in events {
            self.emit(&subject, ts, e.level, e.kind, &e.title, &e.detail);
        }
    }

    /// Grava o evento e dispara notificação, webhook e e-mail (respeitando "avisar atenção").
    pub fn emit(&self, s: &Subject, ts: i64, level: Level, kind: &str, title: &str, detail: &str) {
        let ev = self.store.add_event(&s.id, ts, level, kind, title, detail);
        let alerts = self.config().alerts;
        if alerts.warnings || level != Level::Warning || kind == "improved" {
            if let Some(h) = self.hook.read().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
                h(s, &ev);
            }
            let _ = self
                .alerts_tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send((s.clone(), ev));
        }
    }

    pub fn payload(&self, t: &Subject, e: &Event) -> serde_json::Value {
        crate::alerts::payload(&self.host, t, e)
    }

    pub fn status(&self) -> StatusReport {
        let cfg = self.config();
        let day = now() - 86_400;
        let states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let targets = cfg
            .all_targets()
            .iter()
            .map(|t| {
                let s = states.get(&t.id);
                TargetView {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    group: t.group.clone(),
                    kind: t.check.kind(),
                    address: t.check.address(),
                    enabled: t.enabled,
                    interval_s: t.interval(),
                    status: if t.enabled { s.map_or(Level::NoData, |s| s.status) } else { Level::NoData },
                    reason: s.map(|s| s.reason.clone()).unwrap_or_default(),
                    since: s.map_or(self.started, |s| s.since),
                    last: s.and_then(|s| s.last.clone()),
                    last_ts: s.and_then(|s| s.last_ts),
                    spark: self.store.recent(&t.id, 40),
                    day: self.store.summary(&t.id, day),
                    owner: t.id.strip_prefix("pbx:").and_then(|r| r.split(':').next()).map(String::from),
                }
            })
            .collect();
        StatusReport {
            version: comunic_core::VERSION,
            host: self.host.clone(),
            started: self.started,
            targets,
            last_event_id: self.store.last_event_id(),
            webhook: !cfg.alerts.webhook_url.is_empty(),
            email: cfg.alerts.email.enabled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(level: Level, ok: bool) -> Outcome {
        Outcome {
            ok,
            level,
            reason: if level == Level::Ok { String::new() } else { "sem resposta".into() },
            detail: "x".into(),
            ..Default::default()
        }
    }

    #[test]
    fn hysteresis() {
        let a = Alerts::default(); // cai após 3, normaliza após 2
        let mut s = State::new();
        assert_eq!(observe(&mut s, "PABX", &out(Level::Ok, true), &a, 0), None);
        assert_eq!(s.status, Level::Ok);
        // uma falha isolada não alerta
        assert_eq!(observe(&mut s, "PABX", &out(Level::Critical, false), &a, 10), None);
        assert_eq!(observe(&mut s, "PABX", &out(Level::Ok, true), &a, 20), None);
        assert!(observe(&mut s, "PABX", &out(Level::Critical, false), &a, 30).is_none());
        assert!(observe(&mut s, "PABX", &out(Level::Critical, false), &a, 40).is_none());
        let t = observe(&mut s, "PABX", &out(Level::Critical, false), &a, 50).unwrap();
        assert_eq!((t.kind, t.title.as_str()), ("down", "PABX caiu"));
        assert!(observe(&mut s, "PABX", &out(Level::Ok, true), &a, 650).is_none());
        let t = observe(&mut s, "PABX", &out(Level::Ok, true), &a, 660).unwrap();
        assert_eq!(t.kind, "recovered");
        assert!(t.detail.contains("10 min"), "{}", t.detail);
    }

    #[test]
    fn runs_checks_and_records_events() {
        let dir = std::env::temp_dir().join(format!("cvt-mon-eng-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = Monitor::start(&dir).unwrap();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let mut cfg = Config::default();
        cfg.alerts.fail_after = 1;
        cfg.targets.push(Target {
            id: String::new(),
            name: "Porta aberta".into(),
            group: String::new(),
            enabled: true,
            interval_s: 5,
            check: crate::config::CheckSpec::Tcp { host: "127.0.0.1".into(), port, tls: false },
            thresholds: Default::default(),
        });
        cfg.targets.push(Target {
            id: String::new(),
            name: "Porta fechada".into(),
            group: String::new(),
            enabled: true,
            interval_s: 5,
            check: crate::config::CheckSpec::Tcp { host: "127.0.0.1".into(), port: 1, tls: false },
            thresholds: Default::default(),
        });
        m.set_config(cfg).unwrap();
        // no Windows a porta local fechada leva ~2 s para recusar: espera até 10 s
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && m.status().targets.iter().any(|t| t.status == Level::NoData) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let s = m.status();
        assert_eq!(s.targets[0].status, Level::Ok, "{:?}", s.targets[0]);
        assert_eq!(s.targets[1].status, Level::Critical);
        let ev = m.store.events(None, None, 10);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].title, "Porta fechada caiu");
        m.shutdown();
        drop(l);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
