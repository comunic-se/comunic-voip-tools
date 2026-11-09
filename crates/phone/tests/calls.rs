//! Testes de ponta a ponta do discador: três telefones (com áudio de teste) registrados num
//! PABX de mentira (registrar + proxy SIP sem estado, em UDP) fazem chamadas de verdade entre si.

mod common;

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::pbx::{start_pbx, start_pbx_streams, Pbx, PASS};
use comunic_core::voip::Transport;
use comunic_phone::audio::TestAudio;
use comunic_phone::config::{default_codecs, AccountConfig, DtmfMode, PhoneConfig, SrtpMode};
use comunic_phone::{CallState, CallView, Phone, PhoneEvent};

// ───────────────────────────────────────── telefones

struct Tel {
    phone: Arc<Phone>,
    ev: Receiver<PhoneEvent>,
    calls: Arc<Mutex<HashMap<String, CallView>>>,
    rec: Arc<Mutex<Vec<i16>>>,
    dtmf: Arc<Mutex<Vec<char>>>,
    _dir: std::path::PathBuf,
}

fn account(
    server: std::net::SocketAddr,
    transport: Transport,
    user: &str,
    pass: &str,
    srtp: SrtpMode,
) -> AccountConfig {
    AccountConfig {
        id: format!("acc{user}"),
        label: format!("Ramal {user}"),
        enabled: true,
        server: server.to_string(),
        port: None,
        domain: "fakepbx".into(),
        user: user.into(),
        auth_user: String::new(),
        password: pass.into(),
        transport,
        display_name: format!("Teste {user}"),
        srtp,
        codecs: default_codecs(),
        register: true,
        expires: 300,
        dtmf: DtmfMode::Auto,
        voicemail: "*2".into(),
        auto_answer: false,
        dnd: false,
        pbx_id: None,
    }
}

fn tel(pbx: &Pbx, user: &str, tone: f32, srtp: SrtpMode, pass: &str) -> Tel {
    tel_on(pbx.addr, Transport::Udp, user, tone, srtp, pass)
}

fn tel_on(
    server: std::net::SocketAddr,
    transport: Transport,
    user: &str,
    tone: f32,
    srtp: SrtpMode,
    pass: &str,
) -> Tel {
    let dir =
        std::env::temp_dir().join(format!("comunic-phone-test-{}-{user}-{}", std::process::id(), rand()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut cfg = PhoneConfig::default();
    cfg.accounts.push(account(server, transport, user, pass, srtp));
    cfg.default_account = Some(format!("acc{user}"));
    let base = 20000 + (rand() % 200) as u16 * 100;
    cfg.rtp_ports = (base, base + 98);
    cfg.save(&dir).unwrap();
    let (audio, rec) = TestAudio::new(tone);
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let calls = Arc::new(Mutex::new(HashMap::new()));
    let dtmf = Arc::new(Mutex::new(Vec::new()));
    let (c2, d2) = (Arc::clone(&calls), Arc::clone(&dtmf));
    let phone = Phone::start(
        &dir,
        Some(Box::new(audio)),
        Box::new(move |e| {
            match &e {
                PhoneEvent::Call { call } => {
                    c2.lock().unwrap().insert(call.id.clone(), call.clone());
                }
                PhoneEvent::Dtmf { key, .. } => d2.lock().unwrap().push(*key),
                _ => {}
            }
            let _ = tx.lock().unwrap().send(e);
        }),
    );
    Tel { phone, ev: rx, calls, rec, dtmf, _dir: dir }
}

fn rand() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).unwrap();
    u64::from_le_bytes(b)
}

fn wait<F: FnMut() -> bool>(what: &str, secs: u64, mut f: F) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("tempo esgotado esperando: {what}");
}

