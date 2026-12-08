//! O discador: contas, chamadas, histórico e contatos. A interface (Tauri) chama estes métodos e
//! recebe `PhoneEvent` pelo callback.

use comunic_core::{tr, trf};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::audio::{AudioIo, DeviceAudio};
use crate::config::{AccountConfig, PhoneConfig};
use crate::media::{Engine, MediaEvent, MediaStats, MediaStream, Tone};
use crate::ua::{Cmd, Worker};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    /// INVITE enviado.
    Dialing,
    /// O destino está tocando.
    Ringing,
    /// Áudio antecipado (183): mensagem da operadora, música.
    Early,
    /// Chamada recebida tocando.
    Incoming,
    Connected,
    Ended,
}

#[derive(Debug, Clone, Serialize)]
pub struct CallView {
    pub id: String,
    pub account: String,
    pub account_label: String,
    pub outgoing: bool,
    pub number: String,
    pub name: Option<String>,
    pub uri: String,
    pub state: CallState,
    /// Em espera por nós.
    pub held: bool,
    /// O outro lado nos pôs em espera.
    pub remote_held: bool,
    pub muted: bool,
    pub conference: bool,
    pub codec: Option<String>,
    pub srtp: bool,
    pub tls: bool,
    pub started: i64,
    pub connected: Option<i64>,
    pub reason: Option<String>,
    /// atendida, perdida, recusada, ocupado, cancelada, falhou, transferida, nao_atendida, atendida_outro
    pub result: String,
    pub transfer: Option<String>,
    pub voicemail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountView {
    pub id: String,
    pub label: String,
    pub user: String,
    pub server: String,
    pub transport: String,
    /// connecting, registering, registered, failed, no_register, disabled
    pub state: String,
    pub detail: String,
    pub public: Option<String>,
    pub tls_verified: Option<bool>,
    pub mwi_new: u32,
    pub mwi_old: u32,
    pub voicemail: String,
    pub is_default: bool,
    pub dnd: bool,
    /// Para onde a conta conecta de fato: "200.1.2.3:5060 UDP (DNS SRV)".
    pub address: Option<String>,
    /// O PABX não responde na porta configurada, mas respondeu nesta.
    pub suggestion: Option<comunic_core::voip::discover::Found>,
}

/// Endereço efetivo e porta sugerida de uma conta (vão junto com o estado).
#[derive(Debug, Clone, Default)]
pub struct Reach {
    pub address: Option<String>,
    pub suggestion: Option<comunic_core::voip::discover::Found>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceLine {
    pub t: i64,
    pub dir: &'static str,
    pub summary: String,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub account: String,
    pub account_label: String,
    pub outgoing: bool,
    pub number: String,
    #[serde(default)]
    pub name: Option<String>,
    pub started: i64,
    #[serde(default)]
    pub connected: Option<i64>,
    pub ended: i64,
    pub duration_s: u64,
    pub result: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub codec: Option<String>,
    #[serde(default)]
    pub mos: Option<f64>,
    #[serde(default)]
    pub srtp: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Contact {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub number: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PhoneEvent {
    Accounts {
        accounts: Vec<AccountView>,
    },
    Call {
        call: CallView,
    },
    Dtmf {
        call: String,
        key: char,
    },
    Stats {
        call: String,
        stats: MediaStats,
        level: f32,
    },
    History,
    /// Aviso para mostrar na tela (level: info, warning, error).
    Notice {
        level: String,
        text: String,
    },
}

type Emit = Box<dyn Fn(PhoneEvent) + Send + Sync>;

pub(crate) struct Shared {
    pub engine: Engine,
    emit: Emit,
    calls: Mutex<BTreeMap<String, CallView>>,
    media: Mutex<HashMap<String, Arc<MediaStream>>>,
    accounts: Mutex<BTreeMap<String, AccountView>>,
    history: Mutex<Vec<HistoryEntry>>,
    traces: Mutex<HashMap<String, VecDeque<TraceLine>>>,
    config: Mutex<PhoneConfig>,
    workers: Mutex<HashMap<String, Sender<Cmd>>>,
    /// Chamada pedida e ainda não publicada pela conta (desligar logo depois de discar).
    dialing: Mutex<HashMap<String, String>>,
    dir: PathBuf,
    next: AtomicU64,
}

const HISTORY_MAX: usize = 2000;
const TRACE_MAX: usize = 500;

impl Shared {
    pub fn config(&self) -> PhoneConfig {
        self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn next_call_id(&self) -> String {
        format!("c{}", self.next.fetch_add(1, Ordering::Relaxed))
    }

    pub fn notice(&self, level: &str, text: &str) {
        match level {
            "error" => log::error!("{text}"),
            "warning" => log::warn!("{text}"),
            _ => {}
        }
        (self.emit)(PhoneEvent::Notice { level: level.into(), text: text.into() });
    }

    fn emit_accounts(&self) {
        let accounts = self
            .accounts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        (self.emit)(PhoneEvent::Accounts { accounts });
    }

    pub fn account_state(
        &self,
        cfg: &AccountConfig,
        state: &str,
        detail: &str,
        public: Option<String>,
        tls_verified: Option<bool>,
        reach: Reach,
    ) {
        let default =
            self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).default_account.clone();
        {
            let mut a = self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let prev = a.get(&cfg.id).map(|v| (v.mwi_new, v.mwi_old)).unwrap_or((0, 0));
            let changed = a.get(&cfg.id).is_none_or(|v| v.state != state || v.detail != detail);
            if changed && state == "failed" {
                log::warn!("conta {}: {detail}", cfg.title());
            }
            a.insert(
                cfg.id.clone(),
                AccountView {
                    id: cfg.id.clone(),
                    label: cfg.title(),
                    user: cfg.user.clone(),
                    server: cfg.server.clone(),
                    transport: cfg.transport.name().into(),
                    state: state.into(),
                    detail: detail.into(),
                    public,
                    tls_verified,
                    mwi_new: prev.0,
                    mwi_old: prev.1,
                    voicemail: cfg.voicemail.clone(),
                    is_default: default.as_deref() == Some(&cfg.id),
                    dnd: cfg.dnd,
                    address: reach.address,
                    suggestion: reach.suggestion,
                },
            );
        }
        self.emit_accounts();
    }

    pub fn account_removed(&self, id: &str) {
        self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(id);
        self.emit_accounts();
    }

    pub fn mwi(&self, account: &str, new: u32, old: u32) {
        if let Some(a) =
            self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_mut(account)
        {
            a.mwi_new = new;
            a.mwi_old = old;
        }
        self.emit_accounts();
    }

    pub fn trace(&self, account: &str, dir: &'static str, raw: &str) {
        let line =
            TraceLine { t: now_ms(), dir, summary: comunic_core::voip::summarize(raw), raw: raw.to_string() };
        let mut t = self.traces.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let q = t.entry(account.to_string()).or_default();
        q.push_back(line);
        while q.len() > TRACE_MAX {
            q.pop_front();
        }
    }

    pub fn dtmf(&self, call: &str, key: char) {
        (self.emit)(PhoneEvent::Dtmf { call: call.into(), key });
    }

    pub fn media_add(&self, call: &str, s: Arc<MediaStream>) {
        self.media.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(call.into(), s);
    }

    pub fn media_remove(&self, call: &str) {
        self.media.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(call);
    }

    pub fn has_active_calls(&self) -> bool {
        !self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    pub fn call_update(&self, v: CallView) {
        self.dialing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&v.id);
        self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(v.id.clone(), v.clone());
        (self.emit)(PhoneEvent::Call { call: v });
        self.refresh_tones();
    }

    pub fn call_ended(&self, v: CallView, mos: Option<f64>) {
        self.dialing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&v.id);
        if v.result == "falhou" {
            log::warn!(
                "chamada {} {} falhou: {}",
                if v.outgoing { "para" } else { "de" },
                v.number,
                v.reason.clone().unwrap_or_default()
            );
        }
        self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&v.id);
        let ended = now_ms();
        let entry = HistoryEntry {
            id: format!("{}-{}", v.started, v.id),
            account: v.account.clone(),
            account_label: v.account_label.clone(),
            outgoing: v.outgoing,
            number: v.number.clone(),
            name: v.name.clone(),
            started: v.started,
            connected: v.connected,
            ended,
            duration_s: v.connected.map(|c| ((ended - c).max(0) / 1000) as u64).unwrap_or(0),
            result: v.result.clone(),
            reason: v.reason.clone(),
            codec: v.codec.clone(),
            mos,
            srtp: v.srtp,
        };
        (self.emit)(PhoneEvent::Call { call: v });
        self.add_history(entry);
        self.refresh_tones();
    }

    pub fn call_failed(&self, cfg: &AccountConfig, id: &str, target: &str, why: &str) {
        let now = now_ms();
        let v = CallView {
            id: id.into(),
            account: cfg.id.clone(),
            account_label: cfg.title(),
            outgoing: true,
            number: crate::sipmsg::user_of(target),
            name: None,
            uri: target.into(),
            state: CallState::Ended,
            held: false,
            remote_held: false,
            muted: false,
            conference: false,
            codec: None,
            srtp: false,
            tls: false,
            started: now,
            connected: None,
            reason: Some(why.into()),
            result: "falhou".into(),
            transfer: None,
            voicemail: cfg.voicemail.clone(),
        };
        self.call_ended(v, None);
    }

    pub fn history_missed(
        &self,
        cfg: &AccountConfig,
        number: &str,
        name: Option<String>,
        why: &str,
        result: &str,
    ) {
        let now = now_ms();
        self.add_history(HistoryEntry {
            id: format!("{now}-auto"),
            account: cfg.id.clone(),
            account_label: cfg.title(),
            outgoing: false,
            number: number.into(),
            name,
            started: now,
            connected: None,
            ended: now,
            duration_s: 0,
            result: result.into(),
            reason: Some(why.into()),
            codec: None,
            mos: None,
            srtp: false,
        });
    }

    fn add_history(&self, e: HistoryEntry) {
        {
            let mut h = self.history.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            h.insert(0, e);
            h.truncate(HISTORY_MAX);
            let _ = write_json(&self.dir.join("historico.json"), &*h);
        }
        (self.emit)(PhoneEvent::History);
    }

    /// Toque e bipe de chamada em espera conforme as chamadas.
    fn refresh_tones(&self) {
        let ring_on = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ring;
        let calls = self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let incoming = calls.values().any(|c| c.state == CallState::Incoming);
        let other = calls.values().any(|c| c.state != CallState::Incoming);
        drop(calls);
        let tone = match (incoming, other, ring_on) {
            (true, true, _) => Some(Tone::Waiting),
            (true, false, true) => Some(Tone::Ring),
            _ => None,
        };
        self.engine.tone("ring", tone, None);
    }

    fn worker_of(&self, call: &str) -> Option<Sender<Cmd>> {
        let acc = match self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(call) {
            Some(c) => c.account.clone(),
            None => self.dialing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(call)?.clone(),
        };
        self.workers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&acc).cloned()
    }

