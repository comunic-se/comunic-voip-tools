//! Agente SIP de uma conta (ramal): registro, chamadas feitas e recebidas, espera, DTMF,
//! transferência (cega e assistida) e recepção de transferências. Uma thread por conta é dona
//! da conexão com o PABX; a interface manda comandos por canal.

use comunic_core::{tr, trf};
use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use comunic_core::net::sip::{rand_token, SipMessage, USER_AGENT};
use comunic_core::voip::transport::{resolve, Conn, Transport};
use comunic_core::voip::{branch, digest, seen_from, tag, Request};

use crate::codec::CodecId;
use crate::config::{AccountConfig, DtmfMode, SrtpMode};
use crate::media::{allocate, MediaStream, Ports, StartParams, Tone};
use crate::phone::{now_ms, CallState, CallView, Shared};
use crate::sdp::{self, Direction, Local, Negotiated, Sdp};
use crate::sipmsg::{self as sm, ALLOW, SUPPORTED};
use crate::srtp;

const T1: Duration = Duration::from_millis(500);
const T2: Duration = Duration::from_secs(4);
const TX_TIMEOUT: Duration = Duration::from_secs(32);

#[derive(Debug)]
pub(crate) enum Cmd {
    Dial { call: String, target: String },
    Answer(String),
    Reject(String, u16),
    Hangup(String),
    Hold(String, bool),
    Mute(String, bool),
    Dtmf(String, String),
    Transfer { call: String, target: String },
    Attended { call: String, with: String },
    Conference(String, bool),
    Reregister,
    Update(Box<AccountConfig>),
    Shutdown,
}

struct ClientTx {
    call_id: String,
    cseq: u32,
    method: String,
    req: Request,
    raw: String,
    next: Instant,
    interval: Duration,
    deadline: Instant,
    provisional: bool,
    auth_tries: u32,
}

#[derive(Default)]
struct Reg {
    call_id: String,
    from_tag: String,
    cseq: u32,
    expires: u32,
    refresh_at: Option<Instant>,
    retry_at: Option<Instant>,
    failures: u32,
    registered: bool,
    /// Senha recusada: não insiste (o PABX bloquearia o IP).
    blocked: bool,
    auth_tries: u32,
    nat_fixed: bool,
}

struct LocalMedia {
    session_id: u64,
    version: u64,
    port: u16,
    key: Option<String>,
    /// Perfil oferecido/respondido (RTP/SAVP).
    secure: bool,
    /// Incluir a chave no SDP.
    offer_key: bool,
}

struct Call {
    id: String,
    call_id: String,
    outgoing: bool,
    /// From/To (com tag) do nosso lado e do outro.
    local_hdr: String,
    remote_hdr: String,
    remote_target: String,
    route: Vec<String>,
    cseq: u32,
    state: CallState,
    number: String,
    name: Option<String>,
    started: i64,
    connected: Option<i64>,
    /// Para cancelar/repetir o INVITE inicial (UAC) ou responder (UAS).
    invite: Option<Request>,
    invite_in: Option<SipMessage>,
    last_resp: Option<String>,
    /// 200 OK do INVITE recebido aguardando ACK (UDP: retransmite).
    ok_retx: Option<(String, Instant, Duration, Instant)>,
    awaiting_ack_sdp: bool,
    ack_raw: Option<String>,
    ports: Option<Ports>,
    lm: LocalMedia,
    media: Option<Arc<MediaStream>>,
    neg: Option<Negotiated>,
    remote_offer: Option<Sdp>,
    local_hold: bool,
    want_hold: bool,
    remote_hold: bool,
    muted: bool,
    conference: bool,
    reinvite_cseq: Option<u32>,
    reinvite_retry: Option<Instant>,
    cancel_sent: bool,
    hangup_requested: bool,
    redirected: bool,
    transfer: Option<String>,
    transferred: bool,
    /// Nós somos o transferido: chamada original que espera o NOTIFY.
    refer_from: Option<String>,
    /// Ao conectar, encerrar esta chamada (Replaces recebido).
    replaces: Option<String>,
    /// Ao concluir a transferência assistida, encerrar esta (consulta).
    bye_after: Option<(String, Instant)>,
    reason: Option<String>,
    result: &'static str,
}

pub(crate) struct Worker {
    cfg: AccountConfig,
    shared: Arc<Shared>,
    rx: Receiver<Cmd>,
    conn: Option<Conn>,
    connect_at: Instant,
    connect_fails: u32,
    reg: Reg,
    calls: Vec<Call>,
    txs: Vec<ClientTx>,
    /// Endereço público (Via received/rport) quando atrás de NAT.
    public: Option<SocketAddr>,
    cnonce: String,
    nc: u32,
    last_keepalive: Instant,
    /// Respostas finais de chamadas encerradas (para INVITE retransmitido).
    ended: Vec<(String, String, Instant)>,
    /// INVITEs de chamadas já encerradas por nós (canceladas): a resposta que chegar depois
    /// ainda precisa de ACK — e um 200 atrasado, de ACK + BYE, senão o outro lado fica na linha.
    zombies: Vec<(String, Request, Instant)>,
    /// Para onde conectou de fato ("200.1.2.3:5060 UDP").
    address: Option<String>,
    /// Falhas seguidas sem resposta do PABX (conexão ou registro).
    unreachable: u32,
    /// Procura da porta em andamento / feita por último.
    discovery: Option<std::sync::mpsc::Receiver<Result<Vec<comunic_core::voip::discover::Found>, String>>>,
    discovery_at: Option<Instant>,
    suggestion: Option<comunic_core::voip::discover::Found>,
    /// Mudou servidor/ramal/senha durante uma chamada: reconecta quando ela acabar.
    pending_reconnect: Option<Box<AccountConfig>>,
    domain: String,
    server_host: String,
}

fn local_ip_for(remote: SocketAddr) -> IpAddr {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect(remote)?;
            s.local_addr()
        })
        .map(|a| a.ip())
        .unwrap_or(IpAddr::from([127, 0, 0, 1]))
}

impl Worker {
    pub(crate) fn run(cfg: AccountConfig, shared: Arc<Shared>, rx: Receiver<Cmd>) {
        let mut w = Worker {
            domain: String::new(),
            server_host: String::new(),
            cfg,
            shared,
            rx,
            conn: None,
            connect_at: Instant::now(),
            connect_fails: 0,
            reg: Reg {
                call_id: format!("{}@comunic", rand_token(20)),
                from_tag: tag(),
                ..Default::default()
            },
            calls: Vec::new(),
            txs: Vec::new(),
            public: None,
            cnonce: rand_token(16),
            nc: 0,
            last_keepalive: Instant::now(),
            ended: Vec::new(),
            zombies: Vec::new(),
            pending_reconnect: None,
            address: None,
            unreachable: 0,
            discovery: None,
            discovery_at: None,
            suggestion: None,
        };
        w.publish_account(
            "connecting",
            tr!("Conectando ao PABX…", "Connecting to the PBX…", "正在连接 PBX…"),
        );
        w.main_loop();
    }

    fn main_loop(&mut self) {
        loop {
            // comandos (espera curta quando não há conexão)
            let wait =
                if self.conn.is_some() { Duration::from_millis(0) } else { Duration::from_millis(100) };
            match self.rx.recv_timeout(wait) {
                Ok(Cmd::Shutdown) => {
                    self.shutdown();
                    return;
                }
                Ok(c) => {
                    self.command(c);
                    while let Ok(c) = self.rx.try_recv() {
                        if matches!(c, Cmd::Shutdown) {
                            self.shutdown();
                            return;
                        }
                        self.command(c);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.conn.is_none() && Instant::now() >= self.connect_at {
                self.connect();
            }
            self.timers();
            // mensagens do PABX
            let until = Instant::now() + Duration::from_millis(20);
            while let Some(conn) = self.conn.as_mut() {
                match conn.recv(until) {
                    Some((m, raw)) => self.incoming(m, &raw),
                    None => {
                        if !conn.alive() {
                            self.lost_connection(tr!(
                                "o PABX fechou a conexão",
                                "the PBX closed the connection",
                                "PBX 关闭了连接"
                            ));
                        } else if conn.refused {
                            // ICMP "porta inalcançável": nada escuta SIP nessa porta do PABX
                            let at = self.address.clone().unwrap_or_default();
                            self.not_reachable();
                            self.lost_connection(&trf!(
                                "nada responde SIP em {at} (porta fechada no PABX ou porta errada na conta)", "nothing answers SIP at {at} (port closed on the PBX or wrong port in the account)", "{at} 上没有任何 SIP 响应（PBX 端口已关闭或账户中端口错误）"
                            ));
                        }
                        break;
                    }
                }
            }
        }
    }

    // ───────────────────────────────────────── conexão e registro

    fn connect(&mut self) {
        let tr = self.cfg.transport;
        let res = resolve(&self.cfg.server_addr(), tr).and_then(|t| {
            self.server_host = t.host.clone();
            self.address =
                Some(format!("{}:{} {}{}", t.ip, t.port, tr.name(), if t.srv { " (DNS SRV)" } else { "" }));
            self.domain = if self.cfg.domain.trim().is_empty() {
                t.host.clone()
            } else {
                self.cfg.domain.trim().to_string()
            };
            Conn::open(&t, tr, Duration::from_secs(5))
        });
        match res {
            Ok(c) => {
                if let Some(t) = &c.tls {
                    if !t.verified {
                        self.shared.notice(
                            "warning",
                            &trf!(
                                "{}: certificado TLS do PABX não confere ({}). A chamada continua cifrada, mas confira o certificado.", "{}: the PBX TLS certificate doesn't match ({}). The call is still encrypted, but check the certificate.", "{}：PBX 的 TLS 证书不匹配（{}）。通话仍然加密，但请检查证书。",
                                self.cfg.title(),
                                t.error.clone().unwrap_or_default()
                            ),
                        );
                    }
                }
                self.conn = Some(c);
                self.connect_fails = 0;
                self.public = None;
                self.reg.nat_fixed = false;
                if self.cfg.register {
                    self.register(self.cfg.expires.clamp(60, 3600));
                } else {
                    self.publish_account(
                        "no_register",
                        tr!(
                            "Sem registro: só faz chamadas",
                            "Not registered: outgoing calls only",
                            "未注册：仅可拨出"
                        ),
                    );
                }
            }
            Err(e) => {
                self.connect_fails += 1;
                let secs = (10u64 << self.connect_fails.min(5)).min(300);
                self.connect_at = Instant::now() + Duration::from_secs(secs);
                // DNS que não resolve não é porta errada; recusa/sem resposta pode ser
                if !e.contains("DNS") && !e.contains(tr!("Informe", "Enter", "请填写")) {
                    self.not_reachable();
                }
                self.publish_account(
                    "failed",
                    &trf!(
                        "{e} — nova tentativa em {secs} s",
                        "{e} — retrying in {secs} s",
                        "{e} — {secs} 秒后重试"
                    ),
                );
            }
        }
    }

    /// O PABX não respondeu onde a conta aponta. Na segunda vez seguida, procura (em segundo
    /// plano, no máximo a cada 10 min) se ele responde SIP em outra porta ou transporte.
    fn not_reachable(&mut self) {
        self.unreachable += 1;
        let due = self.discovery_at.is_none_or(|t| t.elapsed() > Duration::from_secs(600));
        if self.unreachable < 2 || !due || self.discovery.is_some() {
            return;
        }
        self.discovery_at = Some(Instant::now());
        let (tx, rx) = std::sync::mpsc::channel();
        let (host, _) = comunic_core::voip::transport::split_server(&self.cfg.server);
        std::thread::spawn(move || {
            use comunic_core::voip::transport::Transport as T;
            let r = comunic_core::voip::discover::find_sip_ports(
                &host,
                &[T::Udp, T::Tcp, T::Tls],
                Duration::from_millis(1500),
            );
            let _ = tx.send(r);
        });
        self.discovery = Some(rx);
    }

    /// Resultado da procura de porta: sugere a melhor se não for a configurada.
    fn poll_discovery(&mut self) {
        let Some(rx) = self.discovery.as_ref() else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.discovery = None;
        let Ok(found) = r else { return };
        let port_now = self.cfg.port.unwrap_or_else(|| {
            self.address
                .as_ref()
                .and_then(|a| a.split_whitespace().next()?.rsplit_once(':')?.1.parse().ok())
                .unwrap_or(self.cfg.transport.default_port())
        });
        let same =
            |f: &comunic_core::voip::discover::Found| f.transport == self.cfg.transport && f.port == port_now;
        if found.iter().any(same) || self.reg.registered {
            return; // responde onde está configurado: o problema é outro
        }
        // prefere o mesmo transporte; senão o mais rápido
        let best = found.iter().find(|f| f.transport == self.cfg.transport).or(found.first()).cloned();
        if let Some(b) = best {
            self.shared.notice(
                "warning",
                &trf!(
                    "{}: o PABX não responde em {}/{}, mas respondeu SIP em {}/{}{}. A porta pode ter mudado no PABX — use o botão \"Usar porta {}\" na conta.", "{}: the PBX doesn't answer on {}/{}, but it answered SIP on {}/{}{}. The port may have changed on the PBX — use the \"Use port {}\" button on the account.", "{}：PBX 在 {}/{} 无响应，但在 {}/{}{} 响应了 SIP。PBX 上的端口可能已更改 —— 请使用账户上的“使用端口 {}”按钮。",
                    self.cfg.title(),
                    port_now,
                    self.cfg.transport.name(),
                    b.port,
                    b.transport.name(),
                    b.agent.as_ref().map(|a| format!(" ({a})")).unwrap_or_default(),
                    b.port
                ),
            );
            let detail = trf!(
                "nada responde SIP em {}/{} — o PABX respondeu em {}/{}",
                "nothing answers SIP on {}/{} — the PBX answered on {}/{}",
                "{}/{} 上没有 SIP 响应 —— PBX 在 {}/{} 响应",
                port_now,
                self.cfg.transport.name(),
                b.port,
                b.transport.name()
            );
            self.suggestion = Some(b);
            self.publish_account("failed", &detail);
        }
    }

    fn lost_connection(&mut self, why: &str) {
        self.conn = None;
        self.reg.registered = false;
        self.reg.refresh_at = None;
        self.txs.clear();
        self.connect_fails += 1;
        let secs = (5u64 << self.connect_fails.min(5)).min(120);
        self.connect_at = Instant::now() + Duration::from_secs(secs);
        self.publish_account(
            "failed",
            &trf!(
                "{why} — reconectando em {secs} s",
                "{why} — reconnecting in {secs} s",
                "{why} — {secs} 秒后重新连接"
            ),
        );
    }

    fn local(&self) -> SocketAddr {
        self.conn.as_ref().map(|c| c.local).unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 0)))
    }

