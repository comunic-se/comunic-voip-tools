//! Ícone na bandeja do sistema: o app (e o Monitor) continua rodando com a janela fechada.
//! O ícone ganha um ponto verde/amarelo/vermelho com o estado do Monitor.

use comunic_core::tr;
use std::sync::Mutex;

use comunic_core::verdict::Level;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

const ID: &str = "principal";
const BASE: &[u8] = include_bytes!("../icons/128x128.png");

pub struct TrayState {
    open: MenuItem<Wry>,
    status: MenuItem<Wry>,
    monitor: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    last: Mutex<Option<(Option<Level>, String)>>,
}

/// A bandeja foi criada (dá para esconder a janela sem perder o app).
pub fn available(app: &AppHandle) -> bool {
    app.try_state::<TrayState>().is_some()
}

/// Mostra e traz a janela para frente.
pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Ícone base com um ponto de status no canto inferior direito.
fn icon(level: Option<Level>) -> Option<Image<'static>> {
    let base = Image::from_bytes(BASE).ok()?;
    let (w, h) = (base.width(), base.height());
    let mut px = base.rgba().to_vec();
    let color = match level {
        Some(Level::Critical) => [0xE5, 0x48, 0x4D],
        Some(Level::Warning) => [0xF5, 0xA5, 0x24],
        Some(Level::Ok) => [0x2B, 0xB6, 0x73],
        _ => return Some(Image::new_owned(px, w, h)),
    };
    let r = w as f32 * 0.22;
    let (cx, cy) = (w as f32 - r - 1.0, h as f32 - r - 1.0);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let i = ((y * w + x) * 4) as usize;
            if d <= r {
                px[i..i + 3].copy_from_slice(&color);
                px[i + 3] = 255;
            } else if d <= r + w as f32 * 0.05 {
                // contorno transparente para o ponto se destacar do ícone
                px[i + 3] = 0;
            }
        }
    }
    Some(Image::new_owned(px, w, h))
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(
        app,
        "abrir",
        tr!("Abrir o Comunic - Voip Tools", "Open Comunic - Voip Tools", "打开 Comunic - Voip Tools"),
        true,
        None::<&str>,
    )?;
    let status = MenuItem::with_id(
        app,
        "status",
        tr!("Monitor sem itens", "Monitor has no items", "监控中没有项目"),
        false,
        None::<&str>,
    )?;
    let monitor = MenuItem::with_id(
        app,
        "monitor",
        tr!("Ver o Monitor", "View the Monitor", "查看监控"),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(
        app,
        "sair",
        tr!("Sair (para o Monitor)", "Quit (stops the Monitor)", "退出（停止监控）"),
        true,
        None::<&str>,
    )?;
    let sep = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &sep, &status, &monitor, &sep2, &quit])?;
    let mut b = TrayIconBuilder::with_id(ID)
        .tooltip("Comunic - Voip Tools")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "abrir" => show(app),
            "monitor" => {
                show(app);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.eval(
                        "window.dispatchEvent(new CustomEvent('comunic:navegar', { detail: 'monitor' }))",
                    );
                }
            }
            "sair" => {
                crate::phone::shutdown(app);
                app.exit(0)
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show(tray.app_handle());
            }
        });
    if let Some(i) = icon(None) {
        b = b.icon(i);
    }
    b.build(app)?;
    app.manage(TrayState { open, status, monitor, quit, last: Mutex::new(None) });
    Ok(())
}

/// Textos do menu no idioma atual (depois de trocar o idioma no app).
pub fn relabel(app: &AppHandle) {
    let Some(st) = app.try_state::<TrayState>() else { return };
    let _ = st.open.set_text(tr!(
        "Abrir o Comunic - Voip Tools",
        "Open Comunic - Voip Tools",
        "打开 Comunic - Voip Tools"
    ));
    let _ = st.monitor.set_text(tr!("Ver o Monitor", "View the Monitor", "查看监控"));
    let _ = st.quit.set_text(tr!("Sair (para o Monitor)", "Quit (stops the Monitor)", "退出（停止监控）"));
    // força refazer a linha de status e a dica
    *st.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    refresh(app);
}

/// Atualiza ícone, dica e a linha de status do menu (só quando mudou).
pub fn refresh(app: &AppHandle) {
    let Some(st) = app.try_state::<TrayState>() else { return };
    let (level, text) = match crate::monitor::summary(app) {
        Some((l, t)) => (Some(l), t),
        None => (None, tr!("Monitor sem itens", "Monitor has no items", "监控中没有项目").to_string()),
    };
    let mut last = st.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if last.as_ref() == Some(&(level, text.clone())) {
        return;
    }
    let level_changed = last.as_ref().map(|l| l.0) != Some(level);
    *last = Some((level, text.clone()));
    let _ = st.status.set_text(&text);
    if let Some(tray) = app.tray_by_id(ID) {
        let _ = tray.set_tooltip(Some(format!("Comunic - Voip Tools\n{text}")));
        if level_changed {
            let _ = tray.set_icon(icon(level));
        }
    }
}
