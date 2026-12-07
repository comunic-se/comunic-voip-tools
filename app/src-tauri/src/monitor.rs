//! Ligação do app com o Monitor: o monitor roda dentro do app e continua na bandeja do sistema
//! quando a janela é fechada. Cada evento vira notificação e atualiza o ícone da bandeja.

use comunic_core::{tr, trf};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use comunic_core::verdict::Level;
use comunic_monitor::config::Config;
use comunic_monitor::engine::{now, StatusReport};
use comunic_monitor::store::{Event, Point};
use comunic_monitor::Monitor;
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

#[derive(Default)]
pub struct MonitorState(Mutex<Option<Arc<Monitor>>>);

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

fn monitor_dir(app: &AppHandle) -> Result<PathBuf, String> {
    data_dir(app).map(|d| d.join("monitor"))
}

/// O monitor (sobe na primeira vez que for preciso).
pub fn get(app: &AppHandle) -> Result<Arc<Monitor>, String> {
    let st = app.state::<MonitorState>();
    let mut g = st.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(m) = g.as_ref() {
        return Ok(Arc::clone(m));
    }
    let m = Monitor::start(&monitor_dir(app)?)?;
    let a = app.clone();
    m.on_event(Box::new(move |_t, e| notify(&a, e)));
    *g = Some(Arc::clone(&m));
    Ok(m)
}

