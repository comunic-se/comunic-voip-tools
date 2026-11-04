// Sem janela de console no Windows em modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use comunic_core::quality::{estimate, Codec, Measurement, VoiceQuality};

/// Versão do motor, mostrada no rodapé do menu.
#[tauri::command]
fn engine_version() -> &'static str {
    comunic_core::VERSION
}

/// Estimativa de MOS — primeira ponte interface ↔ motor.
#[tauri::command]
fn estimate_mos(rtt_ms: f64, jitter_ms: f64, loss_pct: f64, codec: Codec) -> VoiceQuality {
    estimate(Measurement { rtt_ms, jitter_ms, loss_pct }, codec)
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![engine_version, estimate_mos])
        .run(tauri::generate_context!())
        .expect("não foi possível iniciar o Comunic - Voip Tools");
}
