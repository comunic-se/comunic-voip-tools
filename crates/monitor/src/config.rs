//! Configuração do Monitor: o que vigiar, de quanto em quanto tempo, limites e alertas.
//!
//! Senhas de ramais ficam num arquivo separado (`secrets.json`), nunca voltam pela API e nunca
//! aparecem no histórico.

use comunic_core::{tr, trf};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use comunic_core::voip::Transport;

/// Valor que a API devolve no lugar de uma senha salva; mandado de volta = "manter a atual".
pub const MASK: &str = "••••••";
/// Chave da senha do SMTP em `secrets.json`.
const SMTP_KEY: &str = "_smtp";

fn pbx_key(id: &str) -> String {
    format!("pbx:{id}")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckSpec {
    /// Ping: latência, perda, jitter e MOS (5 pacotes por verificação).
    Ping { host: String },
    /// SIP OPTIONS (qualify).
    Sip {
        server: String,
        #[serde(default)]
        transport: Transport,
    },
    /// Registro de um ramal de teste (REGISTER + cancelamento).
    Register {
        server: String,
        #[serde(default)]
        transport: Transport,
        user: String,
        #[serde(default)]
        auth_user: String,
        #[serde(default)]
        domain: String,
        #[serde(default)]
        password: String,
    },
    /// Porta TCP aberta; com `tls` também confere o certificado.
    Tcp {
        host: String,
        port: u16,
        #[serde(default)]
        tls: bool,
    },
    /// Página web respondendo (e certificado, se https).
    Http {
        url: String,
        /// Código esperado; vazio = qualquer coisa abaixo de 400.
        #[serde(default)]
        expect: Option<u16>,
    },
    /// Rota até o destino (MTR): saltos, perda e latência; avisa quando o caminho muda.
    Route { host: String },
    /// Link de internet: IP público (troca de IP/operadora) e velocidade agendada.
    Internet {
        /// De quantos em quantos minutos medir a velocidade (0 = nunca).
        #[serde(default = "default_speed_every")]
        speed_every_min: u32,
    },
}

fn default_speed_every() -> u32 {
    60
}

impl CheckSpec {
    pub fn kind(&self) -> &'static str {
        match self {
            CheckSpec::Ping { .. } => "ping",
            CheckSpec::Sip { .. } => "sip",
            CheckSpec::Register { .. } => "register",
            CheckSpec::Tcp { .. } => "tcp",
            CheckSpec::Http { .. } => "http",
            CheckSpec::Internet { .. } => "internet",
            CheckSpec::Route { .. } => "route",
        }
    }
    /// Endereço curto para a tela.
    pub fn address(&self) -> String {
        match self {
            CheckSpec::Ping { host } => host.clone(),
            CheckSpec::Sip { server, transport } => format!("{server} · {}", transport.name()),
            CheckSpec::Register { server, user, transport, .. } => {
                format!("{user}@{server} · {}", transport.name())
            }
            CheckSpec::Tcp { host, port, tls } => {
                format!("{host}:{port}{}", if *tls { " · TLS" } else { "" })
            }
            CheckSpec::Http { url, .. } => url.clone(),
            CheckSpec::Internet { .. } => {
                tr!("IP público e velocidade", "Public IP and speed", "公网 IP 和速度").into()
            }
            CheckSpec::Route { host } => trf!("rota até {host}", "route to {host}", "到 {host} 的路由"),
        }
    }
    pub fn default_interval(&self) -> u32 {
        match self {
            CheckSpec::Ping { .. } | CheckSpec::Sip { .. } => 30,
            CheckSpec::Tcp { .. } | CheckSpec::Http { .. } => 60,
            CheckSpec::Register { .. } => 300,
            CheckSpec::Internet { .. } => 300,
            CheckSpec::Route { .. } => 300,
        }
    }
    fn validate(&self) -> Result<(), String> {
        let empty = |s: &str, what: &str| {
            if s.trim().is_empty() {
                Err(trf!("Informe {what}.", "Enter {what}.", "请填写{what}。"))
            } else {
                Ok(())
            }
        };
        match self {
            CheckSpec::Ping { host } => empty(host, tr!("o endereço", "the address", "地址")),
            CheckSpec::Sip { server, .. } => {
                empty(server, tr!("o servidor SIP", "the SIP server", "SIP 服务器"))
            }
            CheckSpec::Register { server, user, .. } => {
                empty(server, tr!("o servidor SIP", "the SIP server", "SIP 服务器"))
                    .and(empty(user, tr!("o ramal", "the extension", "分机")))
            }
            CheckSpec::Tcp { host, port, .. } => {
                empty(host, tr!("o endereço", "the address", "地址")).and(if *port == 0 {
                    Err(tr!("Porta inválida.", "Invalid port.", "端口无效。").into())
                } else {
                    Ok(())
                })
            }
            CheckSpec::Http { url, .. } => {
                if url.starts_with("http://") || url.starts_with("https://") {
                    Ok(())
                } else {
                    Err(tr!(
                        "A URL precisa começar com http:// ou https://.",
                        "The URL must start with http:// or https://.",
                        "URL 必须以 http:// 或 https:// 开头。"
                    )
                    .into())
                }
            }
            CheckSpec::Internet { .. } => Ok(()),
            CheckSpec::Route { host } => empty(host, tr!("o destino", "the target", "目标")),
        }
    }
}

