//! Cliente da API do Yeastar P-Series (Software/Appliance/Cloud Edition — a mesma OpenAPI v1.0).
//!
//! * Token: `POST /openapi/v1.0/get_token` com Client ID/Secret; vale 30 min e é renovado com o
//!   refresh token (24 h). A Yeastar aceita só 8 tokens válidos por aplicação, então o mesmo
//!   token é reaproveitado e renovado em vez de pedir outro a cada consulta.
//! * Consultas: `system/information`, `extension/list`, `trunk/list` (paginadas).
//! * Eventos ao vivo: WebSocket em `/openapi/v1.0/subscribe`, tópicos 30007 (registro de ramal)
//!   e 30010 (registro de tronco), com "heartbeat" a cada 50 s (a Yeastar derruba em 60 s).
//! * Toda requisição precisa de `User-Agent`. Muitas falhas de login bloqueiam o IP no PABX, então
//!   credencial recusada não é repetida em seguida.

use comunic_core::{tr, trf};
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};

const API: &str = "/openapi/v1.0";
pub const UA: &str = concat!("Comunic-Voip-Tools/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// Client ID/Secret recusados — não tentar de novo logo (o PABX bloqueia o IP).
    Auth(String),
    /// Rede, TLS, DNS, tempo esgotado.
    Net(String),
    /// O PABX respondeu com erro.
    Api(i64, String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Auth(s) | ApiError::Net(s) => f.write_str(s),
            ApiError::Api(c, s) => f.write_str(&trf!(
                "o PABX respondeu erro {c}: {s}",
                "the PBX answered error {c}: {s}",
                "PBX 返回错误 {c}：{s}"
            )),
        }
    }
}

/// "pabx.cliente.com.br" → "https://pabx.cliente.com.br:8088" (porta padrão da Yeastar).
pub fn base_url(input: &str) -> String {
    let s = input.trim().trim_end_matches('/');
    let (scheme, rest) = match s.split_once("://") {
        Some((sc, r)) => (sc.to_lowercase(), r),
        None => ("https".to_string(), s),
    };
    let host = rest.split('/').next().unwrap_or("");
    let has_port = host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    if has_port {
        format!("{scheme}://{host}")
    } else if scheme == "http" {
        format!("http://{host}")
    } else {
        format!("{scheme}://{host}:8088")
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SystemInfo {
    pub device_name: String,
    pub model_name: String,
    pub sn: String,
    pub firmware_version: String,
    pub up_time: i64,
}

/// Um ramal com o estado de cada tipo de aparelho.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Extension {
    pub number: String,
    pub name: String,
    pub presence: String,
    /// Telefone SIP registrado.
    pub sip: bool,
    /// IP:porta do telefone SIP.
    pub sip_ip: Option<String>,
    pub linkus_desktop: bool,
    pub linkus_mobile: bool,
    pub linkus_web: bool,
}

impl Extension {
    pub fn any_online(&self) -> bool {
        self.sip || self.linkus_desktop || self.linkus_mobile || self.linkus_web
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Trunk {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub host: String,
    pub status: i64,
}

/// Código de status de tronco da Yeastar → (texto, problema?).
pub fn trunk_status(code: i64) -> (&'static str, bool) {
    match code {
        1 => (tr!("Livre", "Idle", "空闲"), false),
        2 => (tr!("Em uso", "In use", "使用中"), false),
        3 => (tr!("Livre (sem monitoramento)", "Idle (not monitored)", "空闲（未监控）"), false),
        4 => (tr!("Registrando", "Registering", "注册中"), false),
        41 => (tr!("Falha no registro", "Registration failed", "注册失败"), true),
        42 => (tr!("Inalcançável", "Unreachable", "不可达"), true),
        43 => (tr!("Conta indisponível", "Account unavailable", "账户不可用"), true),
        44 => (tr!("Desativado", "Disabled", "已停用"), false),
        _ => (tr!("Desconhecido", "Unknown", "未知"), false),
    }
}

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Lê um ramal de `extension/list`.
pub fn parse_extension(v: &Value) -> Extension {
    let on = |k: &str| v["online_status"][k]["status"].as_i64() == Some(1);
    // O status do SIP vem confiável em status_list (o "status" de cima às vezes fica 0).
    let list = v["online_status"]["sip_phone"]["status_list"].as_array();
    let reg = list.and_then(|l| l.iter().find(|x| x["status"].as_i64() == Some(1)));
    Extension {
        number: s(v, "number"),
        name: s(v, "caller_id_name"),
        presence: s(v, "presence_status"),
        sip: on("sip_phone") || reg.is_some(),
        sip_ip: reg.map(|x| s(x, "ip")).filter(|x| !x.is_empty()),
        linkus_desktop: on("linkus_desktop"),
        linkus_mobile: on("linkus_mobile"),
        linkus_web: on("linkus_web"),
    }
}

pub fn parse_trunk(v: &Value) -> Trunk {
    Trunk {
        id: v["id"].as_i64().unwrap_or(0),
        name: s(v, "name"),
        kind: s(v, "type"),
        host: s(v, "host_port"),
        status: v["status"].as_i64().unwrap_or(0),
    }
}

/// Evento recebido pelo WebSocket. `msg` às vezes vem como texto com JSON dentro.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveEvent {
    /// (ramal, tipo de aparelho: Sip/Mobile/Desktop/Web/Pad, registrado, ip)
    ExtReg { ext: String, kind: String, registered: bool, ip: String },
    /// (nome do tronco, status)
    TrunkReg { name: String, status: i64 },
}

pub fn parse_event(text: &str) -> Vec<LiveEvent> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return vec![] };
    let msg = match &v["msg"] {
        Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
        other => other.clone(),
    };
    match v["type"].as_i64() {
        Some(30007) => vec![LiveEvent::ExtReg {
            ext: s(&msg, "extension"),
            kind: s(&msg, "kind"),
            registered: s(&msg, "status").eq_ignore_ascii_case("registered"),
            ip: s(&msg, "registered_ip"),
        }],
        Some(30010) => {
            let items = match &msg {
                Value::Array(a) => a.clone(),
                Value::Object(_) => vec![msg.clone()],
                _ => vec![],
            };
            items
                .iter()
                .map(|t| LiveEvent::TrunkReg {
                    name: s(t, "trunk_name"),
                    status: t["status"].as_i64().unwrap_or(0),
                })
                .collect()
        }
        _ => vec![],
    }
}

