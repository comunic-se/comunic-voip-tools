//! Laboratório do discador: sobe um PABX de mentira em 127.0.0.1:5090 e dois "robôs" (ramais 1002
//! e 1003, com tons de teste de 1 kHz e 1,7 kHz) que atendem sozinhos depois de 2 s. O ramal 1001
//! (senha SenhaForte1) fica livre para o app. Comandos por arquivo (um por linha), lidos a cada
//! segundo de `LAB_CMD` (padrão: lab.cmd na pasta atual):
//!
//!   dial 1002 1001     o robô 1002 liga para o 1001
//!   hangup 1002        o robô 1002 desliga tudo
//!   dtmf 1002 123#     o robô 1002 manda teclas
//!   hold 1002 on|off   o robô 1002 põe/tira de espera
//!
//! `cargo run -p comunic-phone --example lab`

#[path = "../tests/common/pbx.rs"]
mod pbx;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comunic_core::voip::Transport;
use comunic_phone::audio::TestAudio;
use comunic_phone::config::{default_codecs, AccountConfig, DtmfMode, PhoneConfig, SrtpMode};
use comunic_phone::{CallState, Phone, PhoneEvent};

fn robot(user: &str, tone: f32, srv: &str) -> Arc<Phone> {
    let dir = std::env::temp_dir().join(format!("comunic-lab-{user}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut cfg = PhoneConfig::default();
    cfg.accounts.push(AccountConfig {
        id: format!("r{user}"),
        label: format!("Robô {user}"),
        enabled: true,
        server: srv.into(),
        port: None,
        domain: "fakepbx".into(),
        user: user.into(),
        auth_user: String::new(),
        password: pbx::PASS.into(),
        transport: Transport::Udp,
        display_name: format!("Robô {user}"),
        srtp: SrtpMode::Optional,
        codecs: default_codecs(),
        register: true,
        expires: 300,
        dtmf: DtmfMode::Auto,
        voicemail: String::new(),
        auto_answer: false,
        dnd: false,
        pbx_id: None,
    });
    cfg.rtp_ports = if user == "1002" { (40000, 40100) } else { (40200, 40300) };
    cfg.save(&dir).unwrap();
    let (audio, _rec) = TestAudio::new(tone);
    let slot: Arc<Mutex<Option<Arc<Phone>>>> = Arc::default();
    let s2 = Arc::clone(&slot);
    let name = user.to_string();
    let p = Phone::start(
        &dir,
        Some(Box::new(audio)),
        Box::new(move |e| match &e {
            PhoneEvent::Call { call } => {
                println!(
                    "[{name}] {} {:?} {} {}",
                    call.id,
                    call.state,
                    call.number,
                    call.reason.clone().unwrap_or_default()
                );
                if call.state == CallState::Incoming {
                    let (s3, id) = (Arc::clone(&s2), call.id.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(2));
                        if let Some(p) = s3.lock().unwrap().as_ref() {
                            let _ = p.answer(&id);
                        }
                    });
                }
            }
            PhoneEvent::Dtmf { key, .. } => println!("[{name}] DTMF {key}"),
            PhoneEvent::Accounts { accounts } => {
                for a in accounts {
                    println!("[{name}] conta {} {}", a.state, a.detail);
                }
            }
            PhoneEvent::Notice { text, .. } => println!("[{name}] aviso: {text}"),
            _ => {}
        }),
    );
    *slot.lock().unwrap() = Some(Arc::clone(&p));
    p
}

fn main() {
    let pbx = pbx::start_pbx_at("127.0.0.1:5090");
    let srv = pbx.addr.to_string();
    println!("PABX de mentira em {srv} (ramal 1001, senha {})", pbx::PASS);
    let robots: HashMap<&str, Arc<Phone>> =
        [("1002", robot("1002", 1000.0, &srv)), ("1003", robot("1003", 1700.0, &srv))].into();
    let cmd_file = std::env::var("LAB_CMD").unwrap_or_else(|_| "lab.cmd".into());
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let Ok(text) = std::fs::read_to_string(&cmd_file) else { continue };
        let _ = std::fs::remove_file(&cmd_file);
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let Some(p) = w.get(1).and_then(|r| robots.get(r)) else { continue };
            let first = || p.calls().first().map(|c| c.id.clone());
            let r = match (w[0], w.get(2)) {
                ("dial", Some(t)) => p.dial(None, t).map(|_| ()),
                ("hangup", _) => p.calls().iter().try_for_each(|c| p.hangup(&c.id)),
                ("dtmf", Some(k)) => first().map_or(Ok(()), |id| p.dtmf(&id, k)),
                ("hold", Some(on)) => first().map_or(Ok(()), |id| p.hold(&id, *on == "on")),
                _ => Ok(()),
            };
            println!("> {line}: {r:?}");
        }
    }
}
