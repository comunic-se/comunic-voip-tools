//! Acompanhamento dos PABX Yeastar: uma thread por PABX consulta a API a cada minuto e mantém um
//! WebSocket de eventos para saber na hora quando ramal ou tronco cai. Mudanças viram eventos do
//! Monitor (notificação, webhook e e-mail).

use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use comunic_core::verdict::Level;

use crate::alerts::Subject;
use crate::config::Pbx;
use crate::engine::{now, Monitor};
use crate::yeastar::{self, ApiError, Client, Extension, LiveEvent, SystemInfo, Trunk};

const POLL: Duration = Duration::from_secs(60);
/// Credencial recusada: espera antes de tentar de novo (o PABX bloqueia o IP após várias falhas).
const AUTH_BACKOFF: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Serialize)]
pub struct TrunkView {
    #[serde(flatten)]
    pub trunk: Trunk,
    pub label: &'static str,
    pub bad: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PbxView {
    pub id: String,
    pub name: String,
    pub group: String,
    pub url: String,
    pub enabled: bool,
    pub status: Level,
    /// Por que não está OK.
    pub reason: String,
    pub error: Option<String>,
    /// WebSocket de eventos conectado (atualização na hora).
    pub live: bool,
    pub system: Option<SystemInfo>,
    pub extensions: Vec<Extension>,
    pub trunks: Vec<TrunkView>,
    pub watch: Vec<String>,
    pub ext_total: usize,
    pub ext_online: usize,
    pub sip_online: usize,
    pub trunks_bad: usize,
    pub last_poll: Option<i64>,
    pub since: i64,
}

impl PbxView {
    fn new(p: &Pbx) -> Self {
        PbxView {
            id: p.id.clone(),
            name: p.name.clone(),
            group: p.group.clone(),
            url: yeastar::base_url(&p.url),
            enabled: p.enabled,
            status: Level::NoData,
            reason: String::new(),
            error: None,
            live: false,
            system: None,
            extensions: vec![],
            trunks: vec![],
            watch: p.watch.clone(),
            ext_total: 0,
            ext_online: 0,
            sip_online: 0,
            trunks_bad: 0,
            last_poll: None,
            since: now(),
        }
    }
}

/// O que mudou entre duas leituras e merece evento.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub level: Level,
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
}

/// Compara troncos e ramais vigiados. `first` = primeira leitura (só avisa o que já está ruim).
pub fn diff(cfg: &Pbx, old: &PbxView, trunks: &[Trunk], exts: &[Extension], first: bool) -> Vec<Change> {
    let mut out = Vec::new();
    if cfg.alert_trunks {
        for t in trunks {
            let (label, bad) = yeastar::trunk_status(t.status);
            let was = old.trunks.iter().find(|o| o.trunk.name == t.name).map(|o| o.bad);
            match (was, bad) {
                (Some(false), true) | (None, true) => out.push(Change {
                    level: Level::Critical,
                    kind: "down",
                    title: format!("{}: tronco {} caiu", cfg.name, t.name),
                    detail: format!("{label} ({})", if t.host.is_empty() { &t.kind } else { &t.host }),
                }),
                (Some(true), false) if !first => out.push(Change {
                    level: Level::Ok,
                    kind: "recovered",
                    title: format!("{}: tronco {} normalizou", cfg.name, t.name),
                    detail: label.to_string(),
                }),
                _ => {}
            }
        }
    }
    for w in &cfg.watch {
        let Some(e) = exts.iter().find(|e| &e.number == w) else { continue };
        let was = old.extensions.iter().find(|o| &o.number == w).map(|o| o.sip);
        let who = if e.name.is_empty() { e.number.clone() } else { format!("{} ({})", e.number, e.name) };
        match (was, e.sip) {
            (Some(true), false) | (None, false) => out.push(Change {
                level: Level::Warning,
                kind: "degraded",
                title: format!("{}: ramal {who} desregistrou", cfg.name),
                detail: "o telefone SIP não está registrado no PABX".into(),
            }),
            (Some(false), true) if !first => out.push(Change {
                level: Level::Ok,
                kind: "recovered",
                title: format!("{}: ramal {who} registrou", cfg.name),
                detail: e.sip_ip.clone().map(|ip| format!("telefone em {ip}")).unwrap_or_default(),
            }),
            _ => {}
        }
    }
    out
}

