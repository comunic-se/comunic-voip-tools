//! Motor de diagnóstico do Comunic - Voip Tools.
//!
//! Cada teste devolve dados estruturados **e** um [`verdict::Finding`] no idioma escolhido
//! (português, inglês ou chinês — ver [`i18n`]), para que app, linha de comando e relatório falem a mesma língua.
//!
//! As funções são bloqueantes (sockets com timeout); quem chama decide a thread.
//! Testes contínuos (ping, MTR, scanner, velocidade) recebem um [`Cancel`] e um callback de progresso.

pub mod history;
pub mod i18n;
pub mod net;
pub mod quality;
pub mod verdict;
pub mod voip;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Versão do motor (a mesma do workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Sinal de cancelamento compartilhado entre a interface e um teste em andamento.
#[derive(Clone, Default, Debug)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    /// É o mesmo pedido de cancelamento (não só um igual).
    pub fn same(&self, other: &Cancel) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
