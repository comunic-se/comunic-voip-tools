// Sem janela de console no Windows em modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(commands::Jobs::default())
        .invoke_handler(tauri::generate_handler![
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
        ])
        .run(tauri::generate_context!())
        .expect("não foi possível iniciar o Comunic - Voip Tools");
}
