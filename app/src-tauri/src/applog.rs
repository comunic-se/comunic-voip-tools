//! Log de erros do aplicativo: tudo que dá errado (no Rust, na interface, no discador e no
//! Monitor) vai para `logs/comunic-AAAA-MM-DD.log` na pasta de dados do app, uma linha JSON por
//! registro. Guarda 14 dias. Gera um relatório pronto para colar no suporte.
//!
//! Nunca registra senhas: os textos passam por `scrub` antes de gravar.

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Manager};

const KEEP_DAYS: i64 = 14;
const MAX_FILE: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Instante em ms (UTC).
    pub t: i64,
    /// error, warn, info
    pub lvl: String,
    /// rust, ui, discador, monitor, yeastar, comando:<nome>, panic, sessao…
    pub src: String,
    pub msg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

struct Logger {
    dir: PathBuf,
    file: Mutex<Option<(i64, File)>>,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn day_of(ms: i64) -> i64 {
    ms.div_euclid(86_400_000)
}

fn day_name(day: i64) -> String {
    let (y, m, d) = comunic_monitor::alerts::civil(day);
    format!("comunic-{y:04}-{m:02}-{d:02}.log")
}

/// Tira senhas e segredos de qualquer texto antes de gravar: o valor depois de `senha=`,
/// `"password":`, `client_secret=`, `access_token=` etc. e as linhas `Authorization:` inteiras.
/// Frases como "senha recusada pelo PABX" ficam intactas (são o diagnóstico).
pub fn scrub(s: &str) -> String {
    const KEYS: [&str; 7] = ["password", "senha", "secret", "access_token", "refresh_token", "token", "pwd"];
    let mut out = String::with_capacity(s.len());
    for (n, line) in s.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let low = line.to_ascii_lowercase();
        let t = low.trim_start();
        if t.starts_with("authorization:") || t.starts_with("proxy-authorization:") {
            let i = low.find(':').unwrap_or(0);
            out.push_str(&line[..=i]);
            out.push_str(" [oculto]");
            continue;
        }
        let b = line.as_bytes();
        let mut i = 0;
        let mut cur = String::new();
        while i < b.len() {
            let hit = KEYS
                .iter()
                .find(|k| low[i..].starts_with(*k) && (i == 0 || !b[i - 1].is_ascii_alphanumeric()));
            if let Some(k) = hit {
                // pula o resto da palavra (ex.: client_secret, passwordHash), aspas e espaços
                let mut j = i + k.len();
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
                let mut k2 = j;
                while k2 < b.len() && matches!(b[k2], b'"' | b'\'' | b' ') {
                    k2 += 1;
                }
                if k2 < b.len() && (b[k2] == b'=' || b[k2] == b':') {
                    let mut v = k2 + 1;
                    while v < b.len() && matches!(b[v], b' ' | b'"' | b'\'') {
                        v += 1;
                    }
                    let mut e = v;
                    while e < b.len() && !matches!(b[e], b' ' | b'"' | b'\'' | b',' | b'&' | b';' | b'}') {
                        e += 1;
                    }
                    if e > v {
                        cur.push_str(&line[i..v]);
                        cur.push_str("[oculto]");
                        i = e;
                        continue;
                    }
                }
                cur.push_str(&line[i..j]);
                i = j;
                continue;
            }
            let ch = line[i..].chars().next().unwrap_or(' ');
            cur.push(ch);
            i += ch.len_utf8();
        }
        out.push_str(&cur);
    }
    out
}