/// Limites para "atenção" e "crítico" (latência em ms, perda em %).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    pub warn_ms: f64,
    pub crit_ms: f64,
    pub warn_loss: f64,
    pub crit_loss: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        // Recomendação para voz (ITU-T G.114 e prática de campo)
        Self { warn_ms: 150.0, crit_ms: 250.0, warn_loss: 1.0, crit_loss: 5.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Segundos entre verificações (0 = padrão do tipo).
    #[serde(default)]
    pub interval_s: u32,
    pub check: CheckSpec,
    #[serde(default)]
    pub thresholds: Thresholds,
}

fn yes() -> bool {
    true
}

impl Target {
    pub fn interval(&self) -> u32 {
        if self.interval_s == 0 {
            self.check.default_interval()
        } else {
            self.interval_s.clamp(5, 86_400)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alerts {
    /// URL do webhook (n8n, Make, Zapier…). Vazio = desligado.
    #[serde(default)]
    pub webhook_url: String,
    /// Notificação na área de trabalho (mostrada pelo app).
    #[serde(default = "yes")]
    pub desktop: bool,
    /// Verificações seguidas com falha antes de alertar.
    #[serde(default = "three")]
    pub fail_after: u32,
    /// Verificações seguidas boas antes de dar como normalizado.
    #[serde(default = "two")]
    pub recover_after: u32,
    /// Alertar certificado com menos de N dias.
    #[serde(default = "fifteen")]
    pub cert_warn_days: u32,
    /// Também alertar "atenção" (não só "crítico").
    #[serde(default = "yes")]
    pub warnings: bool,
    #[serde(default)]
    pub email: Email,
}

/// E-mail por SMTP: alertas (agrupados) e relatório diário.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Email {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub host: String,
    #[serde(default = "smtp_port")]
    pub port: u16,
    /// "starttls" (587), "tls" (465) ou "none" (25, só rede interna).
    #[serde(default = "starttls")]
    pub security: String,
    #[serde(default)]
    pub user: String,
    /// Fica em `secrets.json`.
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub from: String,
    /// Destinatários separados por vírgula.
    #[serde(default)]
    pub to: String,
    /// Resumo das últimas 24 h todo dia.
    #[serde(default)]
    pub daily_report: bool,
    #[serde(default = "eight")]
    pub report_hour: u8,
    /// Fuso do técnico em minutos a leste de UTC (Brasília = -180); a tela preenche.
    #[serde(default = "brt")]
    pub tz_offset_min: i32,
}

fn smtp_port() -> u16 {
    587
}
fn starttls() -> String {
    "starttls".into()
}
fn eight() -> u8 {
    8
}
fn brt() -> i32 {
    -180
}

impl Default for Email {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 587,
            security: starttls(),
            user: String::new(),
            password: String::new(),
            from: String::new(),
            to: String::new(),
            daily_report: false,
            report_hour: 8,
            tz_offset_min: -180,
        }
    }
}