    /// Endereço que vai no Contact e no SDP (o público, quando o PABX nos vê atrás de NAT).
    fn contact_addr(&self) -> SocketAddr {
        self.public.unwrap_or_else(|| self.local())
    }

    fn media_ip(&self) -> IpAddr {
        let ip = self.contact_addr().ip();
        if ip.is_unspecified() {
            self.conn.as_ref().map(|c| local_ip_for(c.remote)).unwrap_or(ip)
        } else {
            ip
        }
    }

    fn aor(&self) -> String {
        format!("sip:{}@{}", self.cfg.user.trim(), self.domain)
    }

    fn local_from(&self, tag: &str) -> String {
        let dn = self.cfg.display_name.trim();
        if dn.is_empty() {
            format!("<{}>;tag={tag}", self.aor())
        } else {
            format!("\"{}\" <{}>;tag={tag}", dn.replace('"', ""), self.aor())
        }
    }

    fn contact(&self) -> String {
        let a = self.contact_addr();
        let tr = self.cfg.transport;
        // muitos PABX recusam sips:; com TLS usa sip:…;transport=tls
        format!("<sip:{}@{}:{};transport={}>", self.cfg.user.trim(), a.ip(), a.port(), tr.param())
    }

    fn via(&self) -> String {
        let l = self.local();
        format!("SIP/2.0/{} {}:{};branch={};rport", self.cfg.transport.name(), l.ip(), l.port(), branch())
    }

    fn register(&mut self, expires: u32) {
        if self.conn.is_none() || self.reg.blocked {
            return;
        }
        self.reg.cseq += 1;
        self.reg.auth_tries = 0;
        let uri = format!("sip:{}", self.domain);
        let aor = format!("<{}>", self.aor());
        let req = Request::new("REGISTER", &uri)
            .h("Via", self.via())
            .h("Max-Forwards", "70")
            .h("From", self.local_from(&self.reg.from_tag.clone()))
            .h("To", aor)
            .h("Call-ID", self.reg.call_id.clone())
            .h("CSeq", format!("{} REGISTER", self.reg.cseq))
            .h("User-Agent", USER_AGENT)
            .h("Contact", format!("{};expires={expires}", self.contact()))
            .h("Expires", expires.to_string())
            .h("Allow", ALLOW)
            .h("Supported", SUPPORTED);
        if expires > 0 && !self.reg.registered {
            self.publish_account("registering", tr!("Registrando…", "Registering…", "注册中…"));
        }
        let cid = self.reg.call_id.clone();
        let cseq = self.reg.cseq;
        self.send_tx(cid, cseq, req, 0);
    }

    fn on_register(&mut self, m: &SipMessage, tx: Option<ClientTx>) {
        let code = m.status_code().unwrap_or(0);
        if code < 200 {
            return;
        }
        match code {
            200..=299 => {
                let ours = self.contact_addr().to_string();
                let granted = m
                    .headers
                    .iter()
                    .filter(|(k, _)| k == "contact")
                    .flat_map(|(_, v)| sm::split_commas(v))
                    .find(|c| c.contains(&ours))
                    .and_then(|c| sm::param(&c, "expires"))
                    .and_then(|v| v.parse().ok())
                    .or_else(|| m.get("expires").and_then(|v| v.trim().parse().ok()))
                    .unwrap_or(self.cfg.expires);
                if tx.as_ref().is_some_and(|t| t.req.get("Expires") == Some("0")) {
                    self.reg.registered = false;
                    return;
                }
                // atrás de NAT: registra de novo com o endereço público no Contact
                let seen = m
                    .get("via")
                    .and_then(|v| seen_from(v, self.local().port()))
                    .and_then(|s| s.parse::<SocketAddr>().ok());
                if let Some(p) = seen {
                    if p != self.contact_addr() && !self.reg.nat_fixed && self.cfg.transport == Transport::Udp
                    {
                        self.reg.nat_fixed = true;
                        self.public = Some(p);
                        self.register(self.cfg.expires.clamp(60, 3600));
                        return;
                    }
                }
                self.reg.registered = true;
                self.reg.failures = 0;
                self.unreachable = 0;
                self.suggestion = None;
                self.reg.expires = granted;
                let refresh =
                    (granted as u64 * 85 / 100).max(granted.saturating_sub(60).max(20) as u64 / 2).max(15);
                self.reg.refresh_at = Some(Instant::now() + Duration::from_secs(refresh));
                let detail = trf!(
                    "Registrado em {} ({}) — validade {} s{}",
                    "Registered on {} ({}) — expiry {} s{}",
                    "已注册到 {}（{}）— 有效期 {} 秒{}",
                    self.server_host,
                    self.address.clone().unwrap_or_else(|| self.cfg.transport.name().into()),
                    granted,
                    match self.public {
                        Some(p) =>
                            trf!(" · NAT: PABX vê {p}", " · NAT: PBX sees {p}", " · NAT：PBX 看到 {p}"),
                        None => String::new(),
                    }
                );
                self.publish_account("registered", &detail);
            }
            401 | 407 => {
                let Some(tx) = tx else { return };
                if tx.auth_tries >= 1
                    && !m
                        .get(if code == 401 { "www-authenticate" } else { "proxy-authenticate" })
                        .and_then(digest::parse)
                        .is_some_and(|c| c.stale)
                {
                    self.reg.blocked = true;
                    self.reg.registered = false;
                    self.publish_account(
                        "failed",
                        tr!("Senha recusada pelo PABX. Corrija a senha da conta — o discador parou de tentar para o PABX não bloquear este IP.", "Password refused by the PBX. Fix the account password — the softphone stopped trying so the PBX doesn't block this IP.", "密码被 PBX 拒绝。请修改账户密码 —— 软电话已停止重试，以免 PBX 封锁此 IP。"),
                    );
                    return;
                }
                self.reg.cseq += 1;
                let cseq = self.reg.cseq;
                self.retry_auth(tx, m, cseq);
            }
            423 => {
                let min = m.get("min-expires").and_then(|v| v.trim().parse().ok()).unwrap_or(600);
                self.cfg.expires = min;
                self.register(min);
            }
            _ => {
                self.reg.registered = false;
                self.reg.failures += 1;
                let secs = (30u64 << self.reg.failures.min(4)).min(600);
                self.reg.retry_at = Some(Instant::now() + Duration::from_secs(secs));
                let why = match code {
                    403 => {
                        tr!("registro proibido (403): ramal desativado, IP não permitido ou User-Agent bloqueado", "registration forbidden (403): extension disabled, IP not allowed or User-Agent blocked", "注册被禁止（403）：分机已停用、IP 不被允许或 User-Agent 被屏蔽")
                    }
                    404 => tr!(
                        "ramal não encontrado (404): confira o número e o domínio",
                        "extension not found (404): check the number and the domain",
                        "未找到分机（404）：请检查号码和域"
                    ),
                    _ => {
                        tr!("o PABX recusou o registro", "the PBX refused the registration", "PBX 拒绝了注册")
                    }
                };
                self.publish_account(
                    "failed",
                    &trf!(
                        "{why} — {} · nova tentativa em {secs} s",
                        "{why} — {} · retrying in {secs} s",
                        "{why} — {} · {secs} 秒后重试",
                        m.start_line.trim_start_matches("SIP/2.0 ")
                    ),
                );
            }
        }
    }

    fn publish_account(&self, state: &str, detail: &str) {
        let tls = self.conn.as_ref().and_then(|c| c.tls.as_ref()).map(|t| t.verified);
        let reach =
            crate::phone::Reach { address: self.address.clone(), suggestion: self.suggestion.clone() };
        self.shared.account_state(&self.cfg, state, detail, self.public.map(|p| p.to_string()), tls, reach);
    }

    // ───────────────────────────────────────── envio e transações

    fn trace(&self, dir: &'static str, raw: &str) {
        self.shared.trace(&self.cfg.id, dir, raw);
    }