impl Tel {
    fn registered(&self) {
        wait("registro", 10, || {
            while self.ev.try_recv().is_ok() {}
            let acc = self.phone.accounts();
            !acc.is_empty() && acc.iter().all(|a| a.state == "registered")
        });
    }
    fn call(&self, id: &str) -> Option<CallView> {
        self.calls.lock().unwrap().get(id).cloned()
    }
    fn wait_state(&self, id: &str, st: CallState) -> CallView {
        wait(&format!("{id} em {st:?}"), 10, || self.call(id).is_some_and(|c| c.state == st));
        self.call(id).unwrap()
    }
    /// Espera tocar uma chamada recebida e devolve o id.
    fn wait_incoming(&self) -> String {
        let mut id = None;
        if std::env::var("DUMP").is_ok() {
            std::thread::sleep(Duration::from_secs(3));
            for a in self.phone.accounts() {
                for l in self.phone.trace(&a.id) {
                    eprintln!("[{}] {} {}\n{}", a.id, l.dir, l.summary, l.raw);
                }
            }
        }
        wait("chamada recebida", 10, || {
            id = self
                .calls
                .lock()
                .unwrap()
                .values()
                .find(|c| c.state == CallState::Incoming)
                .map(|c| c.id.clone());
            id.is_some()
        });
        id.unwrap()
    }
    fn active(&self) -> Vec<CallView> {
        self.phone.calls()
    }
    /// Potência relativa de uma frequência no que foi ouvido no último `ms`.
    fn heard(&self, hz: f32, ms: usize) -> f64 {
        let r = self.rec.lock().unwrap();
        let n = 16 * ms;
        let x = &r[r.len().saturating_sub(n)..];
        power(x, hz)
    }
}

fn power(x: &[i16], hz: f32) -> f64 {
    let w = 2.0 * std::f64::consts::PI * hz as f64 / 16000.0;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0f64, 0f64);
    for &v in x {
        let s0 = v as f64 + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() / x.len().max(1) as f64
}

// ───────────────────────────────────────── cenários

#[test]
fn call_audio_dtmf_hold_and_history() {
    let pbx = start_pbx();
    let a = tel(&pbx, "1001", 440.0, SrtpMode::Off, PASS);
    let b = tel(&pbx, "1002", 1000.0, SrtpMode::Off, PASS);
    a.registered();
    b.registered();

    let ca = a.phone.dial(None, "1002").unwrap();
    let cb = b.wait_incoming();
    assert_eq!(b.call(&cb).unwrap().number, "1001");
    assert_eq!(b.call(&cb).unwrap().name.as_deref(), Some("Teste 1001"));
    a.wait_state(&ca, CallState::Ringing);
    b.phone.answer(&cb).unwrap();
    let va = a.wait_state(&ca, CallState::Connected);
    b.wait_state(&cb, CallState::Connected);
    assert_eq!(va.codec.as_deref(), Some("G.722 (HD)"));
    std::thread::sleep(Duration::from_millis(1500));
    // cada um ouve o tom do outro
    assert!(a.heard(1000.0, 800) > 5.0 * a.heard(440.0, 800).max(1.0), "A não ouviu B");
    assert!(b.heard(440.0, 800) > 5.0 * b.heard(1000.0, 800).max(1.0), "B não ouviu A");

    // DTMF (RFC 4733)
    a.phone.dtmf(&ca, "19#").unwrap();
    wait("DTMF em B", 5, || b.dtmf.lock().unwrap().len() >= 3);
    assert_eq!(*b.dtmf.lock().unwrap(), vec!['1', '9', '#']);

    // espera e retomada
    a.phone.hold(&ca, true).unwrap();
    wait("B vê a espera", 5, || b.call(&cb).is_some_and(|c| c.remote_held));
    assert!(a.call(&ca).unwrap().held);
    std::thread::sleep(Duration::from_millis(600));
    assert!(b.heard(440.0, 400) < 50.0, "A em espera não pode mandar áudio");
    a.phone.hold(&ca, false).unwrap();
    wait("B vê a retomada", 5, || b.call(&cb).is_some_and(|c| !c.remote_held));
    std::thread::sleep(Duration::from_millis(800));
    assert!(b.heard(440.0, 500) > 100.0, "áudio não voltou depois da espera");

    // mudo
    a.phone.mute(&ca, true).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(b.heard(440.0, 400) < 50.0, "mudo não cortou o microfone");
    a.phone.mute(&ca, false).unwrap();

    // B desliga
    b.phone.hangup(&cb).unwrap();
    let end = a.wait_state(&ca, CallState::Ended);
    assert_eq!(end.result, "atendida");
    wait("histórico", 5, || !a.phone.history(10).is_empty() && !b.phone.history(10).is_empty());
    let h = &a.phone.history(10)[0];
    assert!(h.outgoing && h.number == "1002" && h.result == "atendida" && h.duration_s >= 2, "{h:?}");
    assert!(h.mos.is_some_and(|m| m > 4.0), "{h:?}");
    assert!(a.active().is_empty() && b.active().is_empty());
}