impl Email {
    pub fn recipients(&self) -> Vec<String> {
        self.to
            .split([',', ';', ' ', '\n'])
            .map(str::trim)
            .filter(|s| s.contains('@'))
            .map(String::from)
            .collect()
    }
    fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if self.host.trim().is_empty() {
            return Err(tr!(
                "E-mail: informe o servidor SMTP.",
                "Email: enter the SMTP server.",
                "邮件：请填写 SMTP 服务器。"
            )
            .into());
        }
        if !self.from.contains('@') {
            return Err(tr!(
                "E-mail: informe o remetente (ex.: monitor@suaempresa.com.br).",
                "Email: enter the sender (e.g. monitor@yourcompany.com).",
                "邮件：请填写发件人（例如 monitor@yourcompany.com）。"
            )
            .into());
        }
        if self.recipients().is_empty() {
            return Err(tr!(
                "E-mail: informe ao menos um destinatário.",
                "Email: enter at least one recipient.",
                "邮件：请至少填写一个收件人。"
            )
            .into());
        }
        if !["starttls", "tls", "none"].contains(&self.security.as_str()) {
            return Err(tr!(
                "E-mail: segurança inválida.",
                "Email: invalid security.",
                "邮件：安全设置无效。"
            )
            .into());
        }
        Ok(())
    }
}

fn three() -> u32 {
    3
}
fn two() -> u32 {
    2
}
fn fifteen() -> u32 {
    15
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            webhook_url: String::new(),
            desktop: true,
            fail_after: 3,
            recover_after: 2,
            cert_warn_days: 15,
            warnings: true,
            email: Email::default(),
        }
    }
}

/// PABX Yeastar P-Series acompanhado pela API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pbx {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    /// "pabx.cliente.com.br", "https://10.0.0.5:8088"…
    pub url: String,
    pub client_id: String,
    /// Fica em `secrets.json`.
    #[serde(default)]
    pub client_secret: String,
    /// Aceitar o certificado próprio (autoassinado) do PABX.
    #[serde(default)]
    pub insecure_tls: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Ramais cujo telefone SIP deve alertar quando desregistrar.
    #[serde(default)]
    pub watch: Vec<String>,
    /// Alertar queda de tronco.
    #[serde(default = "yes")]
    pub alert_trunks: bool,
    /// O que acompanhar neste PABX.
    #[serde(default)]
    pub checks: PbxChecks,
}

/// Monitoramento escolhido para um PABX: infraestrutura da VM e seleção de troncos/ramais.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbxChecks {
    /// IP ou nome da VM para ping/rota (vazio = o host do endereço da API).
    #[serde(default)]
    pub vm_host: String,
    /// Ping na VM (latência, perda, jitter, MOS).
    #[serde(default = "yes")]
    pub ping: bool,
    /// Rota até a VM (MTR a cada 5 min; avisa se o caminho mudar).
    #[serde(default = "yes")]
    pub route: bool,
    /// Portal web/API (HTTPS) respondendo e certificado.
    #[serde(default = "yes")]
    pub web: bool,
    /// Serviço SIP do PABX respondendo (OPTIONS).
    #[serde(default = "yes")]
    pub sip: bool,
    #[serde(default)]
    pub sip_transport: Transport,
    /// 0 = padrão do transporte (5060/5061).
    #[serde(default)]
    pub sip_port: u16,
    /// true = todos os troncos; false = só os de `trunks`.
    #[serde(default = "yes")]
    pub trunks_all: bool,
    #[serde(default)]
    pub trunks: Vec<String>,
    /// Ramal vigiado conta como registrado com qualquer aparelho (Linkus também), não só telefone SIP.
    #[serde(default)]
    pub ext_any_device: bool,
    #[serde(default)]
    pub thresholds: Thresholds,
}