/// Aplica uma leitura completa: troncos, ramais, contagens e o nível geral.
fn apply(v: &mut PbxView, trunks: Vec<Trunk>, exts: Vec<Extension>) {
    v.trunks = trunks
        .into_iter()
        .map(|t| {
            let (label, bad) = yeastar::trunk_status(t.status);
            TrunkView { trunk: t, label, bad }
        })
        .collect();
    v.extensions = exts;
    recount(v);
}

fn recount(v: &mut PbxView) {
    v.ext_total = v.extensions.len();
    v.ext_online = v.extensions.iter().filter(|e| e.any_online()).count();
    v.sip_online = v.extensions.iter().filter(|e| e.sip).count();
    v.trunks_bad = v.trunks.iter().filter(|t| t.bad).count();
    let watched_off: Vec<&str> = v
        .watch
        .iter()
        .filter(|w| v.extensions.iter().any(|e| &e.number == *w && !e.sip))
        .map(String::as_str)
        .collect();
    let (status, reason) = if v.trunks_bad > 0 {
        let names: Vec<&str> = v.trunks.iter().filter(|t| t.bad).map(|t| t.trunk.name.as_str()).collect();
        (Level::Critical, format!("tronco fora: {}", names.join(", ")))
    } else if !watched_off.is_empty() {
        (Level::Warning, format!("ramal sem registro: {}", watched_off.join(", ")))
    } else {
        (Level::Ok, String::new())
    };
    if status != v.status {
        v.since = now();
    }
    v.status = status;
    v.reason = reason;
}

struct Worker {
    cfg: Pbx,
    stop: Arc<AtomicBool>,
    poke: Arc<AtomicBool>,
    view: Arc<Mutex<PbxView>>,
}

#[derive(Default)]
pub struct Manager {
    workers: Mutex<HashMap<String, Worker>>,
}

impl Manager {
    /// Liga, desliga e reinicia os acompanhamentos conforme a configuração.
    pub fn sync(&self, list: &[Pbx], m: Weak<Monitor>) {
        let mut w = self.workers.lock().unwrap();
        w.retain(|id, wk| {
            let keep = list.iter().any(|p| &p.id == id && *p == wk.cfg && p.enabled);
            if !keep {
                wk.stop.store(true, Ordering::Relaxed);
            }
            keep
        });
        for p in list.iter().filter(|p| p.enabled) {
            if w.contains_key(&p.id) {
                continue;
            }
            let wk = Worker {
                cfg: p.clone(),
                stop: Arc::new(AtomicBool::new(false)),
                poke: Arc::new(AtomicBool::new(true)),
                view: Arc::new(Mutex::new(PbxView::new(p))),
            };
            spawn(&wk, m.clone());
            w.insert(p.id.clone(), wk);
        }
    }

    pub fn views(&self, list: &[Pbx]) -> Vec<PbxView> {
        let w = self.workers.lock().unwrap();
        list.iter()
            .map(|p| {
                w.get(&p.id).map(|wk| wk.view.lock().unwrap().clone()).unwrap_or_else(|| PbxView::new(p))
            })
            .collect()
    }

    /// Consulta agora (fora do minuto).
    pub fn refresh(&self, id: &str) {
        if let Some(wk) = self.workers.lock().unwrap().get(id) {
            wk.poke.store(true, Ordering::Relaxed);
        }
    }

    pub fn stop_all(&self) {
        for wk in self.workers.lock().unwrap().values() {
            wk.stop.store(true, Ordering::Relaxed);
        }
    }
}