    fn send(&self, call: &str, cmd: Cmd) -> Result<(), String> {
        self.worker_of(call)
            .ok_or(tr!("chamada não encontrada", "call not found", "未找到通话"))?
            .send(cmd)
            .map_err(|_| tr!("conta parada", "account stopped", "账户已停止").to_string())
    }

    /// Esta chamada passa a ser a "em atendimento": as outras (fora da conferência) vão para espera.
    pub fn focus(&self, id: &str) {
        let others: Vec<(String, bool)> = self
            .calls
            .lock()
            .unwrap()
            .values()
            .filter(|c| c.id != id && c.state == CallState::Connected && !c.held)
            .map(|c| (c.id.clone(), c.conference))
            .collect();
        let target_conf = self
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .is_some_and(|c| c.conference);
        for (o, conf) in others {
            if conf && target_conf {
                continue;
            }
            let _ = self.send(&o, Cmd::Hold(o.clone(), true));
        }
    }
}

fn write_json<T: Serialize + ?Sized>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    crate::config::read_json_or_backup(path)
}

pub struct Phone {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    /// Áudio de teste (sem placa de som): não troca de dispositivo pela configuração.
    fixed_audio: bool,
}

fn device_audio(c: &PhoneConfig) -> Box<dyn AudioIo> {
    let mut d = DeviceAudio::new(c.input.clone(), c.output.clone());
    d.mic_gain = c.mic_gain.clamp(0.0, 4.0);
    d.speaker_gain = c.speaker_gain.clamp(0.0, 4.0);
    Box::new(d)
}