impl Default for PbxChecks {
    fn default() -> Self {
        Self {
            vm_host: String::new(),
            ping: true,
            route: true,
            web: true,
            sip: true,
            sip_transport: Transport::Udp,
            sip_port: 0,
            trunks_all: true,
            trunks: vec![],
            ext_any_device: false,
            thresholds: Thresholds::default(),
        }
    }
}

impl Pbx {
    /// Host e porta do endereço da API.
    pub fn api_host_port(&self) -> (String, u16) {
        let base = crate::yeastar::base_url(&self.url);
        let rest = base.split("://").nth(1).unwrap_or("").to_string();
        let https = base.starts_with("https");
        match rest.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().unwrap_or(if https { 443 } else { 80 })),
            None => (rest, if https { 443 } else { 80 }),
        }
    }

    pub fn vm_host(&self) -> String {
        let h = self.checks.vm_host.trim();
        if h.is_empty() {
            self.api_host_port().0
        } else {
            h.to_string()
        }
    }

    /// Este tronco está selecionado para monitorar?
    pub fn watches_trunk(&self, name: &str) -> bool {
        self.alert_trunks && (self.checks.trunks_all || self.checks.trunks.iter().any(|t| t == name))
    }

    /// Verificações de infraestrutura geradas para este PABX (rodam no agendador do Monitor).
    pub fn derived_targets(&self) -> Vec<Target> {
        if !self.enabled {
            return vec![];
        }
        let c = &self.checks;
        let vm = self.vm_host();
        let group = if self.group.trim().is_empty() { self.name.clone() } else { self.group.clone() };
        let mk = |key: &str, label: &str, check: CheckSpec, interval_s: u32| Target {
            id: format!("pbx:{}:{key}", self.id),
            name: format!("{} · {label}", self.name),
            group: group.clone(),
            enabled: true,
            interval_s,
            check,
            thresholds: c.thresholds,
        };
        let mut v = Vec::new();
        if c.ping {
            v.push(mk(
                "vm",
                tr!("VM (ping)", "VM (ping)", "虚拟机（ping）"),
                CheckSpec::Ping { host: vm.clone() },
                30,
            ));
        }
        if c.route {
            v.push(mk(
                "rota",
                tr!("Rota até a VM", "Route to the VM", "到虚拟机的路由"),
                CheckSpec::Route { host: vm.clone() },
                300,
            ));
        }
        if c.web {
            let (h, p) = self.api_host_port();
            let tls = crate::yeastar::base_url(&self.url).starts_with("https");
            v.push(mk(
                "web",
                tr!("Portal web/API", "Web portal/API", "网页门户/API"),
                CheckSpec::Tcp { host: h, port: p, tls },
                60,
            ));
        }
        if c.sip {
            let port = if c.sip_port == 0 { c.sip_transport.default_port() } else { c.sip_port };
            v.push(mk(
                "sip",
                &format!("SIP {}", c.sip_transport.name()),
                CheckSpec::Sip { server: format!("{vm}:{port}"), transport: c.sip_transport },
                30,
            ));
        }
        v
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub pbx: Vec<Pbx>,
    #[serde(default)]
    pub alerts: Alerts,
    #[serde(default = "thirty")]
    pub retention_days: u32,
}

fn thirty() -> u32 {
    30
}

impl Default for Config {
    fn default() -> Self {
        Self { targets: Vec::new(), pbx: Vec::new(), alerts: Alerts::default(), retention_days: 30 }
    }
}

fn new_id() -> String {
    format!("t{}", comunic_core::net::sip::rand_token(10))
}

impl Config {
    /// Itens do Monitor mais as verificações geradas pelos PABX Yeastar.
    pub fn all_targets(&self) -> Vec<Target> {
        let mut v = self.targets.clone();
        v.extend(self.pbx.iter().flat_map(Pbx::derived_targets));
        v
    }