fn subject(p: &Pbx) -> Subject {
    Subject {
        id: format!("pbx:{}", p.id),
        name: p.name.clone(),
        group: p.group.clone(),
        kind: "yeastar".into(),
        address: yeastar::base_url(&p.url),
    }
}

fn emit(m: &Weak<Monitor>, p: &Pbx, changes: Vec<Change>) {
    let Some(m) = m.upgrade() else { return };
    let s = subject(p);
    for c in changes {
        m.emit(&s, now(), c.level, c.kind, &c.title, &c.detail);
    }
}

fn spawn(wk: &Worker, m: Weak<Monitor>) {
    let cfg = wk.cfg.clone();
    let (stop, poke, view) = (Arc::clone(&wk.stop), Arc::clone(&wk.poke), Arc::clone(&wk.view));
    let client =
        Arc::new(Mutex::new(Client::new(&cfg.url, &cfg.client_id, &cfg.client_secret, cfg.insecure_tls)));
    let auth_ok = Arc::new(AtomicBool::new(false));

    // Consultas periódicas
    {
        let (cfg, stop, view, client, m, auth_ok) = (
            cfg.clone(),
            Arc::clone(&stop),
            Arc::clone(&view),
            Arc::clone(&client),
            m.clone(),
            Arc::clone(&auth_ok),
        );
        std::thread::spawn(move || {
            let mut next = Instant::now();
            let mut sys_at: Option<Instant> = None;
            let mut fails = 0u32;
            let mut down_sent = false;
            let mut first = true;
            while !stop.load(Ordering::Relaxed) {
                if Instant::now() < next && !poke.swap(false, Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
                next = Instant::now() + POLL;
                let res = {
                    let mut c = client.lock().unwrap();
                    let sys = if sys_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(600)) {
                        Some(c.system())
                    } else {
                        None
                    };
                    sys.transpose().and_then(|s| Ok((s, c.trunks()?, c.extensions()?)))
                };
                match res {
                    Ok((sys, trunks, exts)) => {
                        auth_ok.store(true, Ordering::Relaxed);
                        if sys.is_some() {
                            sys_at = Some(Instant::now());
                        }
                        let changes = {
                            let mut v = view.lock().unwrap();
                            let ch = diff(&cfg, &v, &trunks, &exts, first);
                            if let Some(s) = sys {
                                v.system = Some(s);
                            }
                            v.error = None;
                            v.last_poll = Some(now());
                            apply(&mut v, trunks, exts);
                            ch
                        };
                        first = false;
                        let mut changes = changes;
                        if down_sent {
                            changes.insert(
                                0,
                                Change {
                                    level: Level::Ok,
                                    kind: "recovered",
                                    title: format!("{}: API do PABX voltou a responder", cfg.name),
                                    detail: String::new(),
                                },
                            );
                            down_sent = false;
                        }
                        fails = 0;
                        emit(&m, &cfg, changes);
                    }
                    Err(e) => {
                        fails += 1;
                        let auth = matches!(e, ApiError::Auth(_));
                        {
                            let mut v = view.lock().unwrap();
                            v.error = Some(e.to_string());
                            if auth || fails >= 3 {
                                if v.status != Level::Critical {
                                    v.since = now();
                                }
                                v.status = Level::Critical;
                                v.reason = if auth {
                                    "credenciais da API recusadas".into()
                                } else {
                                    "API sem resposta".into()
                                };
                            }
                        }
                        if (auth || fails == 3) && !down_sent {
                            down_sent = true;
                            emit(
                                &m,
                                &cfg,
                                vec![Change {
                                    level: Level::Critical,
                                    kind: "down",
                                    title: if auth {
                                        format!("{}: acesso à API recusado", cfg.name)
                                    } else {
                                        format!("{}: PABX sem resposta pela API", cfg.name)
                                    },
                                    detail: e.to_string(),
                                }],
                            );
                        }
                        if auth {
                            auth_ok.store(false, Ordering::Relaxed);
                            next = Instant::now() + AUTH_BACKOFF;
                        }
                    }
                }
            }
        });
    }

    // Eventos ao vivo
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            if !auth_ok.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            let url = client.lock().unwrap().ws_url();
            let Ok(url) = url else {
                std::thread::sleep(Duration::from_secs(30));
                continue;
            };
            view.lock().unwrap().live = true;
            let r = yeastar::listen(&url, cfg.insecure_tls, &stop, |ev| {
                let changes = {
                    let mut v = view.lock().unwrap();
                    let before = v.clone();
                    match ev {
                        LiveEvent::ExtReg { ext, kind, registered, ip } => {
                            if let Some(e) = v.extensions.iter_mut().find(|e| e.number == ext) {
                                match kind.to_lowercase().as_str() {
                                    "sip" => {
                                        e.sip = registered;
                                        e.sip_ip = registered.then_some(ip).filter(|i| !i.is_empty());
                                    }
                                    "desktop" => e.linkus_desktop = registered,
                                    "mobile" | "pad" => e.linkus_mobile = registered,
                                    "web" => e.linkus_web = registered,
                                    _ => {}
                                }
                            }
                        }
                        LiveEvent::TrunkReg { name, status } => {
                            if let Some(t) = v.trunks.iter_mut().find(|t| t.trunk.name == name) {
                                t.trunk.status = status;
                                let (label, bad) = yeastar::trunk_status(status);
                                t.label = label;
                                t.bad = bad;
                            }
                        }
                    }
                    let trunks: Vec<Trunk> = v.trunks.iter().map(|t| t.trunk.clone()).collect();
                    let exts = v.extensions.clone();
                    recount(&mut v);
                    diff(&cfg, &before, &trunks, &exts, false)
                };
                emit(&m, &cfg, changes);
            });
            view.lock().unwrap().live = false;
            if r.is_err() && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(20));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pbx() -> Pbx {
        Pbx {
            id: "p1".into(),
            name: "Matriz".into(),
            group: String::new(),
            url: "pabx".into(),
            client_id: "id".into(),
            client_secret: "s".into(),
            insecure_tls: true,
            enabled: true,
            watch: vec!["1001".into()],
            alert_trunks: true,
        }
    }

    fn ext(n: &str, sip: bool) -> Extension {
        Extension { number: n.into(), sip, ..Default::default() }
    }

    fn trunk(n: &str, status: i64) -> Trunk {
        Trunk { id: 1, name: n.into(), kind: "register".into(), host: "sip.op.com:5060".into(), status }
    }

    #[test]
    fn detects_changes() {
        let p = pbx();
        let mut v = PbxView::new(&p);
        // primeira leitura: tudo bem, nada a avisar
        let ch = diff(&p, &v, &[trunk("Operadora", 1)], &[ext("1001", true), ext("1002", false)], true);
        assert!(ch.is_empty());
        apply(&mut v, vec![trunk("Operadora", 1)], vec![ext("1001", true), ext("1002", false)]);
        assert_eq!(v.status, Level::Ok);
        assert_eq!((v.ext_total, v.sip_online), (2, 1));
        // tronco cai e ramal vigiado desregistra (o 1002 não é vigiado)
        let ch = diff(&p, &v, &[trunk("Operadora", 41)], &[ext("1001", false), ext("1002", false)], false);
        assert_eq!(ch.len(), 2);
        assert_eq!(ch[0].title, "Matriz: tronco Operadora caiu");
        assert_eq!(ch[0].level, Level::Critical);
        assert!(ch[1].title.contains("ramal 1001"));
        apply(&mut v, vec![trunk("Operadora", 41)], vec![ext("1001", false)]);
        assert_eq!(v.status, Level::Critical);
        assert!(v.reason.contains("Operadora"));
        // volta
        let ch = diff(&p, &v, &[trunk("Operadora", 2)], &[ext("1001", true)], false);
        assert!(ch.iter().all(|c| c.kind == "recovered") && ch.len() == 2);
    }
}
