//! Teste de registro: faz o REGISTER como um telefone, explica a resposta em português e mostra a
//! troca de mensagens. Por padrão cancela o registro no fim, para não "roubar" chamadas do ramal.

use crate::{tr, trf};
use serde::Serialize;
use std::time::{Duration, Instant};

use super::transport::{resolve, Conn, TlsInfo, Transport};
use super::{base_request, call_id, digest, seen_from, summarize, tag, Account, LadderLine, Request};
use crate::net::sip::{rand_token, SipMessage};
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Serialize)]
pub struct RegisterResult {
    pub ok: bool,
    pub code: Option<u16>,
    /// "200 OK", "403 Forbidden"…
    pub status: Option<String>,
    pub transport: Transport,
    /// IP:porta efetivamente usado.
    pub target: Option<String>,
    pub srv: bool,
    pub agent: Option<String>,
    /// Validade concedida pelo PABX (s).
    pub expires: Option<u32>,
    /// Tempo da primeira tentativa até a resposta final.
    pub total_ms: Option<f64>,
    pub local: Option<String>,
    /// Como o PABX vê o computador (Via received/rport).
    pub public: Option<String>,
    pub nat: Option<bool>,
    pub auth_algorithm: Option<String>,
    pub tls: Option<TlsInfo>,
    pub unregistered: Option<bool>,
    pub ladder: Vec<LadderLine>,
    pub findings: Vec<Finding>,
}

struct Ctx<'a> {
    conn: &'a mut Conn,
    t0: Instant,
    ladder: &'a mut Vec<LadderLine>,
}

impl Ctx<'_> {
    fn ms(&self) -> f64 {
        self.t0.elapsed().as_secs_f64() * 1000.0
    }
    fn log(&mut self, dir: &'static str, raw: &str) {
        let t_ms = self.ms();
        self.ladder.push(LadderLine { t_ms, dir, summary: summarize(raw), raw: raw.to_string() });
    }
    fn note(&mut self, s: impl Into<String>) {
        let t_ms = self.ms();
        self.ladder.push(LadderLine { t_ms, dir: "note", summary: s.into(), raw: String::new() });
    }

    /// Envia e espera a resposta final da mesma CSeq (UDP: retransmite como um telefone).
    fn transact(&mut self, req: &Request, timeout: Duration) -> Result<SipMessage, String> {
        let raw = req.render();
        let cseq = req.get("CSeq").unwrap_or("").to_string();
        let end = Instant::now() + timeout;
        let udp = self.conn.transport == Transport::Udp;
        let mut wait = Duration::from_millis(500);
        let mut sends = 0;
        loop {
            self.conn.send(&raw)?;
            sends += 1;
            if sends == 1 {
                self.log("out", &raw);
            }
            let round_end = if udp { (Instant::now() + wait).min(end) } else { end };
            while let Some((m, r)) = self.conn.recv(round_end) {
                if m.is_response() && m.get("cseq").is_some_and(|c| c.trim() == cseq) {
                    self.log("in", &r);
                    if m.status_code().unwrap_or(0) >= 200 {
                        return Ok(m);
                    }
                }
            }
            if Instant::now() >= end || !self.conn.alive() {
                if sends > 1 {
                    self.note(trf!(
                        "{} envios sem resposta final",
                        "{} sends without a final answer",
                        "发送 {} 次均无最终响应",
                        sends
                    ));
                }
                return Err(if self.conn.alive() {
                    "timeout".into()
                } else {
                    tr!("o servidor fechou a conexão", "the server closed the connection", "服务器关闭了连接")
                        .into()
                });
            }
            wait = (wait * 2).min(Duration::from_secs(4));
        }
    }
}

fn failed(transport: Transport, ladder: Vec<LadderLine>, f: Finding) -> RegisterResult {
    RegisterResult {
        ok: false,
        code: None,
        status: None,
        transport,
        target: None,
        srv: false,
        agent: None,
        expires: None,
        total_ms: None,
        local: None,
        public: None,
        nat: None,
        auth_algorithm: None,
        tls: None,
        unregistered: None,
        ladder,
        findings: vec![f],
    }
}