    /// Lê `config.json` e junta as senhas de `secrets.json`.
    pub fn load(dir: &Path) -> Config {
        let mut c: Config = read_json_or_backup(&dir.join("config.json"));
        let secrets: HashMap<String, String> = read_json_or_backup(&dir.join("secrets.json"));
        for t in &mut c.targets {
            if let CheckSpec::Register { password, .. } = &mut t.check {
                *password = secrets.get(&t.id).cloned().unwrap_or_default();
            }
        }
        c.alerts.email.password = secrets.get(SMTP_KEY).cloned().unwrap_or_default();
        for p in &mut c.pbx {
            p.client_secret = secrets.get(&pbx_key(&p.id)).cloned().unwrap_or_default();
        }
        c
    }

    /// Grava separando as senhas.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut public = self.clone();
        let mut secrets = HashMap::new();
        for t in &mut public.targets {
            if let CheckSpec::Register { password, .. } = &mut t.check {
                if !password.is_empty() {
                    secrets.insert(t.id.clone(), std::mem::take(password));
                }
            }
        }
        for p in &mut public.pbx {
            let s = std::mem::take(&mut p.client_secret);
            if !s.is_empty() {
                secrets.insert(pbx_key(&p.id), s);
            }
        }
        let smtp = std::mem::take(&mut public.alerts.email.password);
        if !smtp.is_empty() {
            secrets.insert(SMTP_KEY.to_string(), smtp);
        }
        write_atomic(
            &dir.join("config.json"),
            &serde_json::to_vec_pretty(&public).map_err(|e| e.to_string())?,
        )?;
        let sp = dir.join("secrets.json");
        write_atomic(&sp, &serde_json::to_vec(&secrets).map_err(|e| e.to_string())?)?;
        restrict(&sp);
        Ok(())
    }

    /// Cópia para a API: senhas trocadas pela máscara.
    pub fn masked(&self) -> Config {
        let mut c = self.clone();
        for t in &mut c.targets {
            if let CheckSpec::Register { password, .. } = &mut t.check {
                if !password.is_empty() {
                    *password = MASK.into();
                }
            }
        }
        if !c.alerts.email.password.is_empty() {
            c.alerts.email.password = MASK.into();
        }
        for p in &mut c.pbx {
            if !p.client_secret.is_empty() {
                p.client_secret = MASK.into();
            }
        }
        c
    }

    /// Aceita uma configuração vinda da tela: valida, gera ids e recupera senhas mascaradas.
    pub fn accept(mut new: Config, old: &Config) -> Result<Config, String> {
        new.retention_days = new.retention_days.clamp(1, 365);
        new.alerts.fail_after = new.alerts.fail_after.clamp(1, 20);
        new.alerts.recover_after = new.alerts.recover_after.clamp(1, 20);
        let url = new.alerts.webhook_url.trim().to_string();
        if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(tr!(
                "O webhook precisa começar com http:// ou https://.",
                "The webhook must start with http:// or https://.",
                "Webhook 必须以 http:// 或 https:// 开头。"
            )
            .into());
        }
        new.alerts.webhook_url = url;
        if new.alerts.email.password == MASK {
            new.alerts.email.password = old.alerts.email.password.clone();
        }
        new.alerts.email.report_hour = new.alerts.email.report_hour.min(23);
        new.alerts.email.tz_offset_min = new.alerts.email.tz_offset_min.clamp(-720, 840);
        for s in [&mut new.alerts.email.host, &mut new.alerts.email.from, &mut new.alerts.email.user] {
            *s = s.trim().to_string();
        }
        // Itens já salvos e não alterados não travam o salvamento (só o que mudou é validado):
        // assim um item antigo com problema não impede adicionar ou remover outros.
        if new.alerts.email != old.alerts.email {
            new.alerts.email.validate()?;
        }
        if new.pbx.len() > 100 {
            return Err(tr!("Máximo de 100 PABX.", "Maximum of 100 PBXs.", "最多 100 台 PBX。").into());
        }
        for p in &mut new.pbx {
            p.name = p.name.trim().to_string();
            p.url = p.url.trim().to_string();
            p.client_id = p.client_id.trim().to_string();
            if p.client_secret == MASK {
                p.client_secret = old
                    .pbx
                    .iter()
                    .find(|o| o.id == p.id)
                    .map(|o| o.client_secret.clone())
                    .unwrap_or_default();
            }
            if old.pbx.contains(p) {
                continue;
            }
            if p.url.is_empty() {
                return Err(trf!(
                    "{}: informe o endereço do PABX.",
                    "{}: enter the PBX address.",
                    "{}：请填写 PBX 地址。",
                    if p.name.is_empty() { tr!("Novo PABX", "New PBX", "新 PBX") } else { &p.name }
                ));
            }
            if p.name.is_empty() {
                p.name = p.url.clone();
            }
            if p.client_id.is_empty() {
                return Err(trf!(
                    "{}: informe o Client ID (Integrações → API no PABX).",
                    "{}: enter the Client ID (Integrations → API on the PBX).",
                    "{}：请填写 Client ID（PBX 上的 集成 → API）。",
                    p.name
                ));
            }
            if p.id.is_empty() || !p.id.chars().all(|c| c.is_ascii_alphanumeric()) {
                p.id = format!("p{}", comunic_core::net::sip::rand_token(10));
            }
            if p.client_secret.is_empty() {
                return Err(trf!(
                    "{}: informe o Client Secret.",
                    "{}: enter the Client Secret.",
                    "{}：请填写 Client Secret。",
                    p.name
                ));
            }
            p.watch = p.watch.iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
            p.watch.sort();
            p.watch.dedup();
            p.checks.vm_host = p.checks.vm_host.trim().to_string();
            p.checks.trunks.retain(|t| !t.trim().is_empty());
        }
        if new.targets.len() > 200 {
            return Err(tr!(
                "Máximo de 200 itens monitorados.",
                "Maximum of 200 monitored items.",
                "最多监控 200 项。"
            )
            .into());
        }
        for t in &mut new.targets {
            t.name = t.name.trim().to_string();
            if t.name.is_empty() {
                t.name = t.check.address();
            }
            if !old.targets.contains(t) {
                t.check
                    .validate()
                    .map_err(|e| if t.name.is_empty() { e } else { format!("{}: {e}", t.name) })?;
            }
            if t.id.is_empty() || !t.id.chars().all(|c| c.is_ascii_alphanumeric()) {
                t.id = new_id();
            }
            if let CheckSpec::Register { password, .. } = &mut t.check {
                if password == MASK {
                    *password = old
                        .targets
                        .iter()
                        .find(|o| o.id == t.id)
                        .and_then(|o| match &o.check {
                            CheckSpec::Register { password, .. } => Some(password.clone()),
                            _ => None,
                        })
                        .unwrap_or_default();
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for t in &mut new.targets {
            if !seen.insert(t.id.clone()) {
                t.id = new_id();
            }
        }
        Ok(new)
    }
}

fn write_atomic(p: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| {
        trf!("não foi possível gravar {}: {e}", "could not write {}: {e}", "无法写入 {}：{e}", p.display())
    })?;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

/// Lê um JSON de configuração. Arquivo ilegível (corrompido, editado à mão) é guardado ao lado
/// como `.corrompido-<data>` e registrado no log — sem isso o próximo salvamento apagaria tudo.
pub fn read_json_or_backup<T: serde::de::DeserializeOwned + Default>(p: &Path) -> T {
    let bytes = match std::fs::read(p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            log::error!("não foi possível ler {}: {e}", p.display());
            return T::default();
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => {
            let bak = p.with_extension(format!("json.corrompido-{}", crate::engine::now()));
            let _ = std::fs::copy(p, &bak);
            log::error!("{} ilegível ({e}); cópia guardada em {}", p.display(), bak.display());
            T::default()
        }
    }
}

/// Só o dono lê o arquivo de senhas.
fn restrict(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
    }
    // No Windows a pasta de dados (AppData) já é só do usuário. Trocar as permissões do arquivo
    // (icacls) piscava uma janela de console e, com o app aberto como administrador uma vez,
    // deixava o arquivo ilegível para o usuário comum — as senhas "sumiam".
    #[cfg(not(unix))]
    let _ = p;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_split_and_masked() {
        let dir = std::env::temp_dir().join(format!("cvt-mon-cfg-{}", std::process::id()));
        let reg = CheckSpec::Register {
            server: "pabx".into(),
            transport: Transport::Udp,
            user: "100".into(),
            auth_user: String::new(),
            domain: String::new(),
            password: "segredo".into(),
        };
        let c = Config::accept(
            Config {
                targets: vec![Target {
                    id: String::new(),
                    name: "".into(),
                    group: "".into(),
                    enabled: true,
                    interval_s: 0,
                    check: reg,
                    thresholds: Thresholds::default(),
                }],
                ..Default::default()
            },
            &Config::default(),
        )
        .unwrap();
        assert!(!c.targets[0].id.is_empty());
        assert_eq!(c.targets[0].name, "100@pabx · UDP");
        c.save(&dir).unwrap();
        let on_disk = std::fs::read_to_string(dir.join("config.json")).unwrap();
        assert!(!on_disk.contains("segredo"));
        let back = Config::load(&dir);
        assert_eq!(back, c);
        // a tela devolve a máscara: mantém a senha
        let again = Config::accept(back.masked(), &back).unwrap();
        assert_eq!(again, c);
        // senha do SMTP também fica fora do config.json
        let mut e = again.clone();
        e.alerts.email = Email {
            enabled: true,
            host: "smtp.x.com".into(),
            password: "smtp-segredo".into(),
            from: "m@x.com".into(),
            to: "a@x.com, b@x.com".into(),
            ..Default::default()
        };
        let e = Config::accept(e, &again).unwrap();
        e.save(&dir).unwrap();
        assert!(!std::fs::read_to_string(dir.join("config.json")).unwrap().contains("smtp-segredo"));
        let back = Config::load(&dir);
        assert_eq!(back.alerts.email.password, "smtp-segredo");
        assert_eq!(back.masked().alerts.email.password, MASK);
        assert_eq!(back.alerts.email.recipients().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates() {
        let t = Target {
            id: "x".into(),
            name: "Site".into(),
            group: "".into(),
            enabled: true,
            interval_s: 1,
            check: CheckSpec::Http { url: "site.com".into(), expect: None },
            thresholds: Thresholds::default(),
        };
        assert!(Config::accept(
            Config { targets: vec![t.clone()], ..Default::default() },
            &Config::default()
        )
        .is_err());
        assert_eq!(t.interval(), 5);
    }
}

#[cfg(test)]
mod accept_tests {
    use super::*;

    /// Um item antigo inválido (ex.: PABX que perdeu o secret) não impede adicionar nem remover outros.
    #[test]
    fn unchanged_bad_items_do_not_block() {
        let mut old = Config::default();
        old.targets.push(Target {
            id: "tvelho".into(),
            name: "velho".into(),
            group: String::new(),
            enabled: true,
            interval_s: 30,
            check: CheckSpec::Ping { host: String::new() },
            thresholds: Default::default(),
        });
        let mut new = old.clone();
        let mut t = old.targets[0].clone();
        t.id = String::new();
        t.name = "novo".into();
        t.check = CheckSpec::Ping { host: "1.1.1.1".into() };
        new.targets.push(t);
        let c = Config::accept(new, &old).expect("deve aceitar");
        assert_eq!(c.targets.len(), 2);
        // e o item novo continua sendo validado
        let mut bad = c.clone();
        let mut t2 = c.targets[1].clone();
        t2.id = String::new();
        t2.check = CheckSpec::Ping { host: String::new() };
        bad.targets.push(t2);
        assert!(Config::accept(bad, &c).is_err());
    }
}
