//! Comandos chamados pela interface. Testes demorados rodam fora da thread da janela
//! (`spawn_blocking`) e os contínuos mandam progresso por `Channel`, com cancelamento por id.

use comunic_core::net::{
    adapters, cgnat, connections, dns, health, internet, mtr, mtu, ping, ports, resolve_v4, routes, scanner,
    sipalg, status, stun, wifi,
};
use comunic_core::quality::{estimate, Codec, Measurement, VoiceQuality};
use comunic_core::verdict::Finding;
use comunic_core::Cancel;
use serde::Serialize;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

/// Testes em andamento que a interface pode cancelar.
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<String, Cancel>>);

impl Jobs {
    fn start(&self, id: &str) -> Cancel {
        let c = Cancel::new();
        if let Some(old) = self.0.lock().unwrap().insert(id.to_string(), c.clone()) {
            old.cancel();
        }
        c
    }
    fn finish(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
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
    let r = blocking(move || {
        health::run(&cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job);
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
    let r = blocking(move || {
        scanner::scan(&range, &cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job);
    r
}

fn target(t: &str) -> Result<Ipv4Addr, String> {
    resolve_v4(t).ok_or_else(|| format!("Não foi possível resolver \"{t}\"."))
}

#[tauri::command]
pub async fn start_ping(
    target_host: String,
    job: String,
    on_event: Channel<ping::PingUpdate>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    let ip = blocking(move || target(&target_host)).await??;
    let cancel = jobs.start(&job);
    let r = blocking(move || {
        ping::run(ip, Duration::from_millis(500), None, &cancel, |u| {
            let _ = on_event.send(u.clone());
        });
    })
    .await;
    jobs.finish(&job);
    r
}

#[tauri::command]
pub async fn start_mtr(
    target_host: String,
    job: String,
    on_event: Channel<mtr::MtrSnapshot>,
    jobs: State<'_, Jobs>,
) -> Result<(), String> {
    let ip = blocking(move || target(&target_host)).await??;
    let cancel = jobs.start(&job);
    let r = blocking(move || {
        mtr::run(ip, 30, Duration::from_secs(1), &cancel, |s| {
            let _ = on_event.send(s.clone());
        })
    })
    .await;
    jobs.finish(&job);
    r
}

#[tauri::command]
pub fn cancel_job(job: String, jobs: State<'_, Jobs>) {
    if let Some(c) = jobs.0.lock().unwrap().remove(&job) {
        c.cancel();
    }
}

/// Abre a interface web de um dispositivo no navegador padrão (só http/https).
#[tauri::command]
pub fn open_web(url: String, app: tauri::AppHandle) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("endereço inválido".into());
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
    let r = blocking(move || {
        ports::scan(&host, &spec, &cancel, |e| {
            let _ = on_event.send(e);
        })
    })
    .await;
    jobs.finish(&job);
    r
}

#[tauri::command]
pub async fn list_connections() -> Result<Vec<connections::Connection>, String> {
    blocking(connections::list).await?
}

#[tauri::command]
pub async fn dns_sip(domain: String, server: Option<String>) -> Result<dns::SipDns, String> {
    let server = match server.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.parse().map_err(|_| format!("Servidor DNS inválido: \"{s}\"."))?),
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
