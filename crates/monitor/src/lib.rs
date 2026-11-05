//! Monitor do Comunic - Voip Tools: verificações agendadas, histórico e alertas.
//!
//! Roda dentro do app (que fica na bandeja do sistema ao fechar a janela).

pub mod alerts;
pub mod checks;
pub mod config;
pub mod engine;
pub mod pbx;
pub mod store;
pub mod yeastar;

pub use engine::{EventHook, Monitor};