struct Token {
    access: String,
    refresh: String,
    access_until: Instant,
    refresh_until: Instant,
}

pub struct Client {
    pub base: String,
    client_id: String,
    secret: String,
    pub insecure: bool,
    http: reqwest::blocking::Client,
    token: Option<Token>,
}

fn http(insecure: bool) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(UA)
        .danger_accept_invalid_certs(insecure)
        .build()
        .expect("cliente http")
}

fn net_error(e: reqwest::Error) -> ApiError {
    let t = e.to_string();
    ApiError::Net(if e.is_timeout() {
        tr!("o PABX não respondeu em 15 s", "the PBX did not answer within 15 s", "PBX 在 15 秒内无响应")
            .into()
    } else if t.contains("certificate") || t.contains("certificado") {
        tr!("certificado HTTPS do PABX não confiável (marque \"aceitar certificado próprio\" se for o padrão do PABX)", "the PBX's HTTPS certificate is not trusted (check \"accept self-signed certificate\" if that is the PBX default)", "PBX 的 HTTPS 证书不受信任（如果这是 PBX 的默认设置，请勾选“接受自签名证书”）").into()
    } else if e.is_connect() {
        tr!(
            "não conectou ao PABX (endereço, porta 8088 ou firewall)",
            "could not connect to the PBX (address, port 8088 or firewall)",
            "无法连接到 PBX（地址、端口 8088 或防火墙）"
        )
        .into()
    } else {
        t
    })
}