#[test]
fn cancel_reject_and_busy() {
    let pbx = start_pbx();
    let a = tel(&pbx, "2001", 440.0, SrtpMode::Off, PASS);
    let b = tel(&pbx, "2002", 1000.0, SrtpMode::Off, PASS);
    a.registered();
    b.registered();

    // A desiste antes de B atender
    let ca = a.phone.dial(None, "2002").unwrap();
    let cb = b.wait_incoming();
    a.wait_state(&ca, CallState::Ringing);
    a.phone.hangup(&ca).unwrap();
    let vb = b.wait_state(&cb, CallState::Ended);
    assert_eq!(vb.result, "perdida");
    assert_eq!(a.call(&ca).unwrap().result, "cancelada");

    // B recusa (ocupado)
    let ca = a.phone.dial(None, "2002").unwrap();
    let cb = b.wait_incoming();
    b.phone.reject(&cb, true).unwrap();
    let va = a.wait_state(&ca, CallState::Ended);
    assert_eq!(va.result, "ocupado", "{va:?}");
    assert!(va.reason.unwrap().contains("ocupado"));

    // número inexistente
    let ca = a.phone.dial(None, "9999").unwrap();
    let va = a.wait_state(&ca, CallState::Ended);
    assert!(va.reason.unwrap().contains("não encontrado"));
    wait("histórico de B", 5, || b.phone.history(10).len() >= 2);
}

#[test]
fn blind_and_attended_transfer() {
    let pbx = start_pbx();
    let a = tel(&pbx, "3001", 440.0, SrtpMode::Off, PASS);
    let b = tel(&pbx, "3002", 1000.0, SrtpMode::Off, PASS);
    let c = tel(&pbx, "3003", 1700.0, SrtpMode::Off, PASS);
    a.registered();
    b.registered();
    c.registered();

    // cega: A fala com B e transfere B para C
    let ab = a.phone.dial(None, "3002").unwrap();
    let ba = b.wait_incoming();
    b.phone.answer(&ba).unwrap();
    a.wait_state(&ab, CallState::Connected);
    a.phone.transfer(&ab, "3003").unwrap();
    let cb = c.wait_incoming();
    c.phone.answer(&cb).unwrap();
    let va = a.wait_state(&ab, CallState::Ended);
    assert_eq!(va.result, "transferida", "{va:?}");
    wait("B fala com C", 10, || {
        b.active().iter().any(|x| x.number == "3003" && x.state == CallState::Connected)
    });
    wait("B sem a chamada de A", 10, || !b.active().iter().any(|x| x.id == ba));
    std::thread::sleep(Duration::from_millis(1200));
    assert!(c.heard(1000.0, 600) > 100.0, "C não ouve B depois da transferência");
    for t in [&b, &c] {
        for x in t.active() {
            t.phone.hangup(&x.id).unwrap();
        }
    }
    wait("tudo desligado", 10, || b.active().is_empty() && c.active().is_empty());

    // assistida: A fala com B, consulta C e junta B com C
    let ab = a.phone.dial(None, "3002").unwrap();
    let ba = b.wait_incoming();
    b.phone.answer(&ba).unwrap();
    a.wait_state(&ab, CallState::Connected);
    let ac = a.phone.dial(None, "3003").unwrap(); // B vai para espera
    wait("B em espera", 5, || a.call(&ab).is_some_and(|x| x.held));
    let ca = c.wait_incoming();
    c.phone.answer(&ca).unwrap();
    a.wait_state(&ac, CallState::Connected);
    a.phone.attended(&ab, &ac).unwrap();
    wait("A fora das duas", 10, || a.active().is_empty());
    wait("B fala com C", 10, || {
        b.active().iter().any(|x| x.state == CallState::Connected && x.number == "3003")
            && c.active().iter().any(|x| x.state == CallState::Connected && x.number == "3002")
    });
    std::thread::sleep(Duration::from_millis(1200));
    assert!(c.heard(1000.0, 600) > 100.0, "C não ouve B depois da assistida");
    assert!(b.heard(1700.0, 600) > 100.0, "B não ouve C depois da assistida");
    let h = a.phone.history(5);
    assert!(h.iter().take(2).all(|e| e.result == "transferida"), "{h:?}");
}

