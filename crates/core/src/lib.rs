//! Motor de diagnóstico do Comunic - Voip Tools.
//!
//! Cada teste devolve dados estruturados **e** um [`verdict::Finding`] em português,
//! para que app, linha de comando e relatório falem a mesma língua.

pub mod quality;
pub mod verdict;

/// Versão do motor (a mesma do workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
