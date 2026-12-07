//! comunic-probe — Servidor de testes da Comunic e o protocolo que o app usa para falar com ele.
//!
//! * [`wire`]: formato das mensagens (sempre disponível, sem dependências).
//! * [`server`]: o servidor (feature `server`, padrão).

pub mod wire;

#[cfg(feature = "server")]
pub mod server;