impl Logger {
    fn write(&self, e: &Entry) {
        let day = day_of(e.t);
        let mut g = self.file.lock().unwrap_or_else(|p| p.into_inner());
        if g.as_ref().is_none_or(|(d, _)| *d != day) {
            let path = self.dir.join(day_name(day));
            if let Ok(f) = OpenOptions::new().create(true).append(true).open(&path) {
                *g = Some((day, f));
            }
        }
        if let Some((_, f)) = g.as_mut() {
            if f.metadata().map(|m| m.len() > MAX_FILE).unwrap_or(false) {
                return; // dia com erro em loop: não enche o disco
            }
            if let Ok(line) = serde_json::to_string(e) {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

/// Mesma mensagem repetida em menos de 1 min vira uma só (com a contagem na próxima).
static RECENT: OnceLock<Mutex<std::collections::HashMap<String, (i64, u32)>>> = OnceLock::new();

pub fn log(lvl: &str, src: &str, msg: &str, detail: Option<&str>) {
    let t = now_ms();
    let mut msg = scrub(msg);
    if lvl != "info" {
        let mut r = RECENT.get_or_init(Mutex::default).lock().unwrap_or_else(|p| p.into_inner());
        let key = format!("{src}|{msg}");
        match r.get_mut(&key) {
            Some((last, n)) if t - *last < 60_000 => {
                *n += 1;
                return;
            }
            Some((last, n)) => {
                if *n > 0 {
                    msg = format!("{msg} (repetiu {n}× no último minuto)");
                }
                *last = t;
                *n = 0;
            }
            None => {
                if r.len() > 500 {
                    r.clear();
                }
                r.insert(key, (t, 0));
            }
        }
    }
    let e = Entry {
        t,
        lvl: lvl.into(),
        src: src.into(),
        msg,
        detail: detail.map(scrub).filter(|d| !d.trim().is_empty()),
    };
    if let Some(l) = LOGGER.get() {
        l.write(&e);
    }
    if lvl == "error" {
        eprintln!("[{}] {}: {}", e.src, e.lvl, e.msg);
    }
}

/// Ponte do `log` (crates do discador e do Monitor) para o arquivo.
struct Bridge;

impl ::log::Log for Bridge {
    fn enabled(&self, m: &::log::Metadata) -> bool {
        m.level() <= ::log::Level::Info && m.target().starts_with("comunic")
    }
    fn log(&self, r: &::log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let lvl = match r.level() {
            ::log::Level::Error => "error",
            ::log::Level::Warn => "warn",
            _ => "info",
        };
        let src = match r.target().split("::").next().unwrap_or("rust").trim_start_matches("comunic_") {
            "phone" => "discador",
            other => other,
        };
        log(lvl, src, &r.args().to_string(), None);
    }
    fn flush(&self) {}
}

fn lock_path(dir: &Path) -> PathBuf {
    dir.join("sessao.lock")
}

/// Pasta dos logs. Em desenvolvimento (`pnpm tauri dev`) fica em `logs/` na raiz do projeto —
/// assim quem está desenvolvendo (e o Claude, pela pasta conectada) lê os erros direto dali.
/// No app instalado, na pasta de dados do usuário.
pub fn dir(app: &AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        if repo.join("Cargo.toml").exists() {
            return Ok(repo.canonicalize().unwrap_or(repo).join("logs"));
        }
    }
    app.path().app_data_dir().map(|d| d.join("logs")).map_err(|e| e.to_string())
}

/// Abre o log, apaga os antigos, instala o gancho de pânico e avisa se a última sessão caiu.
pub fn init(app: &AppHandle) {
    let Ok(dir) = dir(app) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let today = day_of(now_ms());
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            let old = (0..=KEEP_DAYS).all(|k| day_name(today - k) != name);
            if name.starts_with("comunic-") && name.ends_with(".log") && old {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    let crashed = lock_path(&dir).exists();
    let _ = LOGGER.set(Logger { dir: dir.clone(), file: Mutex::new(None) });
    // `set_logger` com estático funciona em qualquer versão do `log` (o `set_boxed_logger` exige a
    // feature `std`, desligada nas versões novas)
    static BRIDGE: Bridge = Bridge;
    let _ = ::log::set_logger(&BRIDGE).map(|_| ::log::set_max_level(::log::LevelFilter::Info));
    let version = app.package_info().version.to_string();
    log(
        "info",
        "sessao",
        &format!("Comunic - Voip Tools {version} iniciado"),
        Some(&format!("{} {} · {}", std::env::consts::OS, std::env::consts::ARCH, os_version())),
    );
    if crashed {
        // em desenvolvimento o `tauri dev` reinicia o app a cada alteração: não é queda
        let lvl = if cfg!(debug_assertions) { "info" } else { "error" };
        log(lvl, "sessao", "A sessão anterior terminou de forma inesperada (travou, foi encerrada à força ou o PC desligou).", None);
    }
    let _ = std::fs::write(lock_path(&dir), now_ms().to_string());
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current().name().unwrap_or("sem nome").to_string();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "pânico".into());
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        log("error", "panic", &format!("{msg} (thread {thread}, {loc})"), Some(&bt.to_string()));
        prev(info);
    }));
}

