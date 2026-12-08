//! Ligação do app com o discador: o telefone roda dentro do app (e continua na bandeja, para
//! receber chamadas com a janela fechada). Eventos vão para a interface pelo canal "phone".

use comunic_core::trf;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use comunic_phone::{Contact, HistoryEntry, Phone, PhoneConfig, PhoneEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

#[derive(Default)]
pub struct PhoneState(Mutex<Option<Arc<Phone>>>);

fn dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map(|d| d.join("discador")).map_err(|e| e.to_string())
}

fn on_event(app: &AppHandle, e: &PhoneEvent) {
    let _ = app.emit("phone", e);
    if let PhoneEvent::Call { call } = e {
        if call.state == comunic_phone::CallState::Ended && !call.outgoing && call.result == "perdida" {
            let who = match &call.name {
                Some(n) => format!("{n} ({})", call.number),
                None => call.number.clone(),
            };
            let _ = app
                .notification()
                .builder()
                .title(trf!("Chamada perdida de {who}", "Missed call from {who}", "来自 {who} 的未接来电"))
                .body(&call.account_label)
                .show();
        }
        if call.state == comunic_phone::CallState::Incoming {
            let visible = app.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false);
            let focused = app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false);
            if !visible || !focused {
                let who = match &call.name {
                    Some(n) => format!("{n} ({})", call.number),
                    None => call.number.clone(),
                };
                let _ = app
                    .notification()
                    .builder()
                    .title(trf!("Chamada de {who}", "Call from {who}", "{who} 来电"))
                    .body(trf!(
                        "Para {} — abra o Comunic para atender.",
                        "To {} — open Comunic to answer.",
                        "呼叫 {} — 打开 Comunic 接听。",
                        call.account_label
                    ))
                    .show();
                let a = app.clone();
                let _ = app.run_on_main_thread(move || crate::tray::show(&a));
            }
        }
    }
}

/// O discador (sobe na primeira vez que for preciso).
pub fn get(app: &AppHandle) -> Result<Arc<Phone>, String> {
    let st = app.state::<PhoneState>();
    let mut g = st.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(p) = g.as_ref() {
        return Ok(Arc::clone(p));
    }
    let a = app.clone();
    let p = Phone::start(&dir(app)?, None, Box::new(move |e| on_event(&a, &e)));
    *g = Some(Arc::clone(&p));
    Ok(p)
}

/// Na abertura: com contas cadastradas, registra já (para receber chamadas na bandeja).
pub fn boot(app: &AppHandle) {
    let has = dir(app).map(|d| PhoneConfig::load(&d).accounts.iter().any(|a| a.enabled)).unwrap_or(false);
    if has {
        let _ = get(app);
    }
}

/// Ao sair do app: desliga chamadas e cancela os registros.
pub fn shutdown(app: &AppHandle) {
    if let Some(p) =
        app.state::<PhoneState>().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    {
        p.shutdown();
        std::thread::sleep(std::time::Duration::from_millis(900));
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct Snapshot {
    pub accounts: Vec<comunic_phone::AccountView>,
    pub calls: Vec<comunic_phone::CallView>,
}

#[tauri::command]
pub async fn phone_snapshot(app: AppHandle) -> Result<Snapshot, String> {
    blocking(move || {
        let p = get(&app)?;
        Ok(Snapshot { accounts: p.accounts(), calls: p.calls() })
    })
    .await
}

#[tauri::command]
pub async fn phone_config(app: AppHandle) -> Result<PhoneConfig, String> {
    blocking(move || Ok(get(&app)?.config())).await
}

#[tauri::command]
pub async fn phone_save_config(app: AppHandle, config: PhoneConfig) -> Result<PhoneConfig, String> {
    blocking(move || get(&app)?.set_config(config)).await
}

#[tauri::command]
pub async fn phone_dial(app: AppHandle, account: Option<String>, target: String) -> Result<String, String> {
    blocking(move || get(&app)?.dial(account.as_deref(), &target)).await
}

#[tauri::command]
pub async fn phone_answer(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || get(&app)?.answer(&id)).await
}

#[tauri::command]
pub async fn phone_reject(app: AppHandle, id: String, busy: Option<bool>) -> Result<(), String> {
    blocking(move || get(&app)?.reject(&id, busy.unwrap_or(true))).await
}

#[tauri::command]
pub async fn phone_hangup(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || get(&app)?.hangup(&id)).await
}

