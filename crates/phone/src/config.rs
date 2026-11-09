//! Configuração do discador: contas (ramais), áudio e preferências. As senhas ficam em
//! `segredos.json`, separadas, e voltam mascaradas para a interface.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use comunic_core::voip::Transport;

use crate::codec::CodecId;

pub const MASK: &str = "••••••";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SrtpMode {
    /// Só RTP.
    #[default]
    Off,
    /// Oferece a chave mas aceita RTP comum.
    Optional,
    /// Exige SRTP (RTP/SAVP).
    Required,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DtmfMode {
    /// RFC 2833/4733 quando o PABX aceita, senão SIP INFO.
    #[default]
    Auto,
    Rfc2833,
    Info,
}

fn yes() -> bool {
    true
}
fn d_expires() -> u32 {
    300
}
pub fn default_codecs() -> Vec<CodecId> {
    vec![CodecId::G722, CodecId::Pcma, CodecId::Pcmu]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountConfig {
    pub id: String,
    /// Nome da conta na tela ("Comercial – 1001").
    #[serde(default)]
    pub label: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub server: String,
    /// Porta SIP do PABX. Vazio = porta padrão do transporte (5060/5061) ou o SRV do DNS.
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub domain: String,
    pub user: String,
    #[serde(default)]
    pub auth_user: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub transport: Transport,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub srtp: SrtpMode,
    #[serde(default = "default_codecs")]
    pub codecs: Vec<CodecId>,
    /// Registrar no PABX (sem registro, só faz chamadas).
    #[serde(default = "yes")]
    pub register: bool,
    #[serde(default = "d_expires")]
    pub expires: u32,
    #[serde(default)]
    pub dtmf: DtmfMode,
    /// Código da caixa postal (Yeastar: *2).
    #[serde(default)]
    pub voicemail: String,
    #[serde(default)]
    pub auto_answer: bool,
    /// Não perturbe: recusa chamadas recebidas.
    #[serde(default)]
    pub dnd: bool,
    /// PABX Yeastar (do Monitor) de onde vêm os contatos e a presença.
    #[serde(default)]
    pub pbx_id: Option<String>,
}

impl AccountConfig {
    pub fn auth_user(&self) -> &str {
        if self.auth_user.trim().is_empty() {
            self.user.trim()
        } else {
            self.auth_user.trim()
        }
    }
    /// Endereço para conectar: o servidor com a porta da conta (se informada).
    pub fn server_addr(&self) -> String {
        match self.port.filter(|p| *p > 0) {
            Some(p) => {
                let (host, _) = comunic_core::voip::transport::split_server(&self.server);
                format!("{host}:{p}")
            }
            None => self.server.trim().to_string(),
        }
    }
    pub fn title(&self) -> String {
        if self.label.trim().is_empty() {
            format!("{}@{}", self.user.trim(), self.server.trim())
        } else {
            self.label.trim().to_string()
        }
    }
    pub fn codecs(&self) -> Vec<CodecId> {
        if self.codecs.is_empty() {
            default_codecs()
        } else {
            self.codecs.clone()
        }
    }
}

fn d_ports() -> (u16, u16) {
    (10000, 20000)
}
fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PhoneConfig {
    #[serde(default)]
    pub accounts: Vec<AccountConfig>,
    /// Conta usada para ligar quando não se escolhe.
    #[serde(default)]
    pub default_account: Option<String>,
    #[serde(default)]
    pub input: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default = "one")]
    pub mic_gain: f32,
    #[serde(default = "one")]
    pub speaker_gain: f32,
    #[serde(default = "d_ports")]
    pub rtp_ports: (u16, u16),
    /// Chamada em espera: aceita uma segunda chamada durante outra.
    #[serde(default = "yes")]
    pub call_waiting: bool,
    /// Tocar ao receber chamada.
    #[serde(default = "yes")]
    pub ring: bool,
}

impl Default for PhoneConfig {
    fn default() -> Self {
        PhoneConfig {
            accounts: Vec::new(),
            default_account: None,
            input: None,
            output: None,
            mic_gain: 1.0,
            speaker_gain: 1.0,
            rtp_ports: d_ports(),
            call_waiting: true,
            ring: true,
        }
    }
}

