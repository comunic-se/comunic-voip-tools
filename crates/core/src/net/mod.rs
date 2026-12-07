//! Testes de rede.

pub mod adapters;
pub mod arp;
pub mod cgnat;
pub mod connections;
pub mod dns;
pub mod health;
pub mod icmp;
pub mod internet;
pub mod mtr;
pub mod mtu;
pub mod oui;
pub mod ping;
pub mod ports;
pub mod probe;
pub mod routes;
pub mod scanner;
pub mod sip;
pub mod sipalg;
pub mod speed;
pub mod stability;
pub mod status;
pub mod stun;
mod util;
pub mod wifi;

pub use util::{br, is_cgnat, is_private, local_ip_for, resolve_v4};