#[tauri::command]
pub async fn phone_hold(app: AppHandle, id: String, on: bool) -> Result<(), String> {
    blocking(move || get(&app)?.hold(&id, on)).await
}

#[tauri::command]
pub async fn phone_mute(app: AppHandle, id: String, on: bool) -> Result<(), String> {
    blocking(move || get(&app)?.mute(&id, on)).await
}

#[tauri::command]
pub async fn phone_dtmf(app: AppHandle, id: String, keys: String) -> Result<(), String> {
    blocking(move || get(&app)?.dtmf(&id, &keys)).await
}

#[tauri::command]
pub async fn phone_transfer(app: AppHandle, id: String, target: String) -> Result<(), String> {
    blocking(move || get(&app)?.transfer(&id, &target)).await
}

#[tauri::command]
pub async fn phone_attended(app: AppHandle, id: String, with: String) -> Result<(), String> {
    blocking(move || get(&app)?.attended(&id, &with)).await
}

#[tauri::command]
pub async fn phone_conference(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    blocking(move || get(&app)?.conference(&ids)).await
}

#[tauri::command]
pub async fn phone_split(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || get(&app)?.split(&id)).await
}

#[tauri::command]
pub async fn phone_reregister(app: AppHandle, account: String) -> Result<(), String> {
    blocking(move || get(&app)?.reregister(&account)).await
}

#[tauri::command]
pub async fn phone_history(app: AppHandle, limit: Option<usize>) -> Result<Vec<HistoryEntry>, String> {
    blocking(move || Ok(get(&app)?.history(limit.unwrap_or(500)))).await
}

#[tauri::command]
pub async fn phone_clear_history(app: AppHandle) -> Result<(), String> {
    blocking(move || get(&app)?.clear_history()).await
}

#[tauri::command]
pub async fn phone_contacts(app: AppHandle) -> Result<Vec<Contact>, String> {
    blocking(move || Ok(get(&app)?.contacts())).await
}

#[tauri::command]
pub async fn phone_save_contact(app: AppHandle, contact: Contact) -> Result<Contact, String> {
    blocking(move || get(&app)?.save_contact(contact)).await
}

#[tauri::command]
pub async fn phone_delete_contact(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || get(&app)?.delete_contact(&id)).await
}

#[tauri::command]
pub async fn phone_trace(app: AppHandle, account: String) -> Result<Vec<comunic_phone::TraceLine>, String> {
    blocking(move || Ok(get(&app)?.trace(&account))).await
}

#[tauri::command]
pub async fn phone_clear_trace(app: AppHandle, account: String) -> Result<(), String> {
    blocking(move || {
        get(&app)?.clear_trace(&account);
        Ok(())
    })
    .await
}

/// Em quais portas (UDP/TCP/TLS) o PABX responde SIP.
#[tauri::command]
pub async fn phone_find_ports(
    app: AppHandle,
    server: String,
) -> Result<Vec<comunic_core::voip::discover::Found>, String> {
    blocking(move || get(&app)?.find_ports(&server)).await
}

#[tauri::command]
pub async fn phone_devices() -> Result<comunic_phone::audio::Devices, String> {
    blocking(|| Ok(comunic_phone::audio::devices())).await
}

#[tauri::command]
pub async fn phone_test_speaker(app: AppHandle) -> Result<(), String> {
    blocking(move || {
        get(&app)?.test_speaker();
        Ok(())
    })
    .await
}

/// Ramal da Yeastar (pela API do Monitor) para a lista de contatos, com a presença.
#[derive(Serialize)]
pub struct DirectoryEntry {
    pub pbx: String,
    pub pbx_id: String,
    pub number: String,
    pub name: String,
    pub presence: String,
    pub online: bool,
}

#[tauri::command]
pub async fn phone_directory(app: AppHandle) -> Result<Vec<DirectoryEntry>, String> {
    blocking(move || {
        let Some(m) = crate::monitor::running(&app) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for p in m.pbx_views() {
            for e in &p.extensions {
                out.push(DirectoryEntry {
                    pbx: p.name.clone(),
                    pbx_id: p.id.clone(),
                    number: e.number.clone(),
                    name: e.name.clone(),
                    presence: e.presence.clone(),
                    online: e.any_online(),
                });
            }
        }
        Ok(out)
    })
    .await
}