/// JSON ilegível vira cópia `.corrompido-<data>` (e entrada no log) em vez de ser sobrescrito.
pub(crate) fn read_json_or_backup<T: serde::de::DeserializeOwned + Default>(p: &Path) -> T {
    let bytes = match std::fs::read(p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            log::error!("não foi possível ler {}: {e}", p.display());
            return T::default();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        let ts = crate::phone::now_ms() / 1000;
        let bak = p.with_extension(format!("json.corrompido-{ts}"));
        let _ = std::fs::copy(p, &bak);
        log::error!("{} ilegível ({e}); cópia guardada em {}", p.display(), bak.display());
        T::default()
    })
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

impl PhoneConfig {
    pub fn load(dir: &Path) -> PhoneConfig {
        let mut c: PhoneConfig = read_json_or_backup(&dir.join("config.json"));
        let secrets: HashMap<String, String> = read_json_or_backup(&dir.join("segredos.json"));
        for a in &mut c.accounts {
            a.password = secrets.get(&a.id).cloned().unwrap_or_default();
            // contas da 1.0.0 guardavam "pabx:5080" no servidor: a porta vai para o campo dela
            let (host, p) = comunic_core::voip::transport::split_server(&a.server);
            if let (Some(p), None) = (p, a.port) {
                a.port = Some(p);
                a.server = host;
            }
        }
        c
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut plain = self.clone();
        let mut secrets = HashMap::new();
        for a in &mut plain.accounts {
            let p = std::mem::take(&mut a.password);
            if !p.is_empty() {
                secrets.insert(a.id.clone(), p);
            }
        }
        write_atomic(
            &dir.join("config.json"),
            &serde_json::to_vec_pretty(&plain).map_err(|e| e.to_string())?,
        )?;
        let sp = dir.join("segredos.json");
        write_atomic(&sp, &serde_json::to_vec(&secrets).map_err(|e| e.to_string())?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&sp, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    /// Cópia para a interface: senhas mascaradas.
    pub fn masked(&self) -> PhoneConfig {
        let mut c = self.clone();
        for a in &mut c.accounts {
            if !a.password.is_empty() {
                a.password = MASK.into();
            }
        }
        c
    }

    /// Aplica o que veio da interface: senha mascarada = mantém a salva.
    pub fn merge_secrets(&mut self, old: &PhoneConfig) {
        for a in &mut self.accounts {
            if a.password == MASK {
                a.password = old
                    .accounts
                    .iter()
                    .find(|o| o.id == a.id)
                    .map(|o| o.password.clone())
                    .unwrap_or_default();
            }
            a.server = a.server.trim().to_string();
            // "pabx:5080" no campo do servidor vira a porta da conta
            let (host, p) = comunic_core::voip::transport::split_server(&a.server);
            if let Some(p) = p {
                if a.port.is_none() {
                    a.port = Some(p);
                }
                a.server = host;
            }
            if a.port == Some(0) {
                a.port = None;
            }
            a.user = a.user.trim().to_string();
            if a.id.trim().is_empty() {
                a.id = format!("a{}", comunic_core::net::sip::rand_token(8));
            }
        }
        if self.default_account.as_ref().is_none_or(|d| !self.accounts.iter().any(|a| &a.id == d)) {
            self.default_account = self.accounts.first().map(|a| a.id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_separate() {
        let dir = std::env::temp_dir().join(format!("phone-cfg-{}", std::process::id()));
        let mut c = PhoneConfig::default();
        c.accounts.push(AccountConfig {
            id: "a1".into(),
            label: String::new(),
            enabled: true,
            server: "pabx".into(),
            port: None,
            domain: String::new(),
            user: "1001".into(),
            auth_user: String::new(),
            password: "segredo".into(),
            transport: Transport::Udp,
            display_name: String::new(),
            srtp: SrtpMode::Off,
            codecs: default_codecs(),
            register: true,
            expires: 300,
            dtmf: DtmfMode::Auto,
            voicemail: String::new(),
            auto_answer: false,
            dnd: false,
            pbx_id: None,
        });
        c.save(&dir).unwrap();
        let txt = std::fs::read_to_string(dir.join("config.json")).unwrap();
        assert!(!txt.contains("segredo"));
        let back = PhoneConfig::load(&dir);
        assert_eq!(back.accounts[0].password, "segredo");
        let mut ui = back.masked();
        assert_eq!(ui.accounts[0].password, MASK);
        ui.merge_secrets(&back);
        assert_eq!(ui.accounts[0].password, "segredo");
        let _ = std::fs::remove_dir_all(dir);
    }
}