/// Explica uma resposta de erro do REGISTER.
fn explain(code: u16, reason: &str, wrong_password: bool) -> Finding {
    let (title, detail, action) = match code {
        401 | 407 if wrong_password => (
            tr!("Senha recusada", "Password refused", "密码被拒绝"),
            tr!("O PABX pediu autenticação de novo depois da resposta: usuário de autenticação ou senha incorretos.", "The PBX asked for authentication again after the response: wrong authentication user or password.", "回复认证后 PBX 再次要求认证：认证用户名或密码错误。").to_string(),
            tr!("Confira a senha do ramal (no Yeastar: Ramais → editar → Senha de registro) e o usuário de autenticação.", "Check the extension password (on Yeastar: Extensions → edit → Registration password) and the authentication user.", "请检查分机密码（Yeastar：分机 → 编辑 → 注册密码）和认证用户名。"),
        ),
        401 | 407 => (
            tr!("Autenticação não concluída", "Authentication not completed", "认证未完成"),
            trf!("O PABX respondeu {code} {reason} e não foi possível autenticar.", "The PBX answered {code} {reason} and authentication was not possible.", "PBX 回复 {code} {reason}，无法完成认证。"),
            tr!("Confira usuário de autenticação e senha.", "Check the authentication user and password.", "请检查认证用户名和密码。"),
        ),
        403 => (
            tr!("Registro proibido (403)", "Registration forbidden (403)", "注册被禁止（403）"),
            tr!("O PABX recusou: senha errada em alguns PABX, ramal desativado, IP de origem não permitido ou User-Agent bloqueado.", "The PBX refused: wrong password on some PBXs, extension disabled, source IP not allowed or User-Agent blocked.", "PBX 拒绝：在部分 PBX 上表示密码错误、分机已停用、来源 IP 不被允许或 User-Agent 被屏蔽。").to_string(),
            tr!("No Yeastar: verifique restrição de IP do ramal, \"Permitir registro remoto\" e a lista de bloqueio (Auto IP Block).", "On Yeastar: check the extension's IP restriction, \"Allow remote registration\" and the block list (Auto IP Block).", "Yeastar：请检查分机的 IP 限制、“允许远程注册”以及阻止列表（Auto IP Block）。"),
        ),
        404 => (
            tr!("Ramal não encontrado (404)", "Extension not found (404)", "未找到分机（404）"),
            tr!("O usuário não existe neste domínio/PABX.", "The user does not exist in this domain/PBX.", "该用户在此域/PBX 中不存在。").to_string(),
            tr!("Confira o número do ramal e o domínio SIP (em PABX multi-tenant o domínio é obrigatório).", "Check the extension number and the SIP domain (on multi-tenant PBXs the domain is required).", "请检查分机号和 SIP 域（多租户 PBX 必须填写域）。"),
        ),
        408 | 480 | 503 | 504 => (
            tr!("PABX indisponível", "PBX unavailable", "PBX 不可用"),
            trf!("O servidor respondeu {code} {reason}: sobrecarregado, em manutenção ou sem rota para o domínio.", "The server answered {code} {reason}: overloaded, under maintenance or no route to the domain.", "服务器回复 {code} {reason}：过载、维护中或没有到该域的路由。"),
            tr!("Tente de novo em instantes e verifique o status do PABX.", "Try again in a moment and check the PBX status.", "请稍后重试并检查 PBX 状态。"),
        ),
        420 | 421 | 488 | 606 => (
            tr!("Requisição não aceita", "Request not accepted", "请求未被接受"),
            trf!("O PABX respondeu {code} {reason}: extensão ou recurso SIP não suportado.", "The PBX answered {code} {reason}: SIP extension or feature not supported.", "PBX 回复 {code} {reason}：不支持的 SIP 扩展或功能。"),
            tr!("Verifique a versão do PABX e o transporte escolhido.", "Check the PBX version and the chosen transport.", "请检查 PBX 版本和所选的传输协议。"),
        ),
        _ => (tr!("Registro recusado", "Registration refused", "注册被拒绝"), trf!("O PABX respondeu {code} {reason}.", "The PBX answered {code} {reason}.", "PBX 回复 {code} {reason}。"), tr!("Veja a troca de mensagens abaixo.", "See the message exchange below.", "请查看下方的消息交互。")),
    };
    Finding::new(Level::Critical, title, detail).with_action(action)
}

