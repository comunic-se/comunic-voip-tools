//! comunic-probe — Servidor de testes da Comunic.
//!
//! Uso:
//!   comunic-probe            inicia o servidor (configuração pelas variáveis abaixo)
//!   comunic-probe check      verificação de saúde: pede um cookie ao servidor local (para o Docker)
//!   comunic-probe --version
//!
//! Variáveis (todas opcionais):
//!   COMUNIC_PROBE_BIND          IPv4 onde escutar (padrão 0.0.0.0)
//!   COMUNIC_PROBE_SIP_PORT      espelho SIP ALG, UDP e TCP (padrão 5060)
//!   COMUNIC_PROBE_CONTROL_PORT  controle, cookie e NAT (padrão 7000/udp)
//!   COMUNIC_PROBE_ALT_PORT      retorno pela porta alternativa no teste de NAT (padrão 7001/udp)
//!   COMUNIC_PROBE_RTP_PORT      eco RTP e DSCP (padrão 16384/udp)
//!   COMUNIC_PROBE_SECRET        chave dos cookies (sem ela, uma aleatória a cada início)
//!   COMUNIC_PROBE_PPS           pacotes por segundo por IP (padrão 600)
//!   COMUNIC_PROBE_REPORT_MIN    resumo de uso no log a cada N minutos (padrão 5; 0 desliga)

use comunic_probe::server::{self, Config};
use comunic_probe::wire::{self, Msg};
use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    match std::env::var(name) {
        Ok(v) if !v.trim().is_empty() => v.trim().parse().unwrap_or_else(|_| {
            eprintln!("Valor inválido em {name}: \"{v}\"");
            std::process::exit(2)
        }),
        _ => default,
    }
}

fn config() -> Config {
    let d = Config::default();
    let mut limits = d.limits.clone();
    limits.pps_per_ip = env("COMUNIC_PROBE_PPS", limits.pps_per_ip);
    limits.burst_per_ip = limits.pps_per_ip * 2.0;
    let report: u64 = env("COMUNIC_PROBE_REPORT_MIN", 5);
    Config {
        bind: env("COMUNIC_PROBE_BIND", d.bind),
        sip_port: env("COMUNIC_PROBE_SIP_PORT", d.sip_port),
        control_port: env("COMUNIC_PROBE_CONTROL_PORT", d.control_port),
        alt_port: env("COMUNIC_PROBE_ALT_PORT", d.alt_port),
        rtp_port: env("COMUNIC_PROBE_RTP_PORT", d.rtp_port),
        secret: std::env::var("COMUNIC_PROBE_SECRET").ok().filter(|s| !s.is_empty()).map(String::into_bytes),
        limits,
        report_every: (report > 0).then(|| Duration::from_secs(report * 60)),
    }
}

/// Pede um cookie ao servidor local; código 0 = saudável.
fn check() -> i32 {
    let port: u16 = env("COMUNIC_PROBE_CONTROL_PORT", wire::DEFAULT_CONTROL_PORT);
    let ok = (|| {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        s.send_to(&Msg::Hello.encode(), (Ipv4Addr::LOCALHOST, port)).ok()?;
        let mut b = [0u8; 128];
        let n = s.recv(&mut b).ok()?;
        matches!(Msg::decode(&b[..n]), Some(Msg::Cookie { .. })).then_some(())
    })()
    .is_some();
    if ok {
        println!("ok");
        0
    } else {
        eprintln!("o servidor não respondeu na porta {port}/udp");
        1
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("check") => std::process::exit(check()),
        Some("--version" | "-V") => {
            println!("comunic-probe {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!("comunic-probe [check] — Servidor de testes da Comunic. Veja crates/probe/README.md.");
            return;
        }
        Some(other) => {
            eprintln!("Argumento desconhecido: {other}");
            std::process::exit(2);
        }
        None => {}
    }
    let cfg = config();
    let random_secret = cfg.secret.is_none();
    let r = server::start(cfg).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let p = r.ports;
    eprintln!(
        "comunic-probe {} no ar — SIP {}/udp+tcp, controle {}/udp, alternativa {}/udp, eco RTP {}/udp",
        env!("CARGO_PKG_VERSION"),
        p.sip,
        p.control,
        p.alt,
        p.rtp
    );
    if random_secret {
        eprintln!("aviso: COMUNIC_PROBE_SECRET não definida — os cookies mudam a cada reinício");
    }
    loop {
        std::thread::park();
    }
}