pub fn running(app: &AppHandle) -> Option<Arc<Monitor>> {
    app.state::<MonitorState>().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn notify(app: &AppHandle, e: &Event) {
    let lvl = match e.level {
        Level::Critical => "error",
        Level::Warning => "warn",
        _ => "info",
    };
    crate::applog::log(lvl, "monitor", &format!("{} [{}]", e.title, e.target), Some(&e.detail));
    let desktop = running(app).map(|m| m.config().alerts.desktop).unwrap_or(true);
    if desktop {
        let _ = app.notification().builder().title(&e.title).body(&e.detail).show();
    }
    let a = app.clone();
    std::thread::spawn(move || crate::tray::refresh(&a));
}

/// Na abertura: sobe o monitor se já houver itens configurados.
pub fn boot(app: &AppHandle) {
    let has = monitor_dir(app).map(|d| !Config::load(&d).targets.is_empty()).unwrap_or(false);
    if has {
        let _ = get(app);
    }
    let a = app.clone();
    std::thread::spawn(move || loop {
        crate::tray::refresh(&a);
        std::thread::sleep(std::time::Duration::from_secs(20));
    });
}

/// Resumo para a bandeja: (pior nível, texto). `None` = nada monitorado.
pub fn summary(app: &AppHandle) -> Option<(Level, String)> {
    let m = running(app)?;
    let s = m.status();
    let mut on: Vec<Level> = s.targets.iter().filter(|t| t.enabled).map(|t| t.status).collect();
    on.extend(m.pbx_views().iter().filter(|p| p.enabled).map(|p| p.status));
    if on.is_empty() {
        return None;
    }
    let crit = on.iter().filter(|l| **l == Level::Critical).count();
    let warn = on.iter().filter(|l| **l == Level::Warning).count();
    let worst = on.iter().copied().max().unwrap_or(Level::NoData);
    let n = on.len();
    let text = match (crit, warn) {
        (0, 0) => format!("Monitor: {n} {} OK", if n == 1 { "item" } else { "itens" }),
        (c, 0) => trf!(
            "Monitor: {c} crítico(s) de {n}",
            "Monitor: {c} critical of {n}",
            "监控：{n} 项中有 {c} 项严重"
        ),
        (0, w) => trf!(
            "Monitor: {w} em atenção de {n}",
            "Monitor: {w} in warning of {n}",
            "监控：{n} 项中有 {w} 项注意"
        ),
        (c, w) => trf!(
            "Monitor: {c} crítico(s), {w} em atenção",
            "Monitor: {c} critical, {w} in warning",
            "监控：{c} 项严重，{w} 项注意"
        ),
    };
    Some((worst, text))
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn monitor_status(app: AppHandle) -> Result<StatusReport, String> {
    blocking(move || Ok(get(&app)?.status())).await
}

#[tauri::command]
pub async fn monitor_config(app: AppHandle) -> Result<Config, String> {
    blocking(move || Ok(get(&app)?.config().masked())).await
}

#[tauri::command]
pub async fn monitor_save_config(app: AppHandle, config: Config) -> Result<Config, String> {
    blocking(move || {
        let c = get(&app)?.apply_config(config)?.masked();
        crate::tray::refresh(&app);
        Ok(c)
    })
    .await
}

#[tauri::command]
pub async fn monitor_series(app: AppHandle, target: String, range: String) -> Result<Vec<Point>, String> {
    blocking(move || {
        let secs: i64 = match range.as_str() {
            "1h" => 3600,
            "6h" => 6 * 3600,
            "7d" => 7 * 86_400,
            "30d" => 30 * 86_400,
            _ => 86_400,
        };
        let to = now();
        Ok(get(&app)?.store.series(&target, to - secs, to, 120))
    })
    .await
}

#[tauri::command]
pub async fn monitor_events(
    app: AppHandle,
    target: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<Event>, String> {
    blocking(move || {
        let n = limit.unwrap_or(100).clamp(1, 1000) as i64;
        Ok(get(&app)?.store.events(target.as_deref(), None, n))
    })
    .await
}

#[tauri::command]
pub async fn monitor_check_now(app: AppHandle, target: String) -> Result<(), String> {
    blocking(move || {
        get(&app)?.check_now(&target);
        Ok(())
    })
    .await
}

fn test_event(title: &str) -> (comunic_monitor::alerts::Subject, Event) {
    let t = comunic_monitor::config::Target {
        id: "teste".into(),
        name: tr!("Teste do Comunic - Voip Tools", "Comunic - Voip Tools test", "Comunic - Voip Tools 测试")
            .into(),
        group: String::new(),
        enabled: true,
        interval_s: 0,
        check: comunic_monitor::config::CheckSpec::Ping { host: "127.0.0.1".into() },
        thresholds: Default::default(),
    };
    let e = Event {
        id: 0,
        target: "teste".into(),
        ts: now(),
        level: Level::Ok,
        kind: "test".into(),
        title: title.into(),
        detail: tr!(
            "Mensagem de teste do Monitor. Se chegou, os alertas estão funcionando.",
            "Monitor test message. If it arrived, alerts are working.",
            "监控测试消息。如果收到了，说明告警功能正常。"
        )
        .into(),
    };
    ((&t).into(), e)
}

#[derive(Serialize)]
pub struct TestResult {
    pub ok: bool,
    pub code: Option<u16>,
}

#[tauri::command]
pub async fn monitor_webhook_test(app: AppHandle) -> Result<TestResult, String> {
    blocking(move || {
        let m = get(&app)?;
        let cfg = m.config();
        if cfg.alerts.webhook_url.is_empty() {
            return Err(tr!(
                "Informe a URL do webhook e salve antes de testar.",
                "Enter the webhook URL and save before testing.",
                "请填写 Webhook URL 并保存后再测试。"
            )
            .into());
        }
        let (t, e) = test_event(tr!("Webhook funcionando", "Webhook working", "Webhook 正常"));
        let code = comunic_monitor::alerts::post(&cfg.alerts.webhook_url, &m.payload(&t, &e))?;
        Ok(TestResult { ok: true, code: Some(code) })
    })
    .await
}

/// Envia um e-mail de teste (ou o relatório diário agora, com `report`).
#[tauri::command]
pub async fn monitor_email_test(app: AppHandle, report: Option<bool>) -> Result<TestResult, String> {
    blocking(move || {
        let m = get(&app)?;
        let cfg = m.config();
        if !cfg.alerts.email.enabled {
            return Err(tr!(
                "Ative o e-mail e salve antes de testar.",
                "Enable email and save before testing.",
                "请启用邮件并保存后再测试。"
            )
            .into());
        }
        let (s, txt, html) = if report.unwrap_or(false) {
            m.report()
        } else {
            let (t, e) =
                test_event(tr!("E-mail de alerta funcionando", "Alert email working", "告警邮件正常"));
            comunic_monitor::alerts::events_email(&m.host, &[(t, e)], cfg.alerts.email.tz_offset_min)
        };
        comunic_monitor::alerts::send_email(&cfg.alerts.email, &s, &txt, &html)?;
        Ok(TestResult { ok: true, code: None })
    })
    .await
}

#[tauri::command]
pub fn monitor_test_notification(app: AppHandle) -> Result<(), String> {
    app.notification()
        .builder()
        .title(tr!("Notificações do Monitor funcionando", "Monitor notifications working", "监控通知正常"))
        .body(tr!(
            "Quedas e alertas vão aparecer assim, mesmo com a janela fechada.",
            "Outages and alerts will show up like this, even with the window closed.",
            "即使窗口关闭，中断和告警也会这样显示。"
        ))
        .show()
        .map_err(|e| e.to_string())
}

// ───────────────────────────────────────── preferências do app (bandeja e início automático)

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPrefs {
    /// Fechar a janela deixa o app (e o monitor) na bandeja.
    #[serde(default = "yes")]
    pub close_to_tray: bool,
    /// Iniciar junto com o sistema (minimizado na bandeja).
    #[serde(default)]
    pub autostart: bool,
    /// Já avisou que o app continua na bandeja.
    #[serde(default)]
    pub tray_hint_shown: bool,
    /// Idioma escolhido (`pt-BR`, `en`, `zh-CN`); vazio = ainda não escolhido (ver `lang.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Data do `idioma.txt` do instalador já aplicado (uma reinstalação traz um novo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer_stamp: Option<u64>,
}

fn yes() -> bool {
    true
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            autostart: false,
            tray_hint_shown: false,
            language: None,
            installer_stamp: None,
        }
    }
}

pub fn prefs(app: &AppHandle) -> AppPrefs {
    data_dir(app)
        .ok()
        .and_then(|d| std::fs::read(d.join("preferencias.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_prefs(app: &AppHandle, p: &AppPrefs) -> Result<(), String> {
    let d = data_dir(app)?;
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let json = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    std::fs::write(d.join("preferencias.json"), json).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn app_prefs(app: AppHandle) -> AppPrefs {
    let mut p = prefs(&app);
    // o que vale é o sistema (o técnico pode ter desligado por fora)
    if let Ok(on) = app.autolaunch().is_enabled() {
        p.autostart = on;
    }
    p
}

#[tauri::command]
pub fn app_set_prefs(app: AppHandle, close_to_tray: bool, autostart: bool) -> Result<AppPrefs, String> {
    let mut p = prefs(&app);
    p.close_to_tray = close_to_tray;
    let al = app.autolaunch();
    let r = if autostart { al.enable() } else { al.disable() };
    r.map_err(|e| {
        trf!(
            "não foi possível configurar o início automático: {e}",
            "could not set up autostart: {e}",
            "无法设置开机启动：{e}"
        )
    })?;
    p.autostart = autostart;
    save_prefs(&app, &p)?;
    Ok(p)
}

// ───────────────────────────────────────── Yeastar

#[tauri::command]
pub async fn pbx_status(app: AppHandle) -> Result<Vec<comunic_monitor::pbx::PbxView>, String> {
    blocking(move || Ok(get(&app)?.pbx_views())).await
}

#[tauri::command]
pub async fn pbx_refresh(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || {
        get(&app)?.pbx.refresh(&id);
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct PbxTest {
    pub system: comunic_monitor::yeastar::SystemInfo,
    pub extensions: usize,
    pub trunks: usize,
    pub base_url: String,
}

/// Testa endereço e credenciais antes de salvar. Secret mascarado = usa o já salvo.
#[tauri::command]
pub async fn pbx_test(
    app: AppHandle,
    id: Option<String>,
    url: String,
    client_id: String,
    client_secret: String,
    insecure_tls: bool,
) -> Result<PbxTest, String> {
    blocking(move || {
        let mut secret = client_secret;
        if secret == comunic_monitor::config::MASK {
            let cfg = get(&app)?.config();
            secret = cfg
                .pbx
                .iter()
                .find(|p| Some(&p.id) == id.as_ref())
                .map(|p| p.client_secret.clone())
                .unwrap_or_default();
        }
        let mut c = comunic_monitor::yeastar::Client::new(&url, &client_id, &secret, insecure_tls);
        let system = c.system().map_err(|e| e.to_string())?;
        let trunks = c.trunks().map_err(|e| e.to_string())?.len();
        let extensions = c.extensions().map_err(|e| e.to_string())?.len();
        Ok(PbxTest { system, extensions, trunks, base_url: c.base.clone() })
    })
    .await
}