/// Registra a conta, interpreta o resultado e (se `unregister`) cancela o registro em seguida.
pub fn test(acc: &Account, expires: u32, unregister: bool) -> RegisterResult {
    let tr = acc.transport;
    let mut ladder = Vec::new();
    if acc.user.trim().is_empty() {
        return failed(
            tr,
            ladder,
            Finding::new(
                Level::Warning,
                tr!("Informe o ramal", "Enter the extension", "请填写分机"),
                tr!(
                    "O usuário (ramal) é obrigatório.",
                    "The user (extension) is required.",
                    "用户（分机）为必填项。"
                ),
            ),
        );
    }
    let target = match resolve(&acc.server, tr) {
        Ok(t) => t,
        Err(e) => {
            return failed(
                tr,
                ladder,
                Finding::new(
                    Level::Critical,
                    tr!("Servidor não encontrado", "Server not found", "未找到服务器"),
                    e,
                ),
            )
        }
    };
    let t0 = Instant::now();
    let mut conn = match Conn::open(&target, tr, Duration::from_secs(5)) {
        Ok(c) => c,
        Err(e) => {
            let mut r = failed(
                tr,
                ladder,
                Finding::new(Level::Critical, trf!("Sem conexão {}", "No {} connection", "无 {} 连接", tr.name()), format!("{}:{} — {e}.", target.ip, target.port))
                    .with_action(if tr == Transport::Udp {
                        tr!("Confira endereço e porta.", "Check the address and port.", "请检查地址和端口。")
                    } else {
                        tr!("Confira se o PABX aceita este transporte nesta porta (Yeastar: Configurações SIP → Transporte) e o firewall.", "Check whether the PBX accepts this transport on this port (Yeastar: SIP Settings → Transport) and the firewall.", "请检查 PBX 是否在此端口接受该传输协议（Yeastar：SIP 设置 → 传输）以及防火墙。")
                    }),
            );
            r.target = Some(format!("{}:{}", target.ip, target.port));
            r.srv = target.srv;
            return r;
        }
    };
    let domain = acc.domain(&target);
    let user = acc.user.trim();
    let uri = format!("sip:{domain}");
    let aor = if acc.display_name.trim().is_empty() {
        format!("<sip:{user}@{domain}>")
    } else {
        format!("\"{}\" <sip:{user}@{domain}>", acc.display_name.trim())
    };
    let from = format!("{aor};tag={}", tag());
    let cid = call_id(&conn.local);
    let contact = format!("<sip:{user}@{}:{};transport={}>", conn.local.ip(), conn.local.port(), tr.param());
    let tls = conn.tls.clone();
    let local = conn.local;

    let mut cx = Ctx { conn: &mut conn, t0, ladder: &mut ladder };
    if target.srv {
        cx.note(format!("SRV: {} → {}:{}", target.host, target.ip, target.port));
    }
    let mut cseq = 1;
    let mut exp = expires.clamp(30, 7200);
    // último desafio do PABX e o cabeçalho em que a resposta vai
    let mut challenge: Option<(digest::Challenge, &'static str)> = None;
    let mut alg = None;
    let mut nc = 0;
    let cnonce = rand_token(16);

    let mut final_resp: Option<SipMessage> = None;
    let mut wrong_password = false;
    let mut error: Option<String> = None;
    for _ in 0..5 {
        let mut req = base_request("REGISTER", &uri, cx.conn, &from, &aor, &cid, cseq)
            .h("Contact", format!("{contact};expires={exp}"))
            .h("Expires", exp.to_string())
            .h("Allow", "INVITE, ACK, CANCEL, BYE, OPTIONS, NOTIFY, REFER, MESSAGE, INFO, UPDATE");
        if let Some((ch, h)) = &challenge {
            nc += 1;
            req.set(h, digest::answer(ch, "REGISTER", &uri, acc.auth_user(), &acc.password, nc, &cnonce));
        }
        let resp = match cx.transact(&req, Duration::from_secs(8)) {
            Ok(m) => m,
            Err(e) => {
                error = Some(e);
                break;
            }
        };
        let code = resp.status_code().unwrap_or(0);
        match code {
            401 | 407 => {
                let (hin, hout) = if code == 401 {
                    ("www-authenticate", "Authorization")
                } else {
                    ("proxy-authenticate", "Proxy-Authorization")
                };
                let Some(ch) = resp.get(hin).and_then(digest::parse) else {
                    final_resp = Some(resp);
                    break;
                };
                // já mandamos a senha e o PABX pediu de novo sem "stale": senha errada
                if challenge.is_some() && !ch.stale {
                    wrong_password = true;
                    final_resp = Some(resp);
                    break;
                }
                nc = 0;
                alg = Some(ch.algorithm.clone());
                challenge = Some((ch, hout));
                cseq += 1;
            }
            423 => {
                let min = resp.get("min-expires").and_then(|v| v.trim().parse().ok()).unwrap_or(exp * 2);
                cx.note(trf!(
                    "PABX exige validade mínima de {min} s",
                    "PBX requires a minimum expiry of {min} s",
                    "PBX 要求最短有效期为 {min} 秒"
                ));
                exp = min;
                cseq += 1;
            }
            _ => {
                final_resp = Some(resp);
                break;
            }
        }
    }
    let total_ms = final_resp.as_ref().map(|_| cx.ms());

    let mut r = RegisterResult {
        ok: false,
        code: None,
        status: None,
        transport: tr,
        target: Some(format!("{}:{}", target.ip, target.port)),
        srv: target.srv,
        agent: None,
        expires: None,
        total_ms,
        local: Some(local.to_string()),
        public: None,
        nat: None,
        auth_algorithm: alg,
        tls: tls.clone(),
        unregistered: None,
        ladder: Vec::new(),
        findings: Vec::new(),
    };
    match &final_resp {
        None => {
            let e = error.unwrap_or_else(|| "timeout".into());
            r.findings.push(
                Finding::new(
                    Level::Critical,
                    tr!("PABX não respondeu", "PBX did not answer", "PBX 无响应"),
                    if e == "timeout" {
                        trf!("Nenhuma resposta de {}:{} por {} em 8 s.", "No answer from {}:{} over {} in 8 s.", "{}:{} 在 8 秒内无 {} 响应。", target.ip, target.port, tr.name())
                    } else {
                        format!("{}:{} — {e}.", target.ip, target.port)
                    },
                )
                .with_action(tr!("Confira endereço/porta, o firewall e se este IP não foi bloqueado pelo PABX (Yeastar: Segurança → IPs bloqueados).", "Check the address/port, the firewall and whether this IP was blocked by the PBX (Yeastar: Security → Blocked IPs).", "请检查地址/端口、防火墙，以及此 IP 是否被 PBX 封锁（Yeastar：安全 → 已封锁 IP）。")),
            );
        }
        Some(m) => {
            let code = m.status_code().unwrap_or(0);
            r.code = Some(code);
            r.status = Some(m.start_line.trim_start_matches("SIP/2.0 ").to_string());
            r.agent = m.agent().map(str::to_string);
            r.public = m.get("via").and_then(|v| seen_from(v, local.port()));
            r.nat = r.public.as_ref().map(|p| *p != local.to_string());
            if (200..300).contains(&code) {
                r.ok = true;
                // validade: ;expires= do nosso Contact, senão o cabeçalho Expires
                let ours = format!("{}:{}", local.ip(), local.port());
                r.expires = m
                    .headers
                    .iter()
                    .filter(|(k, _)| k == "contact")
                    .flat_map(|(_, v)| v.split(','))
                    .find(|c| c.contains(&ours))
                    .and_then(|c| c.split(';').find_map(|p| p.trim().strip_prefix("expires=")))
                    .and_then(|v| v.trim().parse().ok())
                    .or_else(|| m.get("expires").and_then(|v| v.trim().parse().ok()));
                r.findings.push(Finding::new(
                    Level::Ok,
                    tr!("Ramal registrado", "Extension registered", "分机已注册"),
                    trf!(
                        "{user}@{domain} registrado em {} por {}{}.",
                        "{user}@{domain} registered on {} over {}{}.",
                        "{user}@{domain} 已通过 {1} 注册到 {0}{2}。",
                        crate::net::br(total_ms.unwrap_or(0.0), 0) + " ms",
                        tr.name(),
                        r.expires
                            .map(|e| trf!(", validade de {e} s", ", expiry {e} s", "，有效期 {e} 秒"))
                            .unwrap_or_default()
                    ),
                ));
            } else {
                let reason = m.start_line.splitn(3, ' ').nth(2).unwrap_or("").to_string();
                r.findings.push(explain(code, &reason, wrong_password));
            }
        }
    }
    // Observações
    if let Some(t) = &tls {
        if !t.verified {
            r.findings.push(
                Finding::new(
                    Level::Warning,
                    tr!("Certificado TLS não confiável", "Untrusted TLS certificate", "TLS 证书不受信任"),
                    trf!("A conexão funcionou, mas o certificado não foi validado: {}.", "The connection worked, but the certificate was not validated: {}.", "连接成功，但证书未通过验证：{}。", t.error.clone().unwrap_or_default()),
                )
                .with_action(tr!("Telefones e o Linkus podem recusar a conexão: instale um certificado válido para o nome do PABX.", "Phones and Linkus may refuse the connection: install a valid certificate for the PBX name.", "电话和 Linkus 可能会拒绝连接：请为 PBX 名称安装有效证书。")),
            );
        }
    }
    if r.ok && r.nat == Some(true) && tr == Transport::Udp {
        r.findings.push(
            Finding::new(
                Level::Ok,
                tr!("Ramal atrás de NAT", "Extension behind NAT", "分机位于 NAT 之后"),
                trf!(
                    "O PABX vê este computador como {} (IP local {}).", "The PBX sees this computer as {} (local IP {}).", "PBX 看到此电脑为 {}（本地 IP {}）。",
                    r.public.clone().unwrap_or_default(),
                    local
                ),
            )
            .with_action(
                tr!("No PABX, deixe NAT/rport ativo para o ramal e use keep-alive de 15–30 s nos telefones.", "On the PBX, keep NAT/rport enabled for the extension and use a 15–30 s keep-alive on the phones.", "在 PBX 上为该分机启用 NAT/rport，并在电话上使用 15–30 秒的保活。"),
            ),
        );
    }
    if let Some(e) = r.expires {
        if r.ok && e < 60 {
            r.findings.push(Finding::new(
                Level::Ok,
                tr!("Validade curta", "Short expiry", "有效期过短"),
                trf!(
                    "O PABX concedeu só {e} s: os telefones vão renovar o registro com frequência.",
                    "The PBX granted only {e} s: the phones will renew the registration frequently.",
                    "PBX 只批准了 {e} 秒：电话会频繁续订注册。"
                ),
            ));
        }
    }

    // Cancela o registro (Expires: 0)
    if r.ok && unregister {
        cx.note(tr!(
            "Cancelando o registro (Expires: 0)",
            "Unregistering (Expires: 0)",
            "正在注销（Expires: 0）"
        ));
        cseq += 1;
        let mut req = base_request("REGISTER", &uri, cx.conn, &from, &aor, &cid, cseq)
            .h("Contact", format!("{contact};expires=0"))
            .h("Expires", "0");
        if let Some((ch, h)) = &challenge {
            // mesmo nonce, contador seguinte
            nc += 1;
            req.set(h, digest::answer(ch, "REGISTER", &uri, acc.auth_user(), &acc.password, nc, &cnonce));
        }
        let mut done = cx.transact(&req, Duration::from_secs(4));
        // pediu autenticação de novo (nonce novo): responde uma vez
        if let Ok(m) = &done {
            let code = m.status_code().unwrap_or(0);
            if code == 401 || code == 407 {
                let hin = if code == 401 { "www-authenticate" } else { "proxy-authenticate" };
                let hout = if code == 401 { "Authorization" } else { "Proxy-Authorization" };
                if let Some(ch) = m.get(hin).and_then(digest::parse) {
                    cseq += 1;
                    req.set("CSeq", format!("{cseq} REGISTER"));
                    req.set(
                        "Via",
                        format!(
                            "SIP/2.0/{} {}:{};branch={};rport",
                            tr.name(),
                            local.ip(),
                            local.port(),
                            super::branch()
                        ),
                    );
                    req.set(
                        hout,
                        digest::answer(&ch, "REGISTER", &uri, acc.auth_user(), &acc.password, 1, &cnonce),
                    );
                    done = cx.transact(&req, Duration::from_secs(4));
                }
            }
        }
        r.unregistered = Some(done.is_ok_and(|m| (200..300).contains(&m.status_code().unwrap_or(0))));
    }
    r.ladder = ladder;
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    /// PABX falso: pede autenticação e aceita a senha "1234".
    fn fake_pabx() -> u16 {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut buf = [0u8; 65535];
            loop {
                let Ok((n, from)) = s.recv_from(&mut buf) else { return };
                let m = SipMessage::parse(&String::from_utf8_lossy(&buf[..n]));
                let base = format!(
                    "Via: {};received=127.0.0.1;rport={}\r\nFrom: {}\r\nTo: {};tag=x\r\nCall-ID: {}\r\nCSeq: {}\r\nServer: Yeastar P-Series\r\n",
                    m.get("via").unwrap(),
                    from.port(),
                    m.get("from").unwrap(),
                    m.get("to").unwrap(),
                    m.get("call-id").unwrap(),
                    m.get("cseq").unwrap()
                );
                let resp = match m.get("authorization") {
                    None => format!("SIP/2.0 401 Unauthorized\r\n{base}WWW-Authenticate: Digest realm=\"asterisk\",nonce=\"n1\",algorithm=MD5\r\nContent-Length: 0\r\n\r\n"),
                    Some(a) => {
                        let ch = digest::parse("Digest realm=\"asterisk\",nonce=\"n1\"").unwrap();
                        let good = digest::answer(&ch, "REGISTER", "sip:127.0.0.1", "100", "1234", 1, "x");
                        let resp_of = |s: &str| s.split("response=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
                        if resp_of(a) == resp_of(&good) {
                            let exp = m.get("expires").unwrap();
                            format!("SIP/2.0 200 OK\r\n{base}Contact: {};expires={exp}\r\nContent-Length: 0\r\n\r\n", m.get("contact").unwrap().split(';').next().unwrap())
                        } else {
                            format!("SIP/2.0 401 Unauthorized\r\n{base}WWW-Authenticate: Digest realm=\"asterisk\",nonce=\"n1\",algorithm=MD5\r\nContent-Length: 0\r\n\r\n")
                        }
                    }
                };
                s.send_to(resp.as_bytes(), from).unwrap();
            }
        });
        port
    }

    fn acc(port: u16, pass: &str) -> Account {
        Account {
            server: format!("127.0.0.1:{port}"),
            user: "100".into(),
            password: pass.into(),
            ..Default::default()
        }
    }

    #[test]
    fn registers_with_digest() {
        let r = test(&acc(fake_pabx(), "1234"), 120, true);
        assert!(r.ok, "{:?}", r.findings);
        assert_eq!(r.expires, Some(120));
        assert_eq!(r.agent.as_deref(), Some("Yeastar P-Series"));
        assert_eq!(r.unregistered, Some(true));
        assert_eq!(r.nat, Some(false));
        assert!(r.ladder.len() >= 6);
    }

    #[test]
    fn wrong_password() {
        let r = test(&acc(fake_pabx(), "errada"), 120, true);
        assert!(!r.ok);
        assert_eq!(r.findings[0].title, "Senha recusada");
    }

    #[test]
    fn no_answer() {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap(); // escuta mas nunca responde
        let port = s.local_addr().unwrap().port();
        let a = Account { server: format!("127.0.0.1:{port}"), user: "100".into(), ..Default::default() };
        let t = Instant::now();
        let r = test(&a, 60, false);
        assert!(!r.ok && r.findings[0].title == "PABX não respondeu");
        assert!(t.elapsed() < Duration::from_secs(10));
        drop(s);
    }
}