/// Saída normal: a próxima abertura não acusa queda.
pub fn clean_exit(app: &AppHandle) {
    log("info", "sessao", "App encerrado normalmente", None);
    if let Ok(dir) = dir(app) {
        let _ = std::fs::remove_file(lock_path(&dir));
    }
}

fn os_version() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(o) =
            std::process::Command::new("cmd").args(["/C", "ver"]).creation_flags(0x0800_0000).output()
        {
            // "Microsoft Windows [versão 10.0.26100.1]" vem na página de código do console:
            // fica só com o número (sem acentos quebrados)
            let txt = String::from_utf8_lossy(&o.stdout);
            let num: String = txt
                .split(|c: char| !(c.is_ascii_digit() || c == '.'))
                .filter(|p| p.matches('.').count() >= 2)
                .collect();
            if !num.is_empty() {
                return format!("Windows {num}");
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(s) = std::fs::read_to_string("/etc/os-release") {
            if let Some(l) = s.lines().find(|l| l.starts_with("PRETTY_NAME=")) {
                return l.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string();
            }
        }
    }
    String::new()
}

/// Registros dos últimos `days` dias, do mais novo para o mais velho.
fn read(days: i64, min: &str, limit: usize) -> Vec<Entry> {
    let Some(l) = LOGGER.get() else { return Vec::new() };
    let rank = |s: &str| match s {
        "error" => 2,
        "warn" => 1,
        _ => 0,
    };
    let min = rank(min);
    let today = day_of(now_ms());
    let mut out = Vec::new();
    for k in 0..days.max(1) {
        let Ok(f) = File::open(l.dir.join(day_name(today - k))) else { continue };
        let mut day: Vec<Entry> = BufReader::new(f)
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<Entry>(&line).ok())
            .filter(|e| rank(&e.lvl) >= min)
            .collect();
        day.reverse();
        out.extend(day);
        if out.len() >= limit {
            break;
        }
    }
    out.truncate(limit);
    out
}

// ───────────────────────────────────────── comandos

#[derive(Deserialize)]
pub struct UiEntry {
    pub lvl: String,
    pub src: String,
    pub msg: String,
    pub detail: Option<String>,
}

/// A interface registra seus erros por aqui.
#[tauri::command]
pub fn app_log(entries: Vec<UiEntry>) {
    for e in entries.into_iter().take(50) {
        let lvl = if matches!(e.lvl.as_str(), "error" | "warn" | "info") { e.lvl } else { "info".into() };
        let src: String = e.src.chars().take(60).collect();
        let msg: String = e.msg.chars().take(2000).collect();
        let detail: Option<String> = e.detail.map(|d| d.chars().take(8000).collect());
        log(&lvl, &src, &msg, detail.as_deref());
    }
}

#[tauri::command]
pub fn app_logs(level: Option<String>, days: Option<i64>, limit: Option<usize>) -> Vec<Entry> {
    read(
        days.unwrap_or(3).clamp(1, KEEP_DAYS),
        level.as_deref().unwrap_or("info"),
        limit.unwrap_or(500).min(5000),
    )
}

#[tauri::command]
pub fn app_logs_dir(app: AppHandle) -> Result<String, String> {
    dir(&app).map(|d| d.display().to_string())
}