#[test]
fn three_way_conference_and_srtp() {
    let pbx = start_pbx();
    let a = tel(&pbx, "4001", 440.0, SrtpMode::Required, PASS);
    let b = tel(&pbx, "4002", 1000.0, SrtpMode::Optional, PASS);
    let c = tel(&pbx, "4003", 1700.0, SrtpMode::Required, PASS);
    a.registered();
    b.registered();
    c.registered();
    let ab = a.phone.dial(None, "4002").unwrap();
    let ba = b.wait_incoming();
    b.phone.answer(&ba).unwrap();
    let v = a.wait_state(&ab, CallState::Connected);
    assert!(v.srtp, "SRTP não negociado: {v:?}");
    let ac = a.phone.dial(None, "4003").unwrap();
    let ca = c.wait_incoming();
    c.phone.answer(&ca).unwrap();
    a.wait_state(&ac, CallState::Connected);
    a.phone.conference(&[ab.clone(), ac.clone()]).unwrap();
    wait("conferência", 5, || a.active().iter().all(|x| x.conference && !x.held));
    std::thread::sleep(Duration::from_millis(1500));
    // C ouve A e B; B ouve A e C; A ouve os dois
    assert!(c.heard(440.0, 800) > 100.0 && c.heard(1000.0, 800) > 100.0, "C não ouve os dois");
    assert!(b.heard(440.0, 800) > 100.0 && b.heard(1700.0, 800) > 100.0, "B não ouve os dois");
    assert!(a.heard(1000.0, 800) > 100.0 && a.heard(1700.0, 800) > 100.0, "A não ouve os dois");
    // sai B: A e C continuam
    b.phone.hangup(&ba).unwrap();
    a.wait_state(&ab, CallState::Ended);
    std::thread::sleep(Duration::from_millis(800));
    assert!(c.heard(440.0, 500) > 100.0);
    a.phone.hangup(&ac).unwrap();
    c.wait_state(&ca, CallState::Ended);
}

#[test]
fn wrong_password_stops_retrying() {
    let pbx = start_pbx();
    let a = tel(&pbx, "5001", 440.0, SrtpMode::Off, "errada");
    wait("falha de registro", 10, || {
        a.phone.accounts().iter().any(|x| x.state == "failed" && x.detail.contains("Senha recusada"))
    });
    let n = pbx.seen.lock().unwrap().iter().filter(|m| *m == "REGISTER").count();
    std::thread::sleep(Duration::from_secs(2));
    let n2 = pbx.seen.lock().unwrap().iter().filter(|m| *m == "REGISTER").count();
    assert_eq!(n, n2, "continuou tentando com a senha errada");
    assert!(n <= 2);
}

