// Sem janela de console no Windows em modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod applog;
mod commands;
mod lang;
mod monitor;
mod phone;
mod tray;

use comunic_core::tr;
use tauri::{Manager, WindowEvent};

fn main() {
    // Iniciado junto com o sistema: fica só na bandeja.
    let minimized = std::env::args().any(|a| a == "--minimized");
    tauri::Builder::default()
        // Abrir de novo com o app na bandeja só traz a janela para frente.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| tray::show(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(commands::Jobs::default())
        .manage(monitor::MonitorState::default())
        .manage(phone::PhoneState::default())
        .setup(move |app| {
            // Idioma antes de tudo: bandeja, monitor e discador já nascem no idioma escolhido.
            lang::boot(app.handle());
            // Sem bandeja (alguns Linux sem AppIndicator): o app funciona normalmente, só não fica na bandeja.
            if let Err(e) = tray::setup(app.handle()) {
                eprintln!("bandeja indisponível: {e}");
            }
            applog::init(app.handle());
            monitor::boot(app.handle());
            phone::boot(app.handle());
            if !minimized || !tray::available(app.handle()) {
                tray::show(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                let app = w.app_handle();
                let mut p = monitor::prefs(app);
                if p.close_to_tray && tray::available(app) {
                    api.prevent_close();
                    let _ = w.hide();
                    if !p.tray_hint_shown {
                        p.tray_hint_shown = true;
                        let _ = monitor::save_prefs(app, &p);
                        use tauri_plugin_notification::NotificationExt;
                        let _ = app
                            .notification()
                            .builder()
                            .title(tr!("O Comunic - Voip Tools continua na bandeja", "Comunic - Voip Tools is still running in the tray", "Comunic - Voip Tools 仍在托盘中运行"))
                            .body(tr!("O Monitor segue vigiando. Para sair de vez, use o ícone perto do relógio → Sair.", "The Monitor keeps watching. To quit for good, use the icon near the clock → Quit.", "监控仍在运行。如需彻底退出，请使用时钟旁的图标 → 退出。"))
                            .show();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            lang::app_language,
            lang::app_set_language,
            commands::engine_version,
            commands::estimate_mos,
            commands::local_status,
            commands::public_ip,
            commands::internet_status,
            commands::cgnat_status,
            commands::sip_alg_status,
            commands::nat_type,
            commands::list_adapters,
            commands::run_health,
            commands::scan_default_range,
            commands::start_scan,
            commands::start_ping,
            commands::start_mtr,
            commands::cancel_job,
            commands::open_web,
            commands::port_presets,
            commands::test_ports,
            commands::list_connections,
            commands::dns_sip,
            commands::dns_compare,
            commands::list_routes,
            commands::route_to,
            commands::mtu_check,
            commands::wifi_survey,
            commands::start_speed,
            commands::stability_defaults,
            commands::start_stability,
            commands::sip_alg_heuristic,
            commands::history_save,
            commands::history_list,
            commands::history_get,
            commands::history_rename,
            commands::history_delete,
            commands::voip_register,
            commands::start_qualify,
            commands::start_udp_session,
            commands::start_rtp_echo,
            commands::start_nat_server,
            monitor::monitor_status,
            monitor::monitor_config,
            monitor::monitor_save_config,
            monitor::monitor_series,
            monitor::monitor_events,
            monitor::monitor_check_now,
            monitor::monitor_webhook_test,
            monitor::monitor_email_test,
            monitor::monitor_test_notification,
            monitor::app_prefs,
            monitor::app_set_prefs,
            monitor::pbx_status,
            monitor::pbx_refresh,
            monitor::pbx_test,
            phone::phone_snapshot,
            phone::phone_config,
            phone::phone_save_config,
            phone::phone_dial,
            phone::phone_answer,
            phone::phone_reject,
            phone::phone_hangup,
            phone::phone_hold,
            phone::phone_mute,
            phone::phone_dtmf,
            phone::phone_transfer,
            phone::phone_attended,
            phone::phone_conference,
            phone::phone_split,
            phone::phone_reregister,
            phone::phone_history,
            phone::phone_clear_history,
            phone::phone_contacts,
            phone::phone_save_contact,
            phone::phone_delete_contact,
            phone::phone_trace,
            phone::phone_clear_trace,
            phone::phone_devices,
            phone::phone_find_ports,
            phone::phone_test_speaker,
            phone::phone_directory,
            applog::app_log,
            applog::app_logs,
            applog::app_logs_dir,
            applog::app_open_logs,
            applog::app_clear_logs,
            applog::app_log_report,
        ])
        .build(tauri::generate_context!())
        .expect("não foi possível iniciar o Comunic - Voip Tools")
        .run(|app, ev| {
            match ev {
                // fechar o app por qualquer caminho desliga as chamadas e cancela os registros SIP
                tauri::RunEvent::ExitRequested { .. } => phone::shutdown(app),
                tauri::RunEvent::Exit => applog::clean_exit(app),
                _ => {}
            }
        });
}