    fn send(&mut self, raw: &str) {
        self.trace("out", raw);
        let r = match self.conn.as_mut() {
            Some(c) => c.send(raw),
            None => Err(tr!("sem conexão", "no connection", "无连接").into()),
        };
        if let Err(e) = r {
            if self.conn.is_some() {
                self.lost_connection(&trf!("falha ao enviar: {e}", "send failed: {e}", "发送失败：{e}"));
            }
        }
    }

    fn send_tx(&mut self, call_id: String, cseq: u32, req: Request, auth_tries: u32) {
        let raw = req.render();
        self.send(&raw);
        let now = Instant::now();
        self.txs.push(ClientTx {
            call_id,
            cseq,
            method: req.method.clone(),
            req,
            raw,
            next: now + T1,
            interval: T1,
            deadline: now + TX_TIMEOUT,
            provisional: false,
            auth_tries,
        });
    }

    /// Repete a requisição com a resposta ao desafio digest.
    fn retry_auth(&mut self, tx: ClientTx, m: &SipMessage, new_cseq: u32) -> bool {
        let code = m.status_code().unwrap_or(0);
        let (hin, hout) = if code == 401 {
            ("www-authenticate", "Authorization")
        } else {
            ("proxy-authenticate", "Proxy-Authorization")
        };
        let Some(ch) = m.get(hin).and_then(digest::parse) else { return false };
        if tx.auth_tries >= 2 && !ch.stale {
            return false;
        }
        let mut req = tx.req.clone();
        self.nc += 1;
        let ans = digest::answer(
            &ch,
            &req.method,
            &req.uri,
            self.cfg.auth_user(),
            &self.cfg.password,
            self.nc,
            &self.cnonce,
        );
        req.set(hout, ans);
        req.set("Via", self.via());
        req.set("CSeq", format!("{new_cseq} {}", req.method));
        self.send_tx(tx.call_id, new_cseq, req, tx.auth_tries + 1);
        true
    }

    fn take_tx(&mut self, call_id: &str, cseq: u32, method: &str) -> Option<ClientTx> {
        let i = self.txs.iter().position(|t| t.call_id == call_id && t.cseq == cseq && t.method == method)?;
        Some(self.txs.remove(i))
    }