impl Client {
    pub fn new(url: &str, client_id: &str, secret: &str, insecure: bool) -> Client {
        Client {
            base: base_url(url),
            client_id: client_id.trim().into(),
            secret: secret.trim().into(),
            insecure,
            http: http(insecure),
            token: None,
        }
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, ApiError> {
        let r = self.http.post(format!("{}{API}/{path}", self.base)).json(&body).send().map_err(net_error)?;
        let code = r.status().as_u16();
        let v: Value = r.json().map_err(|_| {
            ApiError::Net(trf!(
                "resposta inválida do PABX (HTTP {code}); a API está ativa?",
                "invalid response from the PBX (HTTP {code}); is the API enabled?",
                "PBX 响应无效（HTTP {code}）；API 是否已启用？"
            ))
        })?;
        Ok(v)
    }

    fn login(&mut self) -> Result<(), ApiError> {
        let v = self
            .post("get_token", serde_json::json!({ "username": self.client_id, "password": self.secret }))?;
        self.store_token(&v).map_err(|(c, m)| {
            ApiError::Auth(trf!(
                "Client ID/Secret recusados (erro {c}: {m}). Confira em Integrações → API no PABX.",
                "Client ID/Secret refused (error {c}: {m}). Check Integrations → API on the PBX.",
                "Client ID/Secret 被拒绝（错误 {c}：{m}）。请检查 PBX 上的 集成 → API。"
            ))
        })
    }

    fn store_token(&mut self, v: &Value) -> Result<(), (i64, String)> {
        let code = v["errcode"].as_i64().unwrap_or(-1);
        let access = s(v, "access_token");
        if code != 0 || access.is_empty() {
            return Err((code, s(v, "errmsg")));
        }
        let now = Instant::now();
        let a = v["access_token_expire_time"].as_u64().unwrap_or(1800);
        let r = v["refresh_token_expire_time"].as_u64().unwrap_or(86_400);
        self.token = Some(Token {
            access,
            refresh: s(v, "refresh_token"),
            // renova com folga de 2 min
            access_until: now + Duration::from_secs(a.saturating_sub(120).max(60)),
            refresh_until: now + Duration::from_secs(r.saturating_sub(300).max(60)),
        });
        Ok(())
    }

    /// Token válido: reaproveita, renova pelo refresh ou faz login.
    pub fn token(&mut self) -> Result<String, ApiError> {
        let now = Instant::now();
        if let Some(t) = &self.token {
            if now < t.access_until {
                return Ok(t.access.clone());
            }
            if now < t.refresh_until && !t.refresh.is_empty() {
                let rt = t.refresh.clone();
                if let Ok(v) = self.post("refresh_token", serde_json::json!({ "refresh_token": rt })) {
                    if self.store_token(&v).is_ok() {
                        return Ok(self.token.as_ref().unwrap().access.clone());
                    }
                }
            }
        }
        self.token = None;
        self.login()?;
        Ok(self.token.as_ref().unwrap().access.clone())
    }

    fn get(&mut self, path: &str, query: &[(&str, String)]) -> Result<Value, ApiError> {
        for attempt in 0..2 {
            let tok = self.token()?;
            let mut q: Vec<(&str, String)> = query.to_vec();
            q.push(("access_token", tok));
            let r =
                self.http.get(format!("{}{API}/{path}", self.base)).query(&q).send().map_err(net_error)?;
            let v: Value = r.json().map_err(|e| {
                ApiError::Net(trf!(
                    "resposta inválida do PABX: {e}",
                    "invalid response from the PBX: {e}",
                    "PBX 响应无效：{e}"
                ))
            })?;
            let code = v["errcode"].as_i64().unwrap_or(-1);
            if code == 0 {
                return Ok(v);
            }
            // token recusado (expirou/revogado no PABX): pede outro uma vez
            let msg = s(&v, "errmsg");
            if attempt == 0 && (msg.to_lowercase().contains("token") || code == 10004) {
                self.token = None;
                continue;
            }
            return Err(ApiError::Api(code, msg));
        }
        Err(ApiError::Api(-1, tr!("token recusado", "token refused", "令牌被拒绝").into()))
    }

    fn paged(&mut self, path: &str) -> Result<Vec<Value>, ApiError> {
        let mut out = Vec::new();
        for page in 1..=50 {
            let v = self.get(path, &[("page", page.to_string()), ("page_size", "100".into())])?;
            let data = v["data"].as_array().cloned().unwrap_or_default();
            let total = v["total_number"].as_u64().unwrap_or(0) as usize;
            let n = data.len();
            out.extend(data);
            if n < 100 || out.len() >= total {
                break;
            }
        }
        Ok(out)
    }

    pub fn system(&mut self) -> Result<SystemInfo, ApiError> {
        let v = self.get("system/information", &[])?;
        let d = &v["data"];
        Ok(SystemInfo {
            device_name: s(d, "device_name"),
            model_name: s(d, "model_name"),
            sn: s(d, "sn"),
            firmware_version: s(d, "firmware_version"),
            up_time: d["up_time"].as_i64().unwrap_or(0),
        })
    }

    pub fn extensions(&mut self) -> Result<Vec<Extension>, ApiError> {
        Ok(self.paged("extension/list")?.iter().map(parse_extension).collect())
    }

    pub fn trunks(&mut self) -> Result<Vec<Trunk>, ApiError> {
        Ok(self.paged("trunk/list")?.iter().map(parse_trunk).collect())
    }

    /// Endereço do WebSocket de eventos (wss quando o PABX é https).
    pub fn ws_url(&mut self) -> Result<String, ApiError> {
        let tok = self.token()?;
        let b = self.base.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
        Ok(format!("{b}{API}/subscribe?access_token={tok}"))
    }
}

/// Conexão de eventos ao vivo. `on` recebe cada evento; volta quando a conexão cai ou `stop`.
pub fn listen(
    url: &str,
    insecure: bool,
    stop: &std::sync::atomic::AtomicBool,
    mut on: impl FnMut(LiveEvent),
) -> Result<(), String> {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::sync::atomic::Ordering;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::{Connector, Message};

    let mut req = url.into_client_request().map_err(|e| e.to_string())?;
    req.headers_mut().insert("User-Agent", UA.parse().unwrap());
    let host = req.uri().host().unwrap_or("").to_string();
    let tls = req.uri().scheme_str() == Some("wss");
    let port = req.uri().port_u16().unwrap_or(if tls { 443 } else { 80 });
    let addr = (host.as_str(), port).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or(tr!(
        "endereço inválido",
        "invalid address",
        "地址无效"
    ))?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
    let connector = if tls {
        let c = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(insecure)
            .danger_accept_invalid_hostnames(insecure)
            .build()
            .map_err(|e| e.to_string())?;
        Some(Connector::NativeTls(c))
    } else {
        Some(Connector::Plain)
    };
    let (mut ws, _) = tungstenite::client_tls_with_config(req, tcp, None, connector)
        .map_err(|e| format!("WebSocket: {e}"))?;
    ws.send(Message::text(r#"{"topic_list":[30007,30010]}"#)).map_err(|e| e.to_string())?;
    let mut beat = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if beat.elapsed() >= Duration::from_secs(50) {
            beat = Instant::now();
            ws.send(Message::text("heartbeat")).map_err(|e| e.to_string())?;
        }
        match ws.read() {
            Ok(Message::Text(t)) => parse_event(t.as_str()).into_iter().for_each(&mut on),
            Ok(Message::Close(_)) => {
                return Err(tr!(
                    "o PABX fechou a conexão de eventos",
                    "the PBX closed the events connection",
                    "PBX 关闭了事件连接"
                )
                .into())
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let _ = ws.close(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(base_url("pabx.cliente.com.br"), "https://pabx.cliente.com.br:8088");
        assert_eq!(base_url("https://10.0.0.5:9443/"), "https://10.0.0.5:9443");
        assert_eq!(base_url("http://10.0.0.5"), "http://10.0.0.5");
        assert_eq!(base_url("10.0.0.5:8088"), "https://10.0.0.5:8088");
    }

    #[test]
    fn parses_docs_examples() {
        let e = parse_extension(&serde_json::json!({
            "id": 238, "number": "2000", "caller_id_name": "Leo Ball", "presence_status": "available",
            "online_status": { "sip_phone": { "status": 0, "ext_dev_type": "sip",
                "status_list": [{ "status": 1, "ip": "192.168.28.190:5060" }] },
              "linkus_desktop": { "status": 0 }, "linkus_mobile": { "status": 1 }, "linkus_web": { "status": 0 } }
        }));
        assert!(e.sip && e.linkus_mobile && !e.linkus_web);
        assert_eq!(e.sip_ip.as_deref(), Some("192.168.28.190:5060"));
        let t = parse_trunk(
            &serde_json::json!({ "id": 30, "status": 41, "name": "cloud", "type": "register", "host_port": "x:5060" }),
        );
        assert!(trunk_status(t.status).1);
        // msg como texto (como na documentação) e como objeto
        let ev = parse_event(
            r#"{"type":30007,"sn":"X","msg":"{\"extension\":\"2010\",\"kind\":\"Sip\",\"status\":\"Unregistered\",\"registered_ip\":\"1.2.3.4\"}"}"#,
        );
        assert_eq!(
            ev,
            vec![LiveEvent::ExtReg {
                ext: "2010".into(),
                kind: "Sip".into(),
                registered: false,
                ip: "1.2.3.4".into()
            }]
        );
        let ev = parse_event(
            r#"{"type":30010,"sn":"X","msg":[{"trunk_name":"peering","kind":"PJSIP","status":42}]}"#,
        );
        assert_eq!(ev, vec![LiveEvent::TrunkReg { name: "peering".into(), status: 42 }]);
    }
}
