//! Comandos chamados pela interface. Testes demorados rodam fora da thread da janela
//! (`spawn_blocking`) e os contínuos mandam progresso por `Channel`, com cancelamento por id.

use comunic_core::history;
use comunic_core::net::{
    adapters, cgnat, connections, dns, health, internet, mtr, mtu, ping, ports, probe, resolve_v4, routes,
    scanner, sipalg, speed, stability, status, stun, wifi,
};
use comunic_core::quality::{estimate, Codec, Measurement, VoiceQuality};
use comunic_core::verdict::Finding;
use comunic_core::voip::{self, qualify, register};
use comunic_core::Cancel;
use comunic_core::{tr, trf};
use serde::Serialize;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Testes em andamento que a interface pode cancelar.
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<String, Cancel>>);

impl Jobs {
    fn start(&self, id: &str) -> Cancel {
        let c = Cancel::new();
        if let Some(old) =
            self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id.to_string(), c.clone())
        {
            old.cancel();
        }
        c
    }
    /// Tira da lista só se ainda for o mesmo teste (o técnico pode ter reiniciado com o mesmo id).
    fn finish(&self, id: &str, c: &Cancel) {
        let mut g = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if g.get(id).is_some_and(|x| x.same(c)) {
            g.remove(id);
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn engine_version() -> &'static str {
    comunic_core::VERSION
}

#[tauri::command]
pub fn estimate_mos(rtt_ms: f64, jitter_ms: f64, loss_pct: f64, codec: Codec) -> VoiceQuality {
    estimate(Measurement { rtt_ms, jitter_ms, loss_pct }, codec)
}

#[tauri::command]
pub async fn local_status() -> Result<status::LocalStatus, String> {
    blocking(status::local).await
}

#[tauri::command]
pub async fn public_ip() -> Result<Option<Ipv4Addr>, String> {
    blocking(status::public_ip).await
}

#[tauri::command]
pub async fn internet_status() -> Result<internet::InternetStatus, String> {
    blocking(internet::check).await
}

#[tauri::command]
pub async fn cgnat_status(public_ip: Option<Ipv4Addr>) -> Result<cgnat::CgnatResult, String> {
    blocking(move || cgnat::detect(public_ip)).await
}

#[tauri::command]
pub async fn sip_alg_status() -> Result<sipalg::AlgResult, String> {
    blocking(sipalg::detect).await
}

#[tauri::command]
pub async fn nat_type() -> Result<stun::NatResult, String> {
    blocking(stun::nat_test).await
}

#[derive(Serialize)]
pub struct AdaptersReport {
    adapters: Vec<adapters::Adapter>,
    warnings: Vec<Finding>,
}

#[tauri::command]
pub async fn list_adapters() -> Result<AdaptersReport, String> {
    blocking(|| {
        let adapters = adapters::list();
        let warnings = adapters::warnings(&adapters);
        AdaptersReport { adapters, warnings }
    })
    .await
}

#[tauri::command]
pub async fn run_health(
    job: String,
    on_event: Channel<health::HealthEvent>,
    jobs: State<'_, Jobs>,
) -> Result<health::HealthResult, String> {
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        health::run(&cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub async fn scan_default_range() -> Result<Option<String>, String> {
    blocking(scanner::default_range).await
}

#[tauri::command]
pub async fn start_scan(
    range: String,
    job: String,
    on_event: Channel<scanner::ScanEvent>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        scanner::scan(&range, &cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

fn target(t: &str) -> Result<Ipv4Addr, String> {
    resolve_v4(t).ok_or_else(|| {
        trf!("Não foi possível resolver \"{t}\".", "Could not resolve \"{t}\".", "无法解析“{t}”。")
    })
}

#[tauri::command]
pub async fn start_ping(
    target_host: String,
    job: String,
    on_event: Channel<ping::PingUpdate>,
    options: Option<ping::PingOptions>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    let ip = blocking(move || target(&target_host)).await??;
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let o = options.unwrap_or(ping::PingOptions { interval_ms: 500, ..Default::default() });
    let r = blocking(move || {
        ping::run_with(ip, o, &cancel, |u| {
            let _ = on_event.send(u.clone());
        });
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub async fn start_mtr(
    target_host: String,
    job: String,
    on_event: Channel<mtr::MtrSnapshot>,
    interval_ms: Option<u64>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    let ip = blocking(move || target(&target_host)).await??;
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let every = Duration::from_millis(interval_ms.unwrap_or(1000).clamp(200, 10_000));
    let r = blocking(move || {
        mtr::run(ip, 30, every, &cancel, |s| {
            let _ = on_event.send(s.clone());
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub fn cancel_job(job: String, jobs: State<'_, Jobs>) {
    if let Some(c) = jobs.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&job) {
        c.cancel();
    }
}

/// Abre a interface web de um dispositivo no navegador padrão (só http/https).
#[tauri::command]
pub fn open_web(url: String, app: tauri::AppHandle) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(tr!("endereço inválido", "invalid address", "地址无效").into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// ───────────────────────────────────────── menu Rede

#[derive(Serialize)]
pub struct Preset {
    name: &'static str,
    ports: &'static str,
}

#[tauri::command]
pub fn port_presets() -> Vec<Preset> {
    ports::PRESETS.iter().map(|(name, ports)| Preset { name, ports }).collect()
}

#[tauri::command]
pub async fn test_ports(
    host: String,
    spec: String,
    job: String,
    on_event: Channel<ports::PortEvent>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        ports::scan(&host, &spec, &cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub async fn list_connections() -> Result<Vec<connections::Connection>, String> {
    blocking(connections::list).await?
}

#[tauri::command]
pub async fn dns_sip(domain: String, server: Option<String>) -> Result<dns::SipDns, String> {
    let server = match server.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.parse().map_err(|_| {
            trf!("Servidor DNS inválido: \"{s}\".", "Invalid DNS server: \"{s}\".", "DNS 服务器无效：“{s}”。")
        })?),
        None => None,
    };
    blocking(move || dns::sip_lookup(&domain, server)).await?
}

#[tauri::command]
pub async fn dns_compare(name: String) -> Result<dns::DnsCompare, String> {
    blocking(move || dns::compare(&name)).await
}

#[tauri::command]
pub async fn list_routes() -> Result<Vec<routes::Route>, String> {
    blocking(routes::table).await
}

#[tauri::command]
pub async fn route_to(target: String) -> Result<routes::PathInfo, String> {
    blocking(move || routes::route_to(&target)).await?
}

#[tauri::command]
pub async fn mtu_check(target: String) -> Result<mtu::MtuResult, String> {
    blocking(move || mtu::check(&target)).await?
}

#[tauri::command]
pub async fn wifi_survey() -> Result<wifi::WifiSurvey, String> {
    blocking(wifi::survey).await
}

// ───────────────────────────────────────── Testes

#[tauri::command]
pub async fn start_speed(
    duration_s: Option<u64>,
    job: String,
    on_event: Channel<speed::SpeedEvent>,
    jobs: State<'_, Jobs>,
) -> Result<speed::SpeedResult, String> {
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let d = Duration::from_secs(duration_s.unwrap_or(10).clamp(5, 30));
    let r = blocking(move || {
        speed::run(&cancel, d, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub async fn stability_defaults() -> Result<Vec<stability::TargetSpec>, String> {
    blocking(stability::default_targets).await
}

#[tauri::command]
pub async fn start_stability(
    targets: Vec<stability::TargetSpec>,
    duration_s: u64,
    job: String,
    on_event: Channel<stability::StabilityReport>,
    jobs: State<'_, Jobs>,
) -> Result<stability::StabilityReport, String> {
    if targets.is_empty() {
        return Err(tr!(
            "Informe ao menos um destino.",
            "Enter at least one target.",
            "请至少填写一个目标。"
        )
        .into());
    }
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        // até 24 h: o teste guarda as amostras em memória
        stability::run(targets, Duration::from_secs(duration_s.clamp(10, 86_400)), &cancel, |s| {
            let _ = on_event.send(s.clone());
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub async fn sip_alg_heuristic(host: String, port: Option<u16>) -> Result<sipalg::HeuristicResult, String> {
    blocking(move || sipalg::heuristic(&host, port.unwrap_or(5060))).await?
}

fn history_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_data_dir().map(|d| d.join("historico")).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn history_save(entry: history::Entry, app: tauri::AppHandle) -> Result<history::Entry, String> {
    let dir = history_dir(&app)?;
    blocking(move || history::save(&dir, entry)).await?
}

#[tauri::command]
pub async fn history_list(app: tauri::AppHandle) -> Result<Vec<history::Summary>, String> {
    let dir = history_dir(&app)?;
    blocking(move || history::list(&dir)).await
}

#[tauri::command]
pub async fn history_get(id: String, app: tauri::AppHandle) -> Result<history::Entry, String> {
    let dir = history_dir(&app)?;
    blocking(move || history::get(&dir, &id)).await?
}

#[tauri::command]
pub async fn history_rename(
    id: String,
    label: String,
    app: tauri::AppHandle,
) -> Result<history::Entry, String> {
    let dir = history_dir(&app)?;
    blocking(move || history::rename(&dir, &id, &label)).await?
}

#[tauri::command]
pub async fn history_delete(id: String, app: tauri::AppHandle) -> Result<(), String> {
    let dir = history_dir(&app)?;
    blocking(move || history::delete(&dir, &id)).await?
}

// ───────────────────────────────────────── VoIP

#[tauri::command]
pub async fn voip_register(
    account: voip::Account,
    expires: Option<u32>,
    unregister: Option<bool>,
) -> Result<register::RegisterResult, String> {
    blocking(move || register::test(&account, expires.unwrap_or(120), unregister.unwrap_or(true))).await
}

#[tauri::command]
pub async fn start_qualify(
    targets: Vec<qualify::QualifyTarget>,
    interval_ms: Option<u64>,
    job: String,
    on_event: Channel<Vec<qualify::QualifyStat>>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    if targets.is_empty() {
        return Err(tr!(
            "Informe ao menos um servidor.",
            "Enter at least one server.",
            "请至少填写一个服务器。"
        )
        .into());
    }
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let every = Duration::from_millis(interval_ms.unwrap_or(2000).clamp(500, 60_000));
    let r = blocking(move || {
        qualify::run(targets, every, &cancel, |s| {
            let _ = on_event.send(s.to_vec());
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

#[tauri::command]
pub async fn start_udp_session(
    max_s: u64,
    job: String,
    on_event: Channel<stun::SessionEvent>,
    jobs: State<'_, Jobs>,
) -> Result<stun::UdpSessionResult, String> {
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        stun::udp_session_test(max_s, &cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

/// Voz simulada até o Servidor Comunic e de volta (perda, jitter e MOS por sentido, DSCP).
#[tauri::command]
pub async fn start_rtp_echo(
    seconds: u64,
    dscp: bool,
    job: String,
    on_event: Channel<probe::EchoProgress>,
    jobs: State<'_, Jobs>,
) -> Result<probe::EchoResult, String> {
    let target = probe::target(None)?;
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        probe::rtp_echo(&target, seconds, dscp, &cancel, |sent, total| {
            let _ = on_event.send(probe::EchoProgress { sent, total });
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}

/// NAT com o Servidor Comunic: tipo, porta preservada, filtragem e expiração real da sessão UDP.
#[tauri::command]
pub async fn start_nat_server(
    max_s: u16,
    job: String,
    on_event: Channel<probe::NatEvent>,
    jobs: State<'_, Jobs>,
) -> Result<probe::NatResult, String> {
    let target = probe::target(None)?;
    let cancel = jobs.start(&job);
    let mine = cancel.clone();
    let r = blocking(move || {
        probe::nat(&target, max_s, &cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job, &mine);
    r
}
