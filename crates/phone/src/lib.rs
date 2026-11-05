//! Discador (softphone) do Comunic - Voip Tools: SIP (UDP/TCP/TLS), RTP/SRTP, G.711 e G.722,
//! DTMF, espera, transferência, conferência a 3, histórico e contatos.

pub mod audio;
pub mod codec;
pub mod config;
pub mod dtmf;
pub mod jitter;
pub mod media;
pub mod phone;
pub mod resample;
pub mod rtp;
pub mod sdp;
pub mod sipmsg;
pub mod srtp;
mod ua;

pub use config::{AccountConfig, PhoneConfig};
pub use phone::{AccountView, CallState, CallView, Contact, HistoryEntry, Phone, PhoneEvent, TraceLine};