    fn timers(&mut self) {
        self.poll_discovery();
        let now = Instant::now();
        let udp = self.cfg.transport == Transport::Udp;
        // retransmissões e tempo esgotado
        let mut resend = Vec::new();
        let mut expired = Vec::new();
        for (i, t) in self.txs.iter_mut().enumerate() {
            if now >= t.deadline {
                expired.push(i);
            } else if udp && now >= t.next && !(t.method == "INVITE" && t.provisional) {
                resend.push(t.raw.clone());
                t.interval = if t.method == "INVITE" { t.interval * 2 } else { (t.interval * 2).min(T2) };
                t.next = now + t.interval;
            }
        }
        for r in resend {
            if let Some(c) = self.conn.as_mut() {
                let _ = c.send(&r);
            }
        }
        for i in expired.into_iter().rev() {
            let t = self.txs.remove(i);
            self.tx_timeout(t);
        }
        // registro
        if self.conn.is_some() && self.cfg.register && !self.reg.blocked {
            let due =
                self.reg.refresh_at.is_some_and(|t| now >= t) || self.reg.retry_at.is_some_and(|t| now >= t);
            let pending = self.txs.iter().any(|t| t.method == "REGISTER");
            if due && !pending {
                self.reg.refresh_at = None;
                self.reg.retry_at = None;
                self.register(self.cfg.expires.clamp(60, 3600));
            }
        }
        // keep-alive (NAT/conexão)
        if self.conn.is_some()
            && self.last_keepalive.elapsed() > Duration::from_secs(if udp { 25 } else { 30 })
        {
            self.last_keepalive = now;
            if let Some(c) = self.conn.as_mut() {
                let _ = c.send("\r\n\r\n");
            }
        }
        // 200 OK sem ACK
        let mut ok_resend = Vec::new();
        let mut no_ack = Vec::new();
        for c in &mut self.calls {
            if let Some((raw, next, iv, deadline)) = c.ok_retx.as_mut() {
                if now >= *deadline {
                    no_ack.push(c.id.clone());
                } else if udp && now >= *next {
                    ok_resend.push(raw.clone());
                    *iv = (*iv * 2).min(T2);
                    *next = now + *iv;
                }
            }
        }
        for r in ok_resend {
            if let Some(c) = self.conn.as_mut() {
                let _ = c.send(&r);
            }
        }
        for id in no_ack {
            if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                c.ok_retx = None;
            }
            self.bye(
                &id,
                tr!(
                    "o PABX não confirmou o atendimento (sem ACK)",
                    "the PBX did not confirm the answer (no ACK)",
                    "PBX 未确认接听（无 ACK）"
                ),
            );
        }
        // re-INVITE adiado (491), BYE da consulta após transferência assistida
        let retry: Vec<String> = self
            .calls
            .iter()
            .filter(|c| c.reinvite_retry.is_some_and(|t| now >= t))
            .map(|c| c.id.clone())
            .collect();
        for id in retry {
            if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                c.reinvite_retry = None;
            }
            self.reinvite(&id);
        }
        let byes: Vec<String> = self
            .calls
            .iter()
            .filter_map(|c| c.bye_after.as_ref().filter(|(_, t)| now >= *t).map(|(other, _)| other.clone()))
            .collect();
        for other in byes {
            for c in &mut self.calls {
                if c.bye_after.as_ref().is_some_and(|(o, _)| *o == other) {
                    c.bye_after = None;
                }
            }
            if self.calls.iter().any(|c| c.id == other && c.state == CallState::Connected) {
                self.set_result(&other, "transferida");
                self.bye(&other, "transferida");
            }
        }
        self.ended.retain(|(_, _, t)| t.elapsed() < Duration::from_secs(40));
        self.zombies.retain(|(_, _, t)| t.elapsed() < Duration::from_secs(64));
        // chamada recebida tocando há 3 min sem CANCEL (perdido na rede): encerra
        let stale: Vec<String> = self
            .calls
            .iter()
            .filter(|c| c.state == CallState::Incoming && crate::phone::now_ms() - c.started > 180_000)
            .map(|c| c.id.clone())
            .collect();
        for id in stale {
            if let Some(i) = self.idx(&id) {
                if let Some(inv) = self.calls[i].invite_in.clone() {
                    let tag = sm::tag_of(&self.calls[i].local_hdr);
                    let resp = sm::response(&inv, 480, tag.as_deref(), &[], None);
                    self.send(&resp);
                    self.ended.push((self.calls[i].call_id.clone(), resp, Instant::now()));
                }
            }
            self.end(
                &id,
                tr!("ninguém atendeu em 3 minutos", "nobody answered within 3 minutes", "3 分钟内无人接听"),
                "perdida",
            );
        }
        // alteração da conta guardada durante a chamada
        if self.calls.is_empty() {
            if let Some(cfg) = self.pending_reconnect.take() {
                self.reconnect_with(cfg);
            }
        }
    }

    fn tx_timeout(&mut self, t: ClientTx) {
        match t.method.as_str() {
            "REGISTER" => {
                self.reg.registered = false;
                self.reg.failures += 1;
                let secs = (20u64 << self.reg.failures.min(4)).min(300);
                self.reg.retry_at = Some(Instant::now() + Duration::from_secs(secs));
                let at = self.address.clone().unwrap_or_default();
                self.not_reachable();
                self.publish_account(
                    "failed",
                    &trf!(
                        "o PABX não respondeu ao registro em {at} — nova tentativa em {secs} s",
                        "the PBX did not answer the registration at {at} — retrying in {secs} s",
                        "PBX 未响应 {at} 上的注册 — {secs} 秒后重试"
                    ),
                );
                // reconecta resolvendo de novo (pega mudança de IP/porta no DNS/SRV)
                if self.conn.is_some() {
                    self.lost_connection(&trf!(
                        "o PABX não respondeu ao registro em {at}",
                        "the PBX did not answer the registration at {at}",
                        "PBX 未响应 {at} 上的注册"
                    ));
                }
            }
            "INVITE" => {
                if let Some(id) = self.call_by_cid(&t.call_id).map(|c| c.id.clone()) {
                    let initial = self
                        .calls
                        .iter()
                        .find(|c| c.id == id)
                        .is_some_and(|c| c.state != CallState::Connected);
                    if initial {
                        self.end(
                            &id,
                            tr!("sem resposta do PABX", "no answer from the PBX", "PBX 无响应"),
                            "falhou",
                        );
                    } else if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                        c.reinvite_cseq = None;
                    }
                }
            }
            "REFER" => {
                if let Some(id) = self.call_by_cid(&t.call_id).map(|c| c.id.clone()) {
                    self.transfer_failed(
                        &id,
                        tr!(
                            "o PABX não respondeu à transferência",
                            "the PBX did not answer the transfer",
                            "PBX 未响应转接"
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    fn call_by_cid(&self, cid: &str) -> Option<&Call> {
        self.calls.iter().find(|c| c.call_id == cid)
    }

    fn idx(&self, id: &str) -> Option<usize> {
        self.calls.iter().position(|c| c.id == id)
    }

    // ───────────────────────────────────────── mensagens recebidas

    fn incoming(&mut self, m: SipMessage, raw: &str) {
        self.trace("in", raw);
        if m.is_response() {
            self.response(&m);
        } else {
            self.request(&m, raw);
        }
    }

    fn response(&mut self, m: &SipMessage) {
        let (cseq, method) = sm::cseq(m);
        let cid = m.get("call-id").unwrap_or("").to_string();
        let code = m.status_code().unwrap_or(0);
        let tx = if code >= 200 {
            self.take_tx(&cid, cseq, &method)
        } else {
            if let Some(t) =
                self.txs.iter_mut().find(|t| t.call_id == cid && t.cseq == cseq && t.method == method)
            {
                t.provisional = true;
                t.deadline = Instant::now() + Duration::from_secs(300);
            }
            None
        };
        if cid == self.reg.call_id {
            self.on_register(m, tx);
            return;
        }
        let Some(id) = self.call_by_cid(&cid).map(|c| c.id.clone()) else {
            if method == "INVITE" && code >= 200 {
                self.zombie_response(&cid, m);
            }
            return;
        };
        match method.as_str() {
            "INVITE" => self.invite_response(&id, m, cseq, tx),
            "REFER" => self.refer_response(&id, m, tx),
            "BYE" | "CANCEL" => {}
            _ => {
                if let (401 | 407, Some(t)) = (code, tx) {
                    let n = self.next_cseq(&id);
                    let _ = self.retry_auth(t, m, n);
                }
            }
        }
    }

    fn next_cseq(&mut self, id: &str) -> u32 {
        match self.calls.iter_mut().find(|c| c.id == id) {
            Some(c) => {
                c.cseq += 1;
                c.cseq
            }
            None => 1,
        }
    }

    /// ACK para resposta de erro: mesma Via (mesmo branch) do INVITE.
    fn ack_error(&mut self, inv: &Request, m: &SipMessage) {
        let (n, _) = sm::cseq(m);
        let mut ack = Request::new("ACK", &inv.uri);
        for (k, v) in &inv.headers {
            let kl = k.to_ascii_lowercase();
            if kl == "via" || kl == "route" || kl == "from" || kl == "call-id" || kl == "max-forwards" {
                ack.headers.push((k.clone(), v.clone()));
            }
        }
        ack.set("To", m.get("to").unwrap_or(""));
        ack.set("CSeq", format!("{n} ACK"));
        ack.set("User-Agent", USER_AGENT);
        let raw = ack.render();
        self.send(&raw);
    }

    /// Requisição dentro do diálogo.
    fn in_dialog(&self, c: &Call, method: &str, cseq: u32) -> Request {
        let mut r = Request::new(method, &c.remote_target).h("Via", self.via()).h("Max-Forwards", "70");
        for rt in &c.route {
            r = r.h("Route", rt.clone());
        }
        r.h("From", c.local_hdr.clone())
            .h("To", c.remote_hdr.clone())
            .h("Call-ID", c.call_id.clone())
            .h("CSeq", format!("{cseq} {method}"))
            .h("User-Agent", USER_AGENT)
    }

    fn invite_response(&mut self, id: &str, m: &SipMessage, cseq: u32, tx: Option<ClientTx>) {
        let code = m.status_code().unwrap_or(0);
        let Some(i) = self.idx(id) else { return };
        let is_reinvite = self.calls[i].reinvite_cseq == Some(cseq);
        if is_reinvite {
            self.reinvite_response(id, m, code, tx);
            return;
        }
        let to = m.get("to").unwrap_or("").to_string();
        if self.calls[i].name.is_none() {
            let ident = m.get("p-asserted-identity").or(m.get("remote-party-id")).unwrap_or(&to);
            let num = self.calls[i].number.clone();
            self.calls[i].name = sm::display_of(ident).filter(|n| *n != num);
        }
        if code < 200 {
            let c = &mut self.calls[i];
            if c.state == CallState::Ended {
                return;
            }
            if sm::tag_of(&to).is_some() {
                c.remote_hdr = to;
            }
            // cancelamento pedido antes do primeiro 1xx
            if c.hangup_requested && !c.cancel_sent {
                self.cancel(id);
                return;
            }
            let has_sdp = !m.body.trim().is_empty();
            if code == 180 || code == 183 {
                if has_sdp && self.calls[i].media.is_none() {
                    if self.start_media_from_answer(id, &m.body).is_ok() {
                        let c = &mut self.calls[i];
                        c.state = CallState::Early;
                        self.shared.engine.tone(&format!("call:{id}"), None, None);
                    }
                } else if self.calls[i].media.is_none() {
                    self.calls[i].state = CallState::Ringing;
                    self.shared.engine.tone(&format!("call:{id}"), Some(Tone::Ringback), None);
                }
                self.publish(id);
            }
            return;
        }
        if (200..300).contains(&code) {
            // retransmissão do 200: reenvia o ACK
            if self.calls[i].ack_raw.is_some() {
                let a = self.calls[i].ack_raw.clone().unwrap();
                self.send(&a);
                return;
            }
            {
                let c = &mut self.calls[i];
                c.remote_hdr = to;
                if let Some(ct) = m.get("contact") {
                    c.remote_target = sm::uri_of(ct);
                }
                let mut rr = sm::all(m, "record-route");
                rr.reverse();
                c.route = rr;
            }
            let ack = self.in_dialog(&self.calls[i], "ACK", cseq);
            let ack_raw = ack.render();
            self.send(&ack_raw);
            self.calls[i].ack_raw = Some(ack_raw);
            if self.calls[i].hangup_requested || self.calls[i].state == CallState::Ended {
                self.bye(id, "cancelada");
                return;
            }
            let ok = if m.body.trim().is_empty() {
                if self.calls[i].media.is_some() {
                    Ok(())
                } else {
                    Err(tr!("o PABX atendeu sem SDP", "the PBX answered without SDP", "PBX 接听时没有 SDP")
                        .to_string())
                }
            } else {
                self.start_media_from_answer(id, &m.body)
            };
            if let Err(e) = ok {
                self.set_result(id, "falhou");
                self.bye(id, &e);
                return;
            }
            self.connected(id);
            return;
        }
        // 3xx–6xx
        if let Some(inv) = self.calls[i].invite.clone() {
            self.ack_error(&inv, m);
        }
        if let (401 | 407, Some(t)) = (code, tx) {
            let n = self.next_cseq(id);
            if self.retry_auth(t, m, n) {
                // o INVITE mudou: guarda para CANCEL
                if let Some(t) = self.txs.last() {
                    let req = t.req.clone();
                    if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                        c.invite = Some(req);
                    }
                }
                return;
            }
            self.end(
                id,
                tr!(
                    "autenticação recusada (senha do ramal)",
                    "authentication refused (extension password)",
                    "认证被拒绝（分机密码）"
                ),
                "falhou",
            );
            return;
        }
        if (300..400).contains(&code) && !self.calls[i].redirected {
            if let Some(ct) = m.get("contact") {
                let target = sm::uri_of(&sm::split_commas(ct)[0]);
                self.calls[i].redirected = true;
                self.calls[i].cseq += 1;
                let n = self.calls[i].cseq;
                self.send_invite(id, &target, n, None);
                return;
            }
        }
        let c = &self.calls[i];
        let (result, reason) = if c.cancel_sent || code == 487 {
            ("cancelada", "cancelada".to_string())
        } else {
            let r = match code {
                486 | 600 => "ocupado",
                603 => "recusada",
                _ => "falhou",
            };
            let why = m.get("reason").and_then(|r| sm::param(r, "text")).unwrap_or_default();
            let txt = format!(
                "{} ({code}){}",
                sm::call_failure(code),
                if why.is_empty() { String::new() } else { format!(" — {why}") }
            );
            (r, txt)
        };
        if matches!(code, 486 | 600 | 603) {
            self.shared.engine.tone(&format!("call:{id}"), Some(Tone::Busy), Some(Duration::from_secs(3)));
        } else {
            self.shared.engine.tone(&format!("call:{id}"), None, None);
        }
        self.end_keep_tone(id, &reason, result);
    }

    fn connected(&mut self, id: &str) {
        let Some(i) = self.idx(id) else { return };
        let c = &mut self.calls[i];
        c.state = CallState::Connected;
        c.connected.get_or_insert(now_ms());
        c.result = "atendida";
        if let Some(s) = &c.media {
            s.audible.store(!c.local_hold, std::sync::atomic::Ordering::Relaxed);
        }
        let replaces = c.replaces.take();
        let refer_from = c.refer_from.clone();
        self.shared.engine.tone(&format!("call:{id}"), None, None);
        self.publish(id);
        if let Some(r) = replaces {
            self.set_result(&r, "transferida");
            self.bye(&r, tr!("substituída (transferência)", "replaced (transfer)", "已被替换（转接）"));
        }
        if let Some(orig) = refer_from {
            self.notify_refer(&orig, "SIP/2.0 200 OK", true);
        }
    }

    fn reinvite_response(&mut self, id: &str, m: &SipMessage, code: u16, tx: Option<ClientTx>) {
        let Some(i) = self.idx(id) else { return };
        let (cseq, _) = sm::cseq(m);
        if code < 200 {
            return;
        }
        if (200..300).contains(&code) {
            let ack = self.in_dialog(&self.calls[i], "ACK", cseq);
            let raw = ack.render();
            self.send(&raw);
            let c = &mut self.calls[i];
            c.reinvite_cseq = None;
            c.local_hold = c.want_hold;
            if !m.body.trim().is_empty() {
                let _ = self.start_media_from_answer(id, &m.body);
            }
            self.after_hold_change(id);
            return;
        }
        if let Some(t) = &tx {
            let req = t.req.clone();
            self.ack_error(&req, m);
        }
        if let (401 | 407, Some(t)) = (code, tx) {
            let n = self.next_cseq(id);
            if self.retry_auth(t, m, n) {
                if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                    c.reinvite_cseq = Some(n);
                }
                return;
            }
        }
        let c = &mut self.calls[i];
        c.reinvite_cseq = None;
        if code == 491 {
            let mut r = [0u8; 1];
            let _ = getrandom::getrandom(&mut r);
            c.reinvite_retry = Some(Instant::now() + Duration::from_millis(500 + r[0] as u64 * 8));
            return;
        }
        if code == 481 || code == 408 {
            self.end(
                id,
                tr!(
                    "a chamada não existe mais no PABX",
                    "the call no longer exists on the PBX",
                    "该通话在 PBX 上已不存在"
                ),
                "atendida",
            );
            return;
        }
        c.want_hold = c.local_hold;
        if let Some(s) = &c.media {
            s.audible.store(!c.local_hold, std::sync::atomic::Ordering::Relaxed);
        }
        let what = if c.local_hold {
            tr!("retomar", "resume", "恢复")
        } else {
            tr!("colocar em espera", "put on hold", "保持")
        };
        self.shared.notice(
            "warning",
            &trf!(
                "Não foi possível {what} a chamada: {}",
                "Could not {what} the call: {}",
                "无法{what}通话：{}",
                m.start_line.trim_start_matches("SIP/2.0 ")
            ),
        );
        self.publish(id);
    }

    fn after_hold_change(&mut self, id: &str) {
        let Some(i) = self.idx(id) else { return };
        let c = &self.calls[i];
        if let Some(s) = &c.media {
            s.audible.store(!c.local_hold, std::sync::atomic::Ordering::Relaxed);
        }
        // pedido de espera chegou durante o re-INVITE: manda outro
        if c.want_hold != c.local_hold {
            self.reinvite(id);
        }
        self.publish(id);
    }

    fn refer_response(&mut self, id: &str, m: &SipMessage, tx: Option<ClientTx>) {
        let code = m.status_code().unwrap_or(0);
        if code < 200 {
            return;
        }
        if (200..300).contains(&code) {
            if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                c.transfer = Some(trf!(
                    "{} — aceita pelo PABX",
                    "{} — accepted by the PBX",
                    "{} — PBX 已接受",
                    c.transfer.clone().unwrap_or_default()
                ));
            }
            self.publish(id);
            return;
        }
        if let (401 | 407, Some(t)) = (code, tx) {
            let n = self.next_cseq(id);
            if self.retry_auth(t, m, n) {
                return;
            }
        }
        self.transfer_failed(
            id,
            &format!("o PABX recusou ({})", m.start_line.trim_start_matches("SIP/2.0 ")),
        );
    }

    fn transfer_failed(&mut self, id: &str, why: &str) {
        let mut consult = None;
        if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
            c.transfer = None;
            consult = c.bye_after.take().map(|(o, _)| o);
        }
        if let Some(o) = consult {
            if let Some(c) = self.calls.iter_mut().find(|c| c.id == o) {
                c.transfer = None;
            }
            self.publish(&o);
        }
        self.shared.notice(
            "error",
            &trf!(
                "Transferência não concluída: {why}. A chamada continua com você.",
                "Transfer not completed: {why}. The call stays with you.",
                "转接未完成：{why}。通话仍由你保持。"
            ),
        );
        self.publish(id);
    }

    fn request(&mut self, m: &SipMessage, _raw: &str) {
        let method = sm::method(m);
        let cid = m.get("call-id").unwrap_or("").to_string();
        let call = self.call_by_cid(&cid).map(|c| c.id.clone());
        match method.as_str() {
            "ACK" => {
                if let Some(id) = call {
                    self.on_ack(&id, m);
                }
            }
            "INVITE" => match call {
                Some(id) => {
                    let has_to_tag = m.get("to").and_then(sm::tag_of).is_some();
                    if has_to_tag {
                        self.on_reinvite(&id, m);
                    } else if let Some(r) =
                        self.calls.iter().find(|c| c.id == id).and_then(|c| c.last_resp.clone())
                    {
                        self.send(&r); // INVITE retransmitido
                    }
                }
                None => {
                    if let Some((_, r, _)) = self.ended.iter().find(|(c, _, _)| *c == cid) {
                        let r = r.clone();
                        self.send(&r);
                        return;
                    }
                    if m.get("to").and_then(sm::tag_of).is_some() {
                        let r = sm::response(m, 481, None, &[], None);
                        self.send(&r);
                        return;
                    }
                    self.new_incoming(m);
                }
            },
            "BYE" => {
                let r = sm::response(m, if call.is_some() { 200 } else { 481 }, None, &[], None);
                self.send(&r);
                if let Some(id) = call {
                    let transferred = self
                        .calls
                        .iter()
                        .find(|c| c.id == id)
                        .is_some_and(|c| c.transfer.is_some() || c.transferred);
                    if transferred {
                        self.set_result(&id, "transferida");
                    }
                    let why = if transferred {
                        "transferida".to_string()
                    } else {
                        m.get("reason")
                            .and_then(|r| sm::param(r, "text"))
                            .map(|t| {
                                trf!(
                                    "desligada pelo outro lado ({t})",
                                    "hung up by the other side ({t})",
                                    "对方挂断（{t}）"
                                )
                            })
                            .unwrap_or_else(|| {
                                tr!("desligada pelo outro lado", "hung up by the other side", "对方挂断")
                                    .into()
                            })
                    };
                    let result =
                        self.calls.iter().find(|c| c.id == id).map(|c| c.result).unwrap_or("atendida");
                    self.end(&id, &why, result);
                }
            }
            "CANCEL" => {
                let r = sm::response(m, if call.is_some() { 200 } else { 481 }, None, &[], None);
                self.send(&r);
                if let Some(id) = call {
                    let Some(i) = self.idx(&id) else { return };
                    if self.calls[i].state == CallState::Incoming {
                        if let Some(inv) = self.calls[i].invite_in.clone() {
                            let tag = sm::tag_of(&self.calls[i].local_hdr);
                            let resp = sm::response(&inv, 487, tag.as_deref(), &[], None);
                            self.send(&resp);
                            self.calls[i].last_resp = Some(resp);
                        }
                        let answered_elsewhere = m.get("reason").is_some_and(|r| {
                            r.contains("cause=200") || r.to_lowercase().contains("answered")
                        });
                        let (why, res) = if answered_elsewhere {
                            (
                                tr!(
                                    "atendida em outro aparelho",
                                    "answered on another device",
                                    "已在其他设备接听"
                                ),
                                "atendida_outro",
                            )
                        } else {
                            (tr!("o chamador desistiu", "the caller gave up", "来电方已放弃"), "perdida")
                        };
                        self.end(&id, why, res);
                    }
                }
            }
            "OPTIONS" => {
                let r = sm::response(
                    m,
                    200,
                    Some(&tag()),
                    &[
                        ("Allow", ALLOW.into()),
                        ("Accept", "application/sdp".into()),
                        ("Supported", SUPPORTED.into()),
                    ],
                    None,
                );
                self.send(&r);
            }
            "INFO" => {
                let r = sm::response(m, 200, None, &[], None);
                self.send(&r);
                if let (Some(id), Some(k)) = (call, sm_dtmf(m)) {
                    self.shared.dtmf(&id, k);
                }
            }
            "NOTIFY" => {
                let r = sm::response(m, 200, None, &[], None);
                self.send(&r);
                let event = m.get("event").unwrap_or("").to_lowercase();
                if event.starts_with("refer") {
                    if let Some(id) = call {
                        self.on_refer_notify(&id, m);
                    }
                } else if event.starts_with("message-summary") {
                    self.on_mwi(&m.body);
                }
            }
            "REFER" => match call {
                Some(id) => self.on_refer(&id, m),
                None => {
                    let r = sm::response(m, 481, None, &[], None);
                    self.send(&r);
                }
            },
            "UPDATE" => match call {
                Some(id) if !m.body.trim().is_empty() => self.on_reinvite(&id, m),
                Some(_) => {
                    let r = sm::response(m, 200, None, &[("Contact", self.contact())], None);
                    self.send(&r);
                }
                None => {
                    let r = sm::response(m, 481, None, &[], None);
                    self.send(&r);
                }
            },
            "MESSAGE" | "PRACK" => {
                let r = sm::response(m, 200, None, &[], None);
                self.send(&r);
                if method == "MESSAGE" && !m.body.trim().is_empty() {
                    let from = m.get("from").map(sm::uri_of).map(|u| sm::user_of(&u)).unwrap_or_default();
                    self.shared.notice(
                        "info",
                        &trf!(
                            "Mensagem de {from}: {}",
                            "Message from {from}: {}",
                            "来自 {from} 的消息：{}",
                            m.body.trim()
                        ),
                    );
                }
            }
            _ => {
                let r = sm::response(m, 405, None, &[("Allow", ALLOW.into())], None);
                self.send(&r);
            }
        }
    }

    fn on_mwi(&mut self, body: &str) {
        let mut waiting = false;
        let (mut new, mut old) = (0u32, 0u32);
        for l in body.lines() {
            let Some((k, v)) = l.split_once(':') else { continue };
            match k.trim().to_ascii_lowercase().as_str() {
                "messages-waiting" => waiting = v.trim().eq_ignore_ascii_case("yes"),
                "voice-message" => {
                    let nums = v.split_whitespace().next().unwrap_or("");
                    let mut it = nums.split('/');
                    new = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                    old = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                }
                _ => {}
            }
        }
        if waiting && new == 0 {
            new = 1;
        }
        self.shared.mwi(&self.cfg.id, new, old);
    }

    // ───────────────────────────────────────── mídia e SDP

    fn local_sdp(
        &self,
        c: &Call,
        direction: Direction,
        codecs: &[(CodecId, u8)],
        dtmf_pt: Option<u8>,
    ) -> String {
        Local {
            session_id: c.lm.session_id,
            version: c.lm.version,
            ip: self.media_ip(),
            port: c.lm.port,
            direction,
            codecs: codecs.to_vec(),
            dtmf_pt,
            crypto: if c.lm.offer_key { c.lm.key.clone().map(|k| (1, k)) } else { None },
            secure: c.lm.secure,
            rtcp_mux: false,
        }
        .render()
    }

    fn offer_codecs(&self) -> Vec<(CodecId, u8)> {
        self.cfg.codecs().into_iter().map(|c| (c, c.pt())).collect()
    }

    fn new_local_media(&self) -> Result<(Ports, LocalMedia), String> {
        let rng = self.shared.config().rtp_ports;
        let ports = allocate(rng)?;
        let mut sid = [0u8; 4];
        let _ = getrandom::getrandom(&mut sid);
        let lm = LocalMedia {
            session_id: u32::from_le_bytes(sid) as u64,
            version: 1,
            port: ports.port,
            key: (self.cfg.srtp != SrtpMode::Off).then(srtp::new_master_key),
            secure: self.cfg.srtp == SrtpMode::Required,
            offer_key: self.cfg.srtp != SrtpMode::Off,
        };
        Ok((ports, lm))
    }

    /// Lê uma resposta SDP (da nossa oferta) e liga/atualiza a mídia.
    fn start_media_from_answer(&mut self, id: &str, body: &str) -> Result<(), String> {
        let i = self.idx(id).ok_or(tr!("chamada não existe", "call does not exist", "通话不存在"))?;
        let sdp = Sdp::parse(body).ok_or(tr!("SDP inválido", "invalid SDP", "SDP 无效"))?;
        let media = sdp.audio.as_ref().ok_or(tr!(
            "o outro lado não mandou áudio no SDP",
            "the other side didn't send audio in the SDP",
            "对方的 SDP 中没有音频"
        ))?;
        let neg = sdp::negotiate(media, &self.cfg.codecs(), true).ok_or(
            tr!(
                "nenhum codec em comum (G.722/G.711)",
                "no codec in common (G.722/G.711)",
                "没有共同的编解码器（G.722/G.711）"
            )
            .to_string(),
        )?;
        let srtp_on = neg.remote_crypto.is_some() && self.calls[i].lm.key.is_some();
        if self.cfg.srtp == SrtpMode::Required && !srtp_on {
            return Err(tr!(
                "o PABX não aceitou SRTP (a conta exige áudio cifrado)",
                "the PBX did not accept SRTP (the account requires encrypted audio)",
                "PBX 不接受 SRTP（该账户要求加密音频）"
            )
            .into());
        }
        let ours = Direction::answer(media.direction, Direction::SendRecv);
        self.apply_media(id, &sdp, neg, ours, srtp_on)
    }

    fn apply_media(
        &mut self,
        id: &str,
        sdp: &Sdp,
        mut neg: Negotiated,
        ours: Direction,
        srtp_on: bool,
    ) -> Result<(), String> {
        let i = self.idx(id).ok_or(tr!("chamada não existe", "call does not exist", "通话不存在"))?;
        let media = sdp.audio.clone().unwrap_or_default();
        let ip = sdp.media_ip().unwrap_or(IpAddr::from([0, 0, 0, 0]));
        let remote = SocketAddr::new(ip, media.port);
        let remote_rtcp = media.rtcp_port.map(|p| SocketAddr::new(ip, p));
        if !srtp_on {
            neg.remote_crypto = None;
        }
        // c=0.0.0.0 = espera antiga (RFC 2543)
        let ours = if ip.is_unspecified() { Direction::answer(Direction::Inactive, ours) } else { ours };
        let c = &mut self.calls[i];
        // o outro lado não quer receber o nosso áudio: ele nos pôs em espera
        c.remote_hold = !ours.sends();
        if let Some(s) = &c.media {
            s.update(remote, remote_rtcp, neg.clone(), ours);
        } else {
            let ports = c.ports.take().ok_or(tr!(
                "portas RTP já usadas",
                "RTP ports already used",
                "RTP 端口已被占用"
            ))?;
            let s = MediaStream::start(
                ports,
                StartParams {
                    remote,
                    remote_rtcp,
                    neg: neg.clone(),
                    direction: ours,
                    local_key: if srtp_on { c.lm.key.clone() } else { None },
                },
                self.shared.engine.events(),
            )?;
            s.audible.store(!c.local_hold, std::sync::atomic::Ordering::Relaxed);
            s.muted.store(c.muted, std::sync::atomic::Ordering::Relaxed);
            s.conference.store(c.conference, std::sync::atomic::Ordering::Relaxed);
            self.shared.engine.add(Arc::clone(&s));
            self.shared.media_add(&c.id, Arc::clone(&s));
            c.media = Some(s);
        }
        c.neg = Some(neg);
        Ok(())
    }

    // ───────────────────────────────────────── chamadas feitas

    fn send_invite(&mut self, id: &str, target: &str, cseq: u32, extra: Option<Vec<(String, String)>>) {
        let Some(i) = self.idx(id) else { return };
        let codecs = self.offer_codecs();
        let sdp = self.local_sdp(&self.calls[i], Direction::SendRecv, &codecs, Some(101));
        let c = &self.calls[i];
        let mut req = Request::new("INVITE", target)
            .h("Via", self.via())
            .h("Max-Forwards", "70")
            .h("From", c.local_hdr.clone())
            .h("To", format!("<{target}>"))
            .h("Call-ID", c.call_id.clone())
            .h("CSeq", format!("{cseq} INVITE"))
            .h("User-Agent", USER_AGENT)
            .h("Contact", self.contact())
            .h("Allow", ALLOW)
            .h("Supported", SUPPORTED);
        if let Some(prev) = &c.invite {
            for (k, v) in &prev.headers {
                if k.eq_ignore_ascii_case("Replaces") || k.eq_ignore_ascii_case("Referred-By") {
                    req = req.h(k, v.clone());
                }
            }
        }
        for (k, v) in extra.unwrap_or_default() {
            req = req.h(&k, v);
        }
        req = req.h("Content-Type", "application/sdp");
        req.body = sdp;
        let cid = c.call_id.clone();
        self.calls[i].invite = Some(req.clone());
        self.calls[i].remote_hdr = format!("<{target}>");
        self.calls[i].remote_target = target.to_string();
        self.send_tx(cid, cseq, req, 0);
    }

    fn target_uri(&self, target: &str) -> String {
        let t = target.trim();
        if t.starts_with("sip:") || t.starts_with("sips:") {
            return t.to_string();
        }
        if t.contains('@') {
            return format!("sip:{t}");
        }
        // número digitado: tira espaços, traços e parênteses
        let num: String = t.chars().filter(|c| !matches!(c, ' ' | '-' | '(' | ')' | '.')).collect();
        format!("sip:{num}@{}", self.domain)
    }

    fn new_call(&mut self, id: &str, outgoing: bool) -> Result<Call, String> {
        let (ports, lm) = self.new_local_media()?;
        Ok(Call {
            id: id.to_string(),
            call_id: format!("{}@{}", rand_token(20), self.media_ip()),
            outgoing,
            local_hdr: String::new(),
            remote_hdr: String::new(),
            remote_target: String::new(),
            route: Vec::new(),
            cseq: 1,
            state: if outgoing { CallState::Dialing } else { CallState::Incoming },
            number: String::new(),
            name: None,
            started: now_ms(),
            connected: None,
            invite: None,
            invite_in: None,
            last_resp: None,
            ok_retx: None,
            awaiting_ack_sdp: false,
            ack_raw: None,
            ports: Some(ports),
            lm,
            media: None,
            neg: None,
            remote_offer: None,
            local_hold: false,
            want_hold: false,
            remote_hold: false,
            muted: false,
            conference: false,
            reinvite_cseq: None,
            reinvite_retry: None,
            cancel_sent: false,
            hangup_requested: false,
            redirected: false,
            transfer: None,
            transferred: false,
            refer_from: None,
            replaces: None,
            bye_after: None,
            reason: None,
            result: if outgoing { "nao_atendida" } else { "perdida" },
        })
    }

    fn dial(&mut self, id: &str, target: &str, extra: Vec<(String, String)>, refer_from: Option<String>) {
        if self.conn.is_none() {
            self.shared.call_failed(
                &self.cfg,
                id,
                target,
                tr!(
                    "sem conexão com o PABX desta conta",
                    "no connection to this account's PBX",
                    "未连接到此账户的 PBX"
                ),
            );
            return;
        }
        let uri = self.target_uri(target);
        let mut c = match self.new_call(id, true) {
            Ok(c) => c,
            Err(e) => {
                self.shared.call_failed(&self.cfg, id, target, &e);
                return;
            }
        };
        c.local_hdr = self.local_from(&tag());
        c.number = sm::user_of(&uri);
        c.refer_from = refer_from;
        self.calls.push(c);
        self.publish(id);
        self.send_invite(id, &uri, 1, Some(extra));
    }

    fn cancel(&mut self, id: &str) {
        let Some(i) = self.idx(id) else { return };
        let Some(inv) = self.calls[i].invite.clone() else { return };
        let (n, _) = inv
            .get("CSeq")
            .map(|c| {
                let mut it = c.split_whitespace();
                (it.next().and_then(|x| x.parse::<u32>().ok()).unwrap_or(1), ())
            })
            .unwrap_or((1, ()));
        let mut r = Request::new("CANCEL", &inv.uri);
        for (k, v) in &inv.headers {
            let kl = k.to_ascii_lowercase();
            if matches!(kl.as_str(), "via" | "route" | "from" | "to" | "call-id" | "max-forwards") {
                r.headers.push((k.clone(), v.clone()));
            }
        }
        r.set("CSeq", format!("{n} CANCEL"));
        r.set("User-Agent", USER_AGENT);
        self.calls[i].cancel_sent = true;
        let cid = self.calls[i].call_id.clone();
        self.send_tx(cid, n, r, 0);
    }

    // ───────────────────────────────────────── chamadas recebidas

    fn new_incoming(&mut self, m: &SipMessage) {
        let id = self.shared.next_call_id();
        let from = m.get("from").unwrap_or("").to_string();
        let pai = m.get("p-asserted-identity").map(str::to_string);
        let ident = pai.clone().unwrap_or_else(|| from.clone());
        let number = sm::user_of(&sm::uri_of(&ident));
        let name = sm::display_of(&ident).or_else(|| sm::display_of(&from)).filter(|n| *n != number);
        let busy = self.shared.has_active_calls();
        let cfgp = self.shared.config();
        let reject = |w: &mut Worker, code: u16, why: &str, result: &'static str| {
            let resp = sm::response(m, code, Some(&tag()), &[], None);
            w.send(&resp);
            w.ended.push((m.get("call-id").unwrap_or("").to_string(), resp, Instant::now()));
            w.shared.history_missed(&w.cfg, &number, name.clone(), why, result);
        };
        if self.cfg.dnd {
            reject(
                self,
                486,
                tr!("recusada: não perturbe", "declined: do not disturb", "已拒接：免打扰"),
                "recusada",
            );
            return;
        }
        if busy && !cfgp.call_waiting {
            reject(
                self,
                486,
                tr!(
                    "recusada: em outra chamada (chamada em espera desligada)",
                    "declined: on another call (call waiting off)",
                    "已拒接：正在通话中（呼叫等待已关闭）"
                ),
                "recusada",
            );
            return;
        }
        let offer = if m.body.trim().is_empty() { None } else { Sdp::parse(&m.body) };
        if let Some(o) = &offer {
            let ok = o.audio.as_ref().and_then(|a| sdp::negotiate(a, &self.cfg.codecs(), false));
            let secure_needed = self.cfg.srtp == SrtpMode::Required
                && o.audio.as_ref().is_none_or(|a| a.crypto.iter().all(|c| c.suite != srtp::SUITE));
            if ok.is_none() || secure_needed {
                let resp = sm::response(m, 488, Some(&tag()), &[], None);
                self.send(&resp);
                let why = if secure_needed {
                    tr!(
                        "recusada: chamada sem SRTP",
                        "declined: call without SRTP",
                        "已拒接：通话未使用 SRTP"
                    )
                } else {
                    tr!(
                        "recusada: nenhum codec em comum",
                        "declined: no codec in common",
                        "已拒接：没有共同的编解码器"
                    )
                };
                self.shared.history_missed(&self.cfg, &number, name, why, "falhou");
                return;
            }
        }
        let mut c = match self.new_call(&id, false) {
            Ok(c) => c,
            Err(e) => {
                reject(self, 500, &e, "falhou");
                return;
            }
        };
        c.call_id = m.get("call-id").unwrap_or("").to_string();
        let our_tag = tag();
        let to = m.get("to").unwrap_or("").to_string();
        c.local_hdr = format!("{to};tag={our_tag}");
        c.remote_hdr = from;
        c.remote_target = m.get("contact").map(sm::uri_of).unwrap_or_else(|| sm::uri_of(&c.remote_hdr));
        c.route = sm::all(m, "record-route");
        c.number = number;
        c.name = name;
        c.cseq = 0;
        c.invite_in = Some(m.clone());
        c.remote_offer = offer;
        // SRTP: responde com chave se a oferta tiver
        if let Some(a) = c.remote_offer.as_ref().and_then(|o| o.audio.as_ref()) {
            let has = a.crypto.iter().any(|x| x.suite == srtp::SUITE);
            c.lm.secure = a.secure();
            c.lm.offer_key = has;
            if has && c.lm.key.is_none() {
                c.lm.key = Some(srtp::new_master_key());
            }
            if !has {
                c.lm.key = None;
            }
        }
        // Replaces: atendimento automático substituindo outra chamada
        if let Some(rep) = m.get("replaces").and_then(sm::parse_replaces) {
            let target = self
                .calls
                .iter()
                .find(|x| {
                    x.call_id == rep.0
                        && sm::tag_of(&x.local_hdr).as_deref() == Some(&rep.1)
                        && sm::tag_of(&x.remote_hdr).as_deref() == Some(&rep.2)
                })
                .map(|x| x.id.clone());
            match target {
                Some(t) => c.replaces = Some(t),
                None => {
                    let resp = sm::response(m, 481, Some(&our_tag), &[], None);
                    self.send(&resp);
                    return;
                }
            }
        }
        let auto = c.replaces.is_some() || self.cfg.auto_answer || intercom(m);
        self.calls.push(c);
        let trying = sm::response(m, 100, None, &[], None);
        self.send(&trying);
        if auto {
            self.answer(&id);
            return;
        }
        let ring = sm::response(m, 180, Some(&our_tag), &[("Contact", self.contact())], None);
        self.send(&ring);
        if let Some(i) = self.idx(&id) {
            self.calls[i].last_resp = Some(ring);
        }
        self.publish(&id);
    }

    fn answer(&mut self, id: &str) {
        let Some(i) = self.idx(id) else { return };
        if self.calls[i].state != CallState::Incoming {
            return;
        }
        let Some(inv) = self.calls[i].invite_in.clone() else { return };
        let our_tag = sm::tag_of(&self.calls[i].local_hdr).unwrap_or_default();
        let body = match self.calls[i].remote_offer.clone() {
            Some(offer) => {
                let a = offer.audio.clone().unwrap_or_default();
                let Some(neg) = sdp::negotiate(&a, &self.cfg.codecs(), false) else { return };
                let ours = Direction::answer(a.direction, Direction::SendRecv);
                let srtp_on = self.calls[i].lm.key.is_some() && neg.remote_crypto.is_some();
                let codecs = vec![(neg.codec, neg.pt)];
                let dtmf = neg.dtmf_pt;
                if let Err(e) = self.apply_media(id, &offer, neg, ours, srtp_on) {
                    let resp = sm::response(&inv, 500, Some(&our_tag), &[], None);
                    self.send(&resp);
                    self.end(id, &e, "falhou");
                    return;
                }
                let Some(i) = self.idx(id) else { return };
                self.local_sdp(&self.calls[i], ours, &codecs, dtmf)
            }
            None => {
                // oferta tardia: oferecemos no 200 e a resposta vem no ACK
                self.calls[i].awaiting_ack_sdp = true;
                let codecs = self.offer_codecs();
                self.local_sdp(&self.calls[i], Direction::SendRecv, &codecs, Some(101))
            }
        };
        let resp = sm::response(
            &inv,
            200,
            Some(&our_tag),
            &[("Contact", self.contact()), ("Allow", ALLOW.into()), ("Supported", SUPPORTED.into())],
            Some(("application/sdp", &body)),
        );
        self.send(&resp);
        let Some(i) = self.idx(id) else { return };
        let now = Instant::now();
        self.calls[i].ok_retx = Some((resp.clone(), now + T1, T1, now + TX_TIMEOUT));
        self.calls[i].last_resp = Some(resp);
        self.calls[i].cseq = 1;
        self.connected(id);
    }

    fn on_ack(&mut self, id: &str, m: &SipMessage) {
        let Some(i) = self.idx(id) else { return };
        self.calls[i].ok_retx = None;
        if self.calls[i].awaiting_ack_sdp && !m.body.trim().is_empty() {
            self.calls[i].awaiting_ack_sdp = false;
            if let Err(e) = self.start_media_from_answer(id, &m.body) {
                self.set_result(id, "falhou");
                self.bye(id, &e);
            }
        }
    }

    /// re-INVITE / UPDATE com oferta: espera do outro lado, troca de codec ou de endereço.
    fn on_reinvite(&mut self, id: &str, m: &SipMessage) {
        let Some(i) = self.idx(id) else { return };
        let (n, method) = sm::cseq(m);
        if method == "INVITE" && self.calls[i].reinvite_cseq.is_some() {
            let r = sm::response(m, 491, None, &[], None);
            self.send(&r);
            return;
        }
        let c = &mut self.calls[i];
        if let Some(t) = m.get("contact") {
            c.remote_target = sm::uri_of(t);
        }
        let _ = n;
        let desired = if c.local_hold { Direction::SendOnly } else { Direction::SendRecv };
        let offer = if m.body.trim().is_empty() { None } else { Sdp::parse(&m.body) };
        let body = match offer {
            Some(o) => {
                let a = o.audio.clone().unwrap_or_default();
                let Some(neg) = sdp::negotiate(&a, &self.cfg.codecs(), false) else {
                    let r = sm::response(m, 488, None, &[], None);
                    self.send(&r);
                    return;
                };
                let ours = Direction::answer(a.direction, desired);
                let srtp_on = self.calls[i].lm.key.is_some() && neg.remote_crypto.is_some();
                let codecs = vec![(neg.codec, neg.pt)];
                let dtmf = neg.dtmf_pt;
                let _ = self.apply_media(id, &o, neg, ours, srtp_on);
                let Some(i) = self.idx(id) else { return };
                self.calls[i].lm.version += 1;
                self.local_sdp(&self.calls[i], ours, &codecs, dtmf)
            }
            None => {
                let c = &mut self.calls[i];
                c.lm.version += 1;
                c.awaiting_ack_sdp = true;
                let codecs = self.offer_codecs();
                self.local_sdp(&self.calls[i], desired, &codecs, Some(101))
            }
        };
        let resp = sm::response(
            m,
            200,
            None,
            &[("Contact", self.contact()), ("Allow", ALLOW.into()), ("Supported", SUPPORTED.into())],
            Some(("application/sdp", &body)),
        );
        self.send(&resp);
        if method == "INVITE" {
            let now = Instant::now();
            if let Some(i) = self.idx(id) {
                self.calls[i].ok_retx = Some((resp, now + T1, T1, now + TX_TIMEOUT));
            }
        }
        self.publish(id);
    }

    // ───────────────────────────────────────── espera, DTMF, desligar

    fn reinvite(&mut self, id: &str) {
        let Some(i) = self.idx(id) else { return };
        if self.calls[i].state != CallState::Connected || self.calls[i].reinvite_cseq.is_some() {
            return;
        }
        let Some(neg) = self.calls[i].neg.clone() else { return };
        let dir = if self.calls[i].want_hold { Direction::SendOnly } else { Direction::SendRecv };
        self.calls[i].lm.version += 1;
        let mut codecs = vec![(neg.codec, neg.pt)];
        for c in self.offer_codecs() {
            if c.0 != neg.codec {
                codecs.push(c);
            }
        }
        let body = self.local_sdp(&self.calls[i], dir, &codecs, neg.dtmf_pt.or(Some(101)));
        self.calls[i].cseq += 1;
        let n = self.calls[i].cseq;
        let mut req = self
            .in_dialog(&self.calls[i], "INVITE", n)
            .h("Contact", self.contact())
            .h("Allow", ALLOW)
            .h("Supported", SUPPORTED)
            .h("Content-Type", "application/sdp");
        req.body = body;
        self.calls[i].reinvite_cseq = Some(n);
        let cid = self.calls[i].call_id.clone();
        self.send_tx(cid, n, req, 0);
    }

    fn hold(&mut self, id: &str, on: bool) {
        let Some(i) = self.idx(id) else { return };
        let c = &mut self.calls[i];
        if c.state != CallState::Connected || c.want_hold == on {
            return;
        }
        c.want_hold = on;
        if on {
            // corta o microfone na hora, antes da confirmação do PABX
            if let Some(s) = &c.media {
                s.audible.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            c.conference = false;
            if let Some(s) = &c.media {
                s.conference.store(false, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if c.reinvite_cseq.is_none() {
            self.reinvite(id);
        }
        self.publish(id);
    }

    fn dtmf(&mut self, id: &str, keys: &str) {
        let Some(i) = self.idx(id) else { return };
        for k in keys.chars() {
            if crate::dtmf::freqs(k).is_some() {
                self.shared.engine.tone("dtmf", Some(Tone::Dtmf(k)), Some(Duration::from_millis(120)));
            }
        }
        let c = &self.calls[i];
        if c.state != CallState::Connected && c.state != CallState::Early {
            return;
        }
        let rfc_ok = self.cfg.dtmf != DtmfMode::Info && c.media.as_ref().is_some_and(|s| s.send_dtmf(keys));
        if rfc_ok {
            return;
        }
        for k in keys.chars().filter(|k| crate::dtmf::event_code(*k).is_some()) {
            self.calls[i].cseq += 1;
            let n = self.calls[i].cseq;
            let mut req =
                self.in_dialog(&self.calls[i], "INFO", n).h("Content-Type", "application/dtmf-relay");
            req.body = crate::dtmf::info_body(k, 160);
            let cid = self.calls[i].call_id.clone();
            self.send_tx(cid, n, req, 0);
        }
    }

    fn bye(&mut self, id: &str, reason: &str) {
        let Some(i) = self.idx(id) else { return };
        if !self.calls[i].remote_target.is_empty() && self.conn.is_some() {
            self.calls[i].cseq += 1;
            let n = self.calls[i].cseq;
            let req = self.in_dialog(&self.calls[i], "BYE", n);
            let cid = self.calls[i].call_id.clone();
            self.send_tx(cid, n, req, 0);
        }
        let result = self.calls[i].result;
        self.end(id, reason, result);
    }

    fn hangup(&mut self, id: &str) {
        let Some(i) = self.idx(id) else { return };
        match self.calls[i].state {
            CallState::Dialing | CallState::Ringing | CallState::Early => {
                self.calls[i].hangup_requested = true;
                self.calls[i].result = "cancelada";
                let provisional = self
                    .txs
                    .iter()
                    .any(|t| t.call_id == self.calls[i].call_id && t.method == "INVITE" && t.provisional);
                // sem 1xx ainda o CANCEL pode chegar antes do INVITE; o PABX responde 481 e o
                // INVITE segue — o 200 que vier depois é desligado pelo zombie_response
                let _ = provisional;
                self.cancel(id);
                let t = format!("call:{id}");
                self.shared.engine.tone(&t, None, None);
                self.end(id, tr!("cancelada por você", "cancelled by you", "已由你取消"), "cancelada");
            }
            CallState::Incoming => self.reject(id, 486),
            CallState::Connected => self.bye(id, tr!("desligada por você", "hung up by you", "已由你挂断")),
            CallState::Ended => {}
        }
    }

    fn reject(&mut self, id: &str, code: u16) {
        let Some(i) = self.idx(id) else { return };
        if self.calls[i].state != CallState::Incoming {
            return;
        }
        if let Some(inv) = self.calls[i].invite_in.clone() {
            let tag = sm::tag_of(&self.calls[i].local_hdr);
            let resp = sm::response(&inv, code, tag.as_deref(), &[], None);
            self.send(&resp);
            self.ended.push((self.calls[i].call_id.clone(), resp, Instant::now()));
        }
        self.end(id, tr!("recusada por você", "declined by you", "已由你拒接"), "recusada");
    }

    fn set_result(&mut self, id: &str, r: &'static str) {
        if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
            c.result = r;
        }
    }

    fn end(&mut self, id: &str, reason: &str, result: &'static str) {
        self.shared.engine.tone(&format!("call:{id}"), None, None);
        self.end_keep_tone(id, reason, result);
    }

    /// Resposta final a um INVITE de chamada que já encerramos (cancelada antes de atender).
    fn zombie_response(&mut self, cid: &str, m: &SipMessage) {
        let Some(inv) = self.zombies.iter().find(|z| z.0 == cid).map(|z| z.1.clone()) else { return };
        let code = m.status_code().unwrap_or(0);
        if code >= 300 {
            self.ack_error(&inv, m);
            return;
        }
        // atendeu no mesmo instante do cancelamento: confirma e desliga na hora
        let (n, _) = sm::cseq(m);
        let target = m.get("contact").map(sm::uri_of).unwrap_or_else(|| inv.uri.clone());
        let mut rr = sm::all(m, "record-route");
        rr.reverse();
        let from = inv.get("From").unwrap_or("").to_string();
        let to = m.get("to").unwrap_or("").to_string();
        for (method, seq) in [("ACK", n), ("BYE", n + 1)] {
            let mut r = Request::new(method, &target).h("Via", self.via()).h("Max-Forwards", "70");
            for x in &rr {
                r = r.h("Route", x.clone());
            }
            let r = r
                .h("From", from.clone())
                .h("To", to.clone())
                .h("Call-ID", cid.to_string())
                .h("CSeq", format!("{seq} {method}"))
                .h("User-Agent", USER_AGENT);
            let raw = r.render();
            self.send(&raw);
        }
        self.zombies.retain(|z| z.0 != cid);
    }

    fn end_keep_tone(&mut self, id: &str, reason: &str, result: &'static str) {
        let Some(i) = self.idx(id) else { return };
        let mut c = self.calls.remove(i);
        if c.outgoing && c.connected.is_none() {
            if let Some(inv) = c.invite.clone() {
                self.zombies.push((c.call_id.clone(), inv, Instant::now()));
            }
        }
        if let Some(r) = c.last_resp.clone() {
            if !c.outgoing {
                self.ended.push((c.call_id.clone(), r, Instant::now()));
            }
        }
        c.state = CallState::Ended;
        c.reason = Some(reason.to_string());
        c.result = result;
        let mos = c.media.as_ref().and_then(|s| s.mos_avg());
        if let Some(s) = c.media.take() {
            self.shared.engine.remove(s.id);
        }
        self.shared.media_remove(&c.id);
        self.txs.retain(|t| t.call_id != c.call_id || t.method == "BYE" || t.method == "CANCEL");
        let view = self.view(&c);
        self.shared.call_ended(view, mos);
        // quem nos transferiu espera o resultado
        if let Some(orig) = c.refer_from.clone() {
            if c.connected.is_none() {
                self.notify_refer(&orig, &format!("SIP/2.0 503 {}", reason.replace(['\r', '\n'], " ")), true);
            }
        }
    }

    // ───────────────────────────────────────── transferência

    fn transfer(&mut self, id: &str, target: &str) {
        let Some(i) = self.idx(id) else { return };
        if self.calls[i].state != CallState::Connected {
            self.shared.notice(
                "warning",
                tr!(
                    "Só dá para transferir uma chamada atendida.",
                    "Only an answered call can be transferred.",
                    "只能转接已接通的通话。"
                ),
            );
            return;
        }
        let uri = self.target_uri(target);
        self.calls[i].transfer =
            Some(trf!("Transferindo para {}", "Transferring to {}", "正在转接至 {}", sm::user_of(&uri)));
        self.send_refer(id, &format!("<{uri}>"));
    }

    fn attended(&mut self, id: &str, with: &str) {
        let (Some(a), Some(b)) = (self.idx(id), self.idx(with)) else {
            self.shared.notice(
                "warning",
                tr!(
                    "Transferência assistida: as duas chamadas precisam estar na mesma conta.",
                    "Attended transfer: both calls must be on the same account.",
                    "协商转接：两路通话必须属于同一账户。"
                ),
            );
            return;
        };
        let cb = &self.calls[b];
        if cb.state != CallState::Connected || self.calls[a].state != CallState::Connected {
            self.shared.notice(
                "warning",
                tr!(
                    "Transferência assistida: as duas chamadas precisam estar atendidas.",
                    "Attended transfer: both calls must be answered.",
                    "协商转接：两路通话都必须已接通。"
                ),
            );
            return;
        }
        let rep = sm::replaces_param(
            &cb.call_id,
            &sm::tag_of(&cb.remote_hdr).unwrap_or_default(),
            &sm::tag_of(&cb.local_hdr).unwrap_or_default(),
        );
        let uri = sm::uri_of(&cb.remote_hdr);
        let uri = uri.split(';').next().unwrap_or(&uri).to_string();
        let who = cb.name.clone().unwrap_or_else(|| cb.number.clone());
        let with_id = cb.id.clone();
        let from_who = self.calls[a].name.clone().unwrap_or_else(|| self.calls[a].number.clone());
        self.calls[b].transfer = Some(trf!(
            "Recebendo {from_who} (transferência)",
            "Receiving {from_who} (transfer)",
            "正在接收 {from_who}（转接）"
        ));
        self.calls[a].transfer =
            Some(trf!("Transferindo para {who}", "Transferring to {who}", "正在转接至 {who}"));
        self.calls[a].bye_after = Some((with_id.clone(), Instant::now() + Duration::from_secs(6)));
        self.send_refer(id, &format!("<{uri}?Replaces={rep}>"));
        self.publish(&with_id);
    }

    fn send_refer(&mut self, id: &str, refer_to: &str) {
        let Some(i) = self.idx(id) else { return };
        self.calls[i].cseq += 1;
        let n = self.calls[i].cseq;
        let req = self
            .in_dialog(&self.calls[i], "REFER", n)
            .h("Contact", self.contact())
            .h("Refer-To", refer_to.to_string())
            .h("Referred-By", format!("<{}>", self.aor()));
        let cid = self.calls[i].call_id.clone();
        self.send_tx(cid, n, req, 0);
        self.publish(id);
    }

    fn on_refer_notify(&mut self, id: &str, m: &SipMessage) {
        let frag = m.body.lines().next().unwrap_or("").trim().to_string();
        let code: u16 = frag.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        if code < 200 {
            return;
        }
        if (200..300).contains(&code) {
            if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                c.transferred = true;
            }
            self.set_result(id, "transferida");
            if self.calls.iter().any(|c| c.id == id) {
                self.bye(id, "transferida");
            }
        } else {
            self.transfer_failed(
                id,
                &trf!(
                    "o destino não atendeu ({})",
                    "the target didn't answer ({})",
                    "目标未接听（{}）",
                    frag.trim_start_matches("SIP/2.0 ")
                ),
            );
        }
    }

    /// Fomos transferidos: liga para o destino e informa o andamento a quem transferiu.
    fn on_refer(&mut self, id: &str, m: &SipMessage) {
        let Some(rt) = m.get("refer-to").map(str::to_string) else {
            let r = sm::response(m, 400, None, &[], None);
            self.send(&r);
            return;
        };
        let r = sm::response(m, 202, None, &[("Contact", self.contact())], None);
        self.send(&r);
        self.notify_refer(id, "SIP/2.0 100 Trying", false);
        let (uri, replaces) = sm::parse_refer_to(&rt);
        let mut extra = Vec::new();
        if let Some(rep) = replaces {
            extra.push(("Replaces".to_string(), rep));
        }
        if let Some(rb) = m.get("referred-by") {
            extra.push(("Referred-By".to_string(), rb.to_string()));
        }
        let new_id = self.shared.next_call_id();
        self.shared.notice(
            "info",
            &trf!(
                "Você foi transferido para {}",
                "You were transferred to {}",
                "你已被转接至 {}",
                sm::user_of(&uri)
            ),
        );
        // a chamada original fica em espera até o destino atender
        self.hold(id, true);
        self.dial(&new_id, &uri, extra, Some(id.to_string()));
        self.shared.focus(&new_id);
    }

    fn notify_refer(&mut self, id: &str, frag: &str, terminated: bool) {
        let Some(i) = self.idx(id) else { return };
        self.calls[i].cseq += 1;
        let n = self.calls[i].cseq;
        let mut req = self
            .in_dialog(&self.calls[i], "NOTIFY", n)
            .h("Contact", self.contact())
            .h("Event", "refer")
            .h(
                "Subscription-State",
                if terminated { "terminated;reason=noresource" } else { "active;expires=60" },
            )
            .h("Content-Type", "message/sipfrag;version=2.0");
        req.body = format!("{frag}\r\n");
        let cid = self.calls[i].call_id.clone();
        self.send_tx(cid, n, req, 0);
    }

    // ───────────────────────────────────────── comandos

    fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Dial { call, target } => self.dial(&call, &target, Vec::new(), None),
            Cmd::Answer(id) => self.answer(&id),
            Cmd::Reject(id, code) => self.reject(&id, code),
            Cmd::Hangup(id) => self.hangup(&id),
            Cmd::Hold(id, on) => self.hold(&id, on),
            Cmd::Mute(id, on) => {
                if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                    c.muted = on;
                    if let Some(s) = &c.media {
                        s.muted.store(on, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                self.publish(&id);
            }
            Cmd::Dtmf(id, keys) => self.dtmf(&id, &keys),
            Cmd::Transfer { call, target } => self.transfer(&call, &target),
            Cmd::Attended { call, with } => self.attended(&call, &with),
            Cmd::Conference(id, on) => {
                if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
                    c.conference = on;
                    if let Some(s) = &c.media {
                        s.conference.store(on, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                if on {
                    self.hold(&id, false);
                }
                self.publish(&id);
            }
            Cmd::Reregister => {
                self.reg.blocked = false;
                self.reg.failures = 0;
                if self.conn.is_none() {
                    self.connect_at = Instant::now();
                    self.connect_fails = 0;
                } else if self.cfg.register {
                    self.register(self.cfg.expires.clamp(60, 3600));
                }
            }
            Cmd::Update(cfg) => {
                let reconnect = cfg.server != self.cfg.server
                    || cfg.port != self.cfg.port
                    || cfg.transport != self.cfg.transport
                    || cfg.user != self.cfg.user
                    || cfg.auth_user != self.cfg.auth_user
                    || cfg.password != self.cfg.password
                    || cfg.domain != self.cfg.domain
                    || cfg.register != self.cfg.register;
                if reconnect && self.calls.is_empty() {
                    self.reconnect_with(cfg);
                } else if reconnect {
                    // não derruba a chamada em andamento: aplica quando ela acabar
                    self.pending_reconnect = Some(cfg);
                } else {
                    self.cfg = *cfg;
                }
                self.publish_account_current();
            }
            Cmd::Shutdown => {}
        }
    }

    fn reconnect_with(&mut self, cfg: Box<AccountConfig>) {
        if self.reg.registered {
            self.register(0);
        }
        self.cfg = *cfg;
        self.conn = None;
        self.public = None;
        self.address = None;
        self.suggestion = None;
        self.unreachable = 0;
        self.discovery = None;
        self.reg =
            Reg { call_id: format!("{}@comunic", rand_token(20)), from_tag: tag(), ..Default::default() };
        self.connect_at = Instant::now();
        self.connect_fails = 0;
        self.publish_account_current();
    }

    fn publish_account_current(&self) {
        let (s, d) = if self.reg.registered {
            (
                "registered",
                trf!(
                    "Registrado em {} ({})",
                    "Registered on {} ({})",
                    "已注册到 {}（{}）",
                    self.server_host,
                    self.address.clone().unwrap_or_else(|| self.cfg.transport.name().into())
                ),
            )
        } else if self.conn.is_none() {
            ("connecting", tr!("Conectando ao PABX…", "Connecting to the PBX…", "正在连接 PBX…").to_string())
        } else if !self.cfg.register {
            (
                "no_register",
                tr!(
                    "Sem registro: só faz chamadas",
                    "Not registered: outgoing calls only",
                    "未注册：仅可拨出"
                )
                .to_string(),
            )
        } else {
            ("registering", tr!("Registrando…", "Registering…", "注册中…").to_string())
        };
        self.publish_account(s, &d);
    }

    fn shutdown(&mut self) {
        let ids: Vec<String> = self.calls.iter().map(|c| c.id.clone()).collect();
        for id in ids {
            self.hangup(&id);
        }
        if self.reg.registered {
            self.register(0);
            let until = Instant::now() + Duration::from_millis(800);
            while Instant::now() < until {
                let Some(c) = self.conn.as_mut() else { break };
                match c.recv(until) {
                    Some((m, _))
                        if m.is_response()
                            && sm::cseq(&m).1 == "REGISTER"
                            && m.status_code().unwrap_or(0) >= 200 =>
                    {
                        break
                    }
                    Some(_) => {}
                    None => break,
                }
            }
        }
        self.shared.account_removed(&self.cfg.id);
    }

    // ───────────────────────────────────────── visão para a interface

    fn view(&self, c: &Call) -> CallView {
        CallView {
            id: c.id.clone(),
            account: self.cfg.id.clone(),
            account_label: self.cfg.title(),
            outgoing: c.outgoing,
            number: c.number.clone(),
            name: c.name.clone(),
            uri: sm::uri_of(&c.remote_hdr),
            state: c.state,
            held: c.want_hold,
            remote_held: c.remote_hold,
            muted: c.muted,
            conference: c.conference,
            codec: c.neg.as_ref().map(|n| n.codec.label().to_string()),
            srtp: c.media.as_ref().is_some_and(|_| c.neg.as_ref().is_some_and(|n| n.remote_crypto.is_some())),
            tls: self.cfg.transport == Transport::Tls,
            started: c.started,
            connected: c.connected,
            reason: c.reason.clone(),
            result: c.result.to_string(),
            transfer: c.transfer.clone(),
            voicemail: self.cfg.voicemail.clone(),
        }
    }

    fn publish(&self, id: &str) {
        if let Some(c) = self.calls.iter().find(|c| c.id == id) {
            self.shared.call_update(self.view(c));
        }
    }
}

/// Chamada de interfone/paging (atendimento automático pedido pelo PABX).
fn intercom(m: &SipMessage) -> bool {
    let ai = m.get("alert-info").unwrap_or("").to_lowercase();
    let ci = m.get("call-info").unwrap_or("").to_lowercase();
    ai.contains("auto answer")
        || ai.contains("autoanswer")
        || ai.contains("intercom")
        || ci.contains("answer-after=0")
}

fn sm_dtmf(m: &SipMessage) -> Option<char> {
    crate::dtmf::parse_info(m.get("content-type").unwrap_or(""), &m.body)
}