#[tauri::command]
pub fn app_open_logs(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = app_logs_dir(app.clone())?;
    app.opener().open_path(dir, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn app_clear_logs(app: AppHandle) -> Result<(), String> {
    let dir = dir(&app)?;
    if let Some(l) = LOGGER.get() {
        *l.file.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
    for f in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        if f.file_name().to_string_lossy().ends_with(".log") {
            let _ = std::fs::remove_file(f.path());
        }
    }
    log("info", "sessao", "Logs apagados pelo usuário", None);
    Ok(())
}

/// Relatório em texto para colar no suporte (ou numa conversa com o Claude).
#[tauri::command]
pub fn app_log_report(app: AppHandle) -> String {
    let version = app.package_info().version.to_string();
    let problems = read(7, "warn", 300);
    let sessions: Vec<Entry> =
        read(7, "info", 2000).into_iter().filter(|e| e.src == "sessao").take(10).collect();
    let mut s = format!(
        "# Relatório de erros — Comunic - Voip Tools {version}\n\nSistema: {} {} · {}\nGerado em: {} (UTC)\nPasta dos logs: {}\n\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        os_version(),
        iso(now_ms()),
        app_logs_dir(app).unwrap_or_default()
    );
    let errors = problems.iter().filter(|e| e.lvl == "error").count();
    s.push_str(&format!(
        "## Resumo (7 dias)\n\n{errors} erro(s) e {} aviso(s).\n\n",
        problems.len() - errors
    ));
    // agrupa repetidos
    let mut groups: Vec<(String, String, usize, i64)> = Vec::new();
    for e in &problems {
        match groups.iter_mut().find(|g| g.0 == e.src && g.1 == e.msg) {
            Some(g) => g.2 += 1,
            None => groups.push((e.src.clone(), e.msg.clone(), 1, e.t)),
        }
    }
    if !groups.is_empty() {
        s.push_str("| Vezes | Origem | Mensagem | Última |\n|---|---|---|---|\n");
        for (src, msg, n, t) in groups.iter().take(40) {
            s.push_str(&format!(
                "| {n} | {src} | {} | {} |\n",
                msg.replace('|', "/").replace('\n', " "),
                iso(*t)
            ));
        }
        s.push('\n');
    }
    s.push_str("## Sessões\n\n");
    for e in &sessions {
        s.push_str(&format!(
            "- {} — {}{}\n",
            iso(e.t),
            e.msg,
            e.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default()
        ));
    }
    s.push_str("\n## Detalhes (mais recentes primeiro)\n\n");
    for e in problems.iter().take(80) {
        s.push_str(&format!("### {} · {} · {}\n{}\n", iso(e.t), e.lvl, e.src, e.msg));
        if let Some(d) = &e.detail {
            let d: String = d.chars().take(3000).collect();
            s.push_str(&format!("```\n{d}\n```\n"));
        }
        s.push('\n');
    }
    s
}

fn iso(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (y, m, d) = comunic_monitor::alerts::civil(secs.div_euclid(86_400));
    let r = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", r / 3600, (r % 3600) / 60, r % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_secrets() {
        let s = scrub("ok\nPassword: 123\nAuthorization: Digest username=\"1001\", response=\"abc\"\nfim");
        assert!(!s.contains("123") && !s.contains("abc"), "{s}");
        assert!(s.starts_with("ok\n") && s.ends_with("fim"));
        // o diagnóstico continua legível
        assert_eq!(scrub("senha recusada pelo PABX (403)"), "senha recusada pelo PABX (403)");
        let j = scrub(r#"{"client_secret":"xyz789","url":"https://pbx"} senha=abc&x=1 token: tk1"#);
        assert!(
            !j.contains("xyz789") && !j.contains("abc") && !j.contains("tk1") && j.contains("https://pbx"),
            "{j}"
        );
        assert_eq!(day_name(0), "comunic-1970-01-01.log");
    }
}
