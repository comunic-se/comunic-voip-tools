//! Veredito: nível, título, explicação e ação recomendada de cada teste.

use crate::tr;
use serde::{Deserialize, Serialize};

/// Nível de um resultado. A ordem importa: `Critical` é o pior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Ainda sem amostras suficientes.
    #[default]
    NoData,
    Ok,
    Warning,
    Critical,
}

impl Level {
    /// Texto exibido ao técnico.
    pub fn label(self) -> &'static str {
        match self {
            Level::NoData => tr!("Sem dados", "No data", "无数据"),
            Level::Ok => "OK",
            Level::Warning => tr!("Atenção", "Warning", "注意"),
            Level::Critical => tr!("Crítico", "Critical", "严重"),
        }
    }
}

/// O que um teste concluiu, em linguagem de técnico.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub level: Level,
    /// Frase curta: "SIP ALG ativo no roteador".
    pub title: String,
    /// Por que isso importa.
    pub detail: String,
    /// O que fazer, quando há algo a fazer.
    pub action: Option<String>,
}

impl Finding {
    pub fn new(level: Level, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { level, title: title.into(), detail: detail.into(), action: None }
    }

    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }
}

/// O pior nível de uma lista de achados (`NoData` se vazia).
pub fn worst(findings: &[Finding]) -> Level {
    findings.iter().map(|f| f.level).max().unwrap_or(Level::NoData)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worst_level_wins() {
        let f = vec![
            Finding::new(Level::Ok, "a", "a"),
            Finding::new(Level::Critical, "b", "b"),
            Finding::new(Level::Warning, "c", "c"),
        ];
        assert_eq!(worst(&f), Level::Critical);
        assert_eq!(worst(&[]), Level::NoData);
    }

    #[test]
    fn serializes_in_snake_case() {
        let j = serde_json::to_string(&Level::NoData).unwrap();
        assert_eq!(j, "\"no_data\"");
    }
}
