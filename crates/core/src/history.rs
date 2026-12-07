//! Histórico de testes: cada resultado salvo vira um arquivo JSON, para comparar antes × depois
//! (ex.: antes e depois de trocar o roteador ou desligar o SIP ALG).
//!
//! Os arquivos ficam na pasta de dados do app; quem chama informa a pasta.

use crate::{tr, trf};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Metric {
    pub key: String,
    pub label: String,
    pub value: Option<f64>,
    pub unit: String,
    /// "higher" ou "lower": qual direção é melhor (colore a diferença).
    pub better: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub id: String,
    /// "ping", "mtr", "stability", "speed", "sipalg".
    pub kind: String,
    /// Ex.: "Ping 8.8.8.8".
    pub title: String,
    /// Nome dado pelo técnico: "Antes de trocar o roteador".
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default)]
    pub metrics: Vec<Metric>,
    /// Resultado completo, para reabrir.
    #[serde(default)]
    pub data: serde_json::Value,
}

/// Resumo para a lista (sem `data`, que pode ser grande).
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub label: String,
    pub created_ms: u64,
    pub metrics: Vec<Metric>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn path(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if valid_id(id) {
        Ok(dir.join(format!("{id}.json")))
    } else {
        Err(tr!("identificador inválido", "invalid identifier", "标识符无效").into())
    }
}

/// Salva e devolve o registro com id e data preenchidos.
pub fn save(dir: &Path, mut e: Entry) -> Result<Entry, String> {
    fs::create_dir_all(dir).map_err(|err| {
        trf!(
            "não foi possível criar a pasta do histórico: {err}",
            "could not create the history folder: {err}",
            "无法创建历史文件夹：{err}"
        )
    })?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    if e.created_ms == 0 {
        e.created_ms = now;
    }
    if !valid_id(&e.id) {
        e.id = format!("{}-{}", now, super::net::sip::rand_token(6).to_lowercase());
        e.id.retain(|c| c.is_ascii_alphanumeric() || c == '-');
    }
    e.label = e.label.trim().chars().take(120).collect();
    let json = serde_json::to_vec_pretty(&e).map_err(|err| err.to_string())?;
    fs::write(path(dir, &e.id)?, json)
        .map_err(|err| trf!("não foi possível salvar: {err}", "could not save: {err}", "无法保存：{err}"))?;
    Ok(e)
}

/// Lista do mais novo para o mais antigo; arquivos corrompidos são ignorados.
pub fn list(dir: &Path) -> Vec<Summary> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<Summary> = rd
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|f| fs::read(f.path()).ok())
        .filter_map(|b| serde_json::from_slice::<Entry>(&b).ok())
        .map(|e| Summary {
            id: e.id,
            kind: e.kind,
            title: e.title,
            label: e.label,
            created_ms: e.created_ms,
            metrics: e.metrics,
        })
        .collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.created_ms));
    v
}

pub fn get(dir: &Path, id: &str) -> Result<Entry, String> {
    let b = fs::read(path(dir, id)?)
        .map_err(|_| tr!("registro não encontrado", "record not found", "未找到记录").to_string())?;
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

pub fn rename(dir: &Path, id: &str, label: &str) -> Result<Entry, String> {
    let mut e = get(dir, id)?;
    e.label = label.to_string();
    save(dir, e)
}

pub fn delete(dir: &Path, id: &str) -> Result<(), String> {
    fs::remove_file(path(dir, id)?).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("cvt-hist-{}", std::process::id()));
        let e = Entry {
            id: String::new(),
            kind: "ping".into(),
            title: "Ping 1.1.1.1".into(),
            label: "  Antes  ".into(),
            created_ms: 0,
            metrics: vec![Metric {
                key: "loss".into(),
                label: "Perda".into(),
                value: Some(1.5),
                unit: "%".into(),
                better: "lower".into(),
            }],
            data: serde_json::json!({"x": 1}),
        };
        let s = save(&dir, e).unwrap();
        assert!(valid_id(&s.id));
        assert_eq!(s.label, "Antes");
        assert_eq!(list(&dir).len(), 1);
        assert_eq!(get(&dir, &s.id).unwrap().data["x"], 1);
        assert_eq!(rename(&dir, &s.id, "Depois").unwrap().label, "Depois");
        assert!(get(&dir, "../etc/passwd").is_err());
        delete(&dir, &s.id).unwrap();
        assert!(list(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
