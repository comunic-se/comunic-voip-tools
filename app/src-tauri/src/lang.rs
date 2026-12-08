//! Idioma do app: português (Brasil), inglês ou chinês simplificado.
//!
//! De onde vem, em ordem:
//! 1. o instalador (.exe): o idioma escolhido na janela de idioma fica em `idioma.txt`, na pasta do app.
//!    Vale na primeira abertura depois de cada instalação;
//! 2. a escolha feita no app (barra superior), guardada em `preferencias.json`;
//! 3. nada escolhido ainda (MSI, modo dev): a interface usa o idioma do Windows e avisa o motor.
//!
//! O motor ([`comunic_core::i18n`]) gera achados, erros e alertas no idioma atual; a interface traduz o resto.

use comunic_core::i18n::{self, Lang};
use tauri::AppHandle;

use crate::monitor::{prefs, save_prefs};

/// Idioma gravado pelo instalador e a data do arquivo (para saber se é de uma instalação nova).
fn from_installer() -> Option<(Lang, u64)> {
    let path = std::env::current_exe().ok()?.parent()?.join("idioma.txt");
    let lang = Lang::parse(&std::fs::read_to_string(&path).ok()?)?;
    let stamp = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some((lang, stamp))
}

/// Escolhe o idioma ao abrir o app. Devolve o idioma se já houver um definido.
pub fn boot(app: &AppHandle) -> Option<Lang> {
    let mut p = prefs(app);
    if let Some((lang, stamp)) = from_installer() {
        if p.installer_stamp != Some(stamp) {
            // instalação nova (ou reinstalação): vale o que foi escolhido no instalador
            p.language = Some(lang.code().to_string());
            p.installer_stamp = Some(stamp);
            let _ = save_prefs(app, &p);
        }
    }
    let lang = p.language.as_deref().and_then(Lang::parse);
    if let Some(l) = lang {
        i18n::set_lang(l);
    }
    lang
}

/// Idioma definido (`pt-BR`, `en`, `zh-CN`), ou `None` se ainda não foi escolhido.
#[tauri::command]
pub fn app_language(app: AppHandle) -> Option<String> {
    prefs(&app).language.as_deref().and_then(Lang::parse).map(|l| l.code().to_string())
}

/// Troca o idioma do app: motor, bandeja e notificações passam a usar o novo idioma.
#[tauri::command]
pub fn app_set_language(app: AppHandle, lang: String) -> Result<String, String> {
    let l = Lang::parse(&lang).ok_or_else(|| format!("idioma desconhecido: {lang}"))?;
    i18n::set_lang(l);
    let mut p = prefs(&app);
    if p.language.as_deref() != Some(l.code()) {
        p.language = Some(l.code().to_string());
        save_prefs(&app, &p)?;
    }
    crate::tray::relabel(&app);
    Ok(l.code().to_string())
}