impl Phone {
    /// Sobe o discador com a configuração salva em `dir`. `audio` = None usa microfone e fone do
    /// computador.
    pub fn start(dir: &Path, audio: Option<Box<dyn AudioIo>>, emit: Emit) -> Arc<Phone> {
        let cfg = PhoneConfig::load(dir);
        let fixed_audio = audio.is_some();
        let audio = audio.unwrap_or_else(|| device_audio(&cfg));
        let (tx, rx) = channel::<MediaEvent>();
        let shared = Arc::new(Shared {
            engine: Engine::new(audio, tx),
            emit,
            calls: Mutex::default(),
            media: Mutex::default(),
            accounts: Mutex::default(),
            history: Mutex::new(read_json(&dir.join("historico.json"))),
            traces: Mutex::default(),
            config: Mutex::new(cfg.clone()),
            workers: Mutex::default(),
            dialing: Mutex::default(),
            dir: dir.to_path_buf(),
            next: AtomicU64::new(1),
        });
        let stop = Arc::new(AtomicBool::new(false));
        // eventos do motor de mídia
        let sh = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("phone-media-ev".into())
            .spawn(move || {
                for ev in rx {
                    match ev {
                        MediaEvent::Dtmf { stream, key } => {
                            let call = sh
                                .media
                                .lock()
                                .unwrap()
                                .iter()
                                .find(|(_, s)| s.id == stream)
                                .map(|(c, _)| c.clone());
                            if let Some(c) = call {
                                sh.dtmf(&c, key);
                            }
                        }
                        MediaEvent::AudioError(e) => {
                            sh.notice("error", &trf!("Áudio: {e}", "Audio: {e}", "音频：{e}"))
                        }
                    }
                }
            })
            .ok();
        // estatística a cada segundo
        let (sh, st) = (Arc::clone(&shared), Arc::clone(&stop));
        std::thread::Builder::new()
            .name("phone-stats".into())
            .spawn(move || {
                while !st.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(1));
                    let streams: Vec<(String, Arc<MediaStream>)> = sh
                        .media
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .iter()
                        .map(|(k, v)| (k.clone(), Arc::clone(v)))
                        .collect();
                    let level = sh.engine.level();
                    for (call, s) in streams {
                        (sh.emit)(PhoneEvent::Stats { call, stats: s.stats(), level });
                    }
                }
            })
            .ok();
        let p = Arc::new(Phone { shared, stop, fixed_audio });
        p.sync_workers(&cfg);
        p
    }

    fn sync_workers(&self, cfg: &PhoneConfig) {
        let mut w = self.shared.workers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let wanted: HashMap<&str, &AccountConfig> = cfg
            .accounts
            .iter()
            .filter(|a| a.enabled && !a.server.is_empty() && !a.user.is_empty())
            .map(|a| (a.id.as_str(), a))
            .collect();
        // removidas/desativadas
        let gone: Vec<String> = w.keys().filter(|k| !wanted.contains_key(k.as_str())).cloned().collect();
        for id in gone {
            if let Some(tx) = w.remove(&id) {
                let _ = tx.send(Cmd::Shutdown);
            }
        }
        for (id, a) in wanted {
            match w.get(id) {
                Some(tx) => {
                    let _ = tx.send(Cmd::Update(Box::new(a.clone())));
                }
                None => {
                    let (tx, rx) = channel();
                    let (sh, ac) = (Arc::clone(&self.shared), a.clone());
                    let _ = std::thread::Builder::new()
                        .name(format!("sip-{id}"))
                        .spawn(move || Worker::run(ac, sh, rx));
                    w.insert(id.to_string(), tx);
                }
            }
        }
        drop(w);
        // contas desativadas aparecem na lista
        for a in cfg.accounts.iter().filter(|a| !a.enabled) {
            self.shared.account_state(
                a,
                "disabled",
                tr!("Conta desativada", "Account disabled", "账户已停用"),
                None,
                None,
                Reach::default(),
            );
        }
    }

    pub fn config(&self) -> PhoneConfig {
        self.shared.config().masked()
    }

    pub fn set_config(&self, mut cfg: PhoneConfig) -> Result<PhoneConfig, String> {
        let old = self.shared.config();
        cfg.merge_secrets(&old);
        for a in &cfg.accounts {
            if a.server.trim().is_empty() || a.user.trim().is_empty() {
                return Err(tr!(
                    "Cada conta precisa de servidor e ramal.",
                    "Each account needs a server and an extension.",
                    "每个账户都需要服务器和分机。"
                )
                .into());
            }
        }
        cfg.save(&self.shared.dir)?;
        *self.shared.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = cfg.clone();
        let audio_changed = (cfg.input.clone(), cfg.output.clone(), cfg.mic_gain, cfg.speaker_gain)
            != (old.input.clone(), old.output.clone(), old.mic_gain, old.speaker_gain);
        if audio_changed && !self.fixed_audio {
            self.shared.engine.set_audio(device_audio(&cfg));
        }
        // contas removidas: some da lista na hora
        for a in &old.accounts {
            if !cfg.accounts.iter().any(|n| n.id == a.id) {
                self.shared.account_removed(&a.id);
            }
        }
        self.sync_workers(&cfg);
        Ok(cfg.masked())
    }

    pub fn accounts(&self) -> Vec<AccountView> {
        self.shared
            .accounts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    pub fn calls(&self) -> Vec<CallView> {
        self.shared
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    pub fn dial(&self, account: Option<&str>, target: &str) -> Result<String, String> {
        let target = target.trim();
        if target.is_empty() {
            return Err(tr!("Digite um número.", "Type a number.", "请输入号码。").into());
        }
        let cfg = self.shared.config();
        let acc = account
            .map(str::to_string)
            .or(cfg.default_account.clone())
            .or_else(|| cfg.accounts.iter().find(|a| a.enabled).map(|a| a.id.clone()))
            .ok_or(tr!(
                "Cadastre uma conta SIP para ligar.",
                "Add a SIP account to make calls.",
                "请添加 SIP 账户后再拨打。"
            ))?;
        let tx = self.shared.workers.lock().unwrap().get(&acc).cloned().ok_or(tr!(
            "Conta desativada ou inexistente.",
            "Account disabled or nonexistent.",
            "账户已停用或不存在。"
        ))?;
        let id = self.shared.next_call_id();
        // a chamada atual vai para espera
        self.shared.focus(&id);
        self.shared
            .dialing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id.clone(), acc.clone());
        tx.send(Cmd::Dial { call: id.clone(), target: target.to_string() })
            .map_err(|_| tr!("conta parada", "account stopped", "账户已停止").to_string())?;
        Ok(id)
    }

    pub fn answer(&self, id: &str) -> Result<(), String> {
        self.shared.focus(id);
        self.shared.send(id, Cmd::Answer(id.into()))
    }

    pub fn reject(&self, id: &str, busy: bool) -> Result<(), String> {
        self.shared.send(id, Cmd::Reject(id.into(), if busy { 486 } else { 603 }))
    }

    pub fn hangup(&self, id: &str) -> Result<(), String> {
        self.shared.send(id, Cmd::Hangup(id.into()))
    }

    pub fn hold(&self, id: &str, on: bool) -> Result<(), String> {
        if !on {
            self.shared.focus(id);
        }
        self.shared.send(id, Cmd::Hold(id.into(), on))
    }

    pub fn mute(&self, id: &str, on: bool) -> Result<(), String> {
        self.shared.send(id, Cmd::Mute(id.into(), on))
    }

    pub fn dtmf(&self, id: &str, keys: &str) -> Result<(), String> {
        self.shared.send(id, Cmd::Dtmf(id.into(), keys.into()))
    }

    /// Transferência cega para um número.
    pub fn transfer(&self, id: &str, target: &str) -> Result<(), String> {
        if target.trim().is_empty() {
            return Err(tr!(
                "Informe o número de destino.",
                "Enter the destination number.",
                "请填写目标号码。"
            )
            .into());
        }
        self.shared.send(id, Cmd::Transfer { call: id.into(), target: target.trim().into() })
    }

    /// Transferência assistida: liga `id` com `with` (a consulta) e sai da chamada.
    pub fn attended(&self, id: &str, with: &str) -> Result<(), String> {
        let calls = self.shared.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (a, b) = (
            calls.get(id).ok_or(tr!("chamada não encontrada", "call not found", "未找到通话"))?,
            calls.get(with).ok_or(tr!("chamada não encontrada", "call not found", "未找到通话"))?,
        );
        if a.account != b.account {
            return Err(tr!(
                "As duas chamadas precisam ser da mesma conta para a transferência assistida.",
                "Both calls must be on the same account for an attended transfer.",
                "协商转接要求两路通话属于同一账户。"
            )
            .into());
        }
        drop(calls);
        self.shared.send(id, Cmd::Attended { call: id.into(), with: with.into() })
    }

    /// Junta as chamadas numa conferência a 3 (mixada aqui no computador).
    pub fn conference(&self, ids: &[String]) -> Result<(), String> {
        if ids.len() < 2 {
            return Err(tr!(
                "Escolha ao menos duas chamadas atendidas.",
                "Choose at least two answered calls.",
                "请至少选择两路已接通的通话。"
            )
            .into());
        }
        for id in ids {
            let ok = self
                .shared
                .calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(id)
                .is_some_and(|c| c.state == CallState::Connected);
            if !ok {
                return Err(tr!(
                    "Todas as chamadas da conferência precisam estar atendidas.",
                    "All conference calls must be answered.",
                    "会议中的所有通话都必须已接通。"
                )
                .into());
            }
        }
        for id in ids {
            self.shared.send(id, Cmd::Conference(id.clone(), true))?;
        }
        Ok(())
    }

    /// Separa a chamada da conferência (fica em atendimento; as outras vão para espera).
    pub fn split(&self, id: &str) -> Result<(), String> {
        let members: Vec<String> = self
            .shared
            .calls
            .lock()
            .unwrap()
            .values()
            .filter(|c| c.conference)
            .map(|c| c.id.clone())
            .collect();
        for m in &members {
            self.shared.send(m, Cmd::Conference(m.clone(), false))?;
        }
        for m in members.iter().filter(|m| *m != id) {
            self.shared.send(m, Cmd::Hold(m.clone(), true))?;
        }
        Ok(())
    }

    pub fn reregister(&self, account: &str) -> Result<(), String> {
        let tx = self
            .shared
            .workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .cloned()
            .ok_or(tr!("conta não ativa", "account not active", "账户未启用"))?;
        tx.send(Cmd::Reregister).map_err(|_| tr!("conta parada", "account stopped", "账户已停止").to_string())
    }

    pub fn history(&self, limit: usize) -> Vec<HistoryEntry> {
        self.shared
            .history
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn clear_history(&self) -> Result<(), String> {
        let mut h = self.shared.history.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        h.clear();
        write_json(&self.shared.dir.join("historico.json"), &*h)
    }

    pub fn contacts(&self) -> Vec<Contact> {
        let mut v: Vec<Contact> = read_json(&self.shared.dir.join("contatos.json"));
        v.sort_by_key(|c| (!c.favorite, c.name.to_lowercase()));
        v
    }

    pub fn save_contact(&self, mut c: Contact) -> Result<Contact, String> {
        if c.name.trim().is_empty() || c.number.trim().is_empty() {
            return Err(tr!("Informe nome e número.", "Enter name and number.", "请填写姓名和号码。").into());
        }
        let mut v: Vec<Contact> = read_json(&self.shared.dir.join("contatos.json"));
        if c.id.is_empty() {
            c.id = format!("k{}", comunic_core::net::sip::rand_token(10));
        }
        match v.iter_mut().find(|x| x.id == c.id) {
            Some(x) => *x = c.clone(),
            None => v.push(c.clone()),
        }
        write_json(&self.shared.dir.join("contatos.json"), &v)?;
        Ok(c)
    }

    pub fn delete_contact(&self, id: &str) -> Result<(), String> {
        let mut v: Vec<Contact> = read_json(&self.shared.dir.join("contatos.json"));
        v.retain(|c| c.id != id);
        write_json(&self.shared.dir.join("contatos.json"), &v)
    }

    /// Procura em quais portas o PABX responde SIP (UDP, TCP e TLS).
    pub fn find_ports(&self, server: &str) -> Result<Vec<comunic_core::voip::discover::Found>, String> {
        use comunic_core::voip::transport::Transport;
        comunic_core::voip::discover::find_sip_ports(
            server,
            &[Transport::Udp, Transport::Tcp, Transport::Tls],
            Duration::from_millis(1500),
        )
    }

    pub fn trace(&self, account: &str) -> Vec<TraceLine> {
        self.shared
            .traces
            .lock()
            .unwrap()
            .get(account)
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_trace(&self, account: &str) {
        self.shared.traces.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(account);
    }

    /// Toca o toque por 2 s (testar o fone).
    pub fn test_speaker(&self) {
        self.shared.engine.tone("teste", Some(Tone::Ring), Some(Duration::from_millis(2500)));
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let w: Vec<Sender<Cmd>> = self
            .shared
            .workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain()
            .map(|(_, t)| t)
            .collect();
        for t in w {
            let _ = t.send(Cmd::Shutdown);
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.shutdown();
    }
}