#[test]
fn tcp_and_tls_with_srtp() {
    let pbx = start_pbx_streams();
    let a = tel_on(pbx.tls.unwrap(), Transport::Tls, "6001", 440.0, SrtpMode::Required, PASS);
    let b = tel_on(pbx.tcp.unwrap(), Transport::Tcp, "6002", 1000.0, SrtpMode::Optional, PASS);
    a.registered();
    b.registered();
    assert_eq!(a.phone.accounts()[0].tls_verified, Some(false), "certificado de teste é autoassinado");
    let ca = a.phone.dial(None, "6002").unwrap();
    let cb = b.wait_incoming();
    b.phone.answer(&cb).unwrap();
    let va = a.wait_state(&ca, CallState::Connected);
    assert!(va.srtp && va.tls, "{va:?}");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(b.heard(440.0, 800) > 100.0, "B não ouviu A (TLS/SRTP)");
    assert!(a.heard(1000.0, 800) > 100.0, "A não ouviu B (TCP/SRTP)");
    b.phone.dtmf(&cb, "7").unwrap();
    wait("DTMF em A", 5, || a.dtmf.lock().unwrap().contains(&'7'));
    a.phone.hold(&ca, true).unwrap();
    wait("B vê a espera", 5, || b.call(&cb).is_some_and(|c| c.remote_held));
    a.phone.hangup(&ca).unwrap();
    b.wait_state(&cb, CallState::Ended);
}

/// Desligar logo depois de discar (antes da conta publicar a chamada), com o destino em
/// atendimento automático: nada pode ficar "na linha" de nenhum dos lados.
#[test]
fn hangup_right_after_dial() {
    let pbx = start_pbx();
    let a = tel(&pbx, "7001", 440.0, SrtpMode::Off, PASS);
    let b = tel(&pbx, "7002", 1000.0, SrtpMode::Off, PASS);
    a.registered();
    b.registered();
    let mut cfg = b.phone.config();
    cfg.accounts[0].auto_answer = true;
    cfg.accounts[0].password = PASS.into();
    b.phone.set_config(cfg).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..3 {
        let ca = a.phone.dial(None, "7002").unwrap();
        a.phone.hangup(&ca).unwrap();
        wait("B sem chamadas", 10, || b.active().is_empty());
        assert!(a.active().is_empty());
    }
}

/// A porta do PABX mudou (a conta aponta para uma porta onde nada responde): o discador percebe
/// pelo "porta inalcançável", procura e sugere a porta nova.
#[test]
fn suggests_moved_pbx_port() {
    let Ok(probe) = std::net::UdpSocket::bind("127.0.0.1:15060") else { return };
    drop(probe);
    let pbx = common::pbx::start_pbx_at("127.0.0.1:15060");
    let wrong: std::net::SocketAddr = "127.0.0.1:5062".parse().unwrap();
    let a = tel_on(wrong, Transport::Udp, "8001", 440.0, SrtpMode::Off, PASS);
    wait("sugestão de porta", 40, || {
        a.phone.accounts().iter().any(|x| x.suggestion.as_ref().is_some_and(|s| s.port == 15060))
    });
    let acc = &a.phone.accounts()[0];
    assert_eq!(acc.state, "failed", "{acc:?}");
    assert!(acc.address.as_deref().unwrap_or("").contains(":5062"), "{acc:?}");
    // aplicando a porta sugerida, registra
    let mut cfg = a.phone.config();
    cfg.accounts[0].port = Some(15060);
    cfg.accounts[0].password = PASS.into();
    a.phone.set_config(cfg).unwrap();
    wait("registro na porta nova", 20, || a.phone.accounts().iter().any(|x| x.state == "registered"));
    assert!(a.phone.accounts()[0].suggestion.is_none());
    let _ = pbx;
}
