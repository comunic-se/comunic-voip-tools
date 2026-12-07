//! Alertas: webhook (n8n, Make, Zapier…: um POST com JSON por evento, com texto pronto para
//! WhatsApp/Telegram) e e-mail por SMTP (eventos agrupados e relatório diário).

use comunic_core::{tr, trf};
use std::time::Duration;

use comunic_core::verdict::Level;

use crate::config::Target;
use crate::store::Event;

/// Quem gerou o alerta: um item do Monitor ou um PABX Yeastar.
#[derive(Debug, Clone)]
pub struct Subject {
    pub id: String,
    pub name: String,
    pub group: String,
    pub kind: String,
    pub address: String,
}

impl From<&Target> for Subject {
    fn from(t: &Target) -> Self {
        Subject {
            id: t.id.clone(),
            name: t.name.clone(),
            group: t.group.clone(),
            kind: t.check.kind().into(),
            address: t.check.address(),
        }
    }
}

pub fn payload(host: &str, t: &Subject, e: &Event) -> serde_json::Value {
    let icon = match (e.level, e.kind.as_str()) {
        (_, "recovered") => "🟢",
        (Level::Critical, _) => "🔴",
        (Level::Warning, _) => "🟡",
        _ => "🔵",
    };
    serde_json::json!({
        "source": "comunic-voip-tools",
        "host": host,
        "text": format!("{icon} {} — {} ({})", e.title, e.detail, host),
        "event": {
            "id": e.id,
            "ts": e.ts,
            "level": e.level,
            "kind": e.kind,
            "title": e.title,
            "detail": e.detail,
        },
        "target": {
            "id": t.id,
            "name": t.name,
            "group": t.group,
            "kind": t.kind,
            "address": t.address,
        },
    })
}

/// Envia com até 3 tentativas. Devolve o código HTTP.
/// Erro com as causas (o reqwest só diz "error sending request" no primeiro nível).
pub fn error_chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut src = e.source();
    while let Some(c) = src {
        let t = c.to_string();
        if !s.contains(&t) {
            s.push_str(": ");
            s.push_str(&t);
        }
        src = c.source();
    }
    s
}

pub fn post(url: &str, body: &serde_json::Value) -> Result<u16, String> {
    let c = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(concat!("Comunic-Voip-Tools-Monitor/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let mut last = String::new();
    for i in 0..3 {
        if i > 0 {
            std::thread::sleep(Duration::from_secs(2 * i));
        }
        match c.post(url).json(body).send() {
            Ok(r) if r.status().is_success() => return Ok(r.status().as_u16()),
            Ok(r) => {
                last = trf!(
                    "o webhook respondeu HTTP {}",
                    "the webhook answered HTTP {}",
                    "Webhook 返回 HTTP {}",
                    r.status().as_u16()
                )
            }
            Err(e) => {
                last = if e.is_timeout() {
                    tr!(
                        "o webhook não respondeu em 10 s",
                        "the webhook didn't answer within 10 s",
                        "Webhook 在 10 秒内无响应"
                    )
                    .into()
                } else {
                    error_chain(&e)
                }
            }
        }
    }
    Err(last)
}

// ───────────────────────────────────────── e-mail (SMTP)

use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};

use crate::config::Email;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn dot(l: Level) -> &'static str {
    match l {
        Level::Critical => "#E5484D",
        Level::Warning => "#F5A524",
        Level::Ok => "#2BB673",
        Level::NoData => "#8A94A6",
    }
}

/// Envia um e-mail (texto + HTML). Erros já em português.
pub fn send_email(cfg: &Email, subject: &str, text: &str, html: &str) -> Result<(), String> {
    let from: Mailbox = cfg
        .from
        .trim()
        .parse()
        .map_err(|_| trf!("remetente inválido: {}", "invalid sender: {}", "发件人无效：{}", cfg.from))?;
    let mut b = Message::builder().from(from).subject(subject);
    let to = cfg.recipients();
    if to.is_empty() {
        return Err(tr!("nenhum destinatário válido", "no valid recipient", "没有有效的收件人").into());
    }
    for r in &to {
        b = b.to(r
            .parse()
            .map_err(|_| trf!("destinatário inválido: {r}", "invalid recipient: {r}", "收件人无效：{r}"))?);
    }
    let msg = b
        .multipart(MultiPart::alternative_plain_html(text.to_string(), html.to_string()))
        .map_err(|e| e.to_string())?;
    let host = cfg.host.trim();
    let builder = match cfg.security.as_str() {
        "tls" => SmtpTransport::relay(host),
        "none" => Ok(SmtpTransport::builder_dangerous(host)),
        _ => SmtpTransport::starttls_relay(host),
    }
    .map_err(|e| trf!("servidor SMTP inválido: {e}", "invalid SMTP server: {e}", "SMTP 服务器无效：{e}"))?
    .port(cfg.port)
    .timeout(Some(Duration::from_secs(20)));
    let builder = if cfg.user.trim().is_empty() {
        builder
    } else {
        builder.credentials(Credentials::new(cfg.user.trim().to_string(), cfg.password.clone()))
    };
    builder.build().send(&msg).map(|_| ()).map_err(|e| {
        let s = e.to_string();
        if s.contains("535") || s.to_lowercase().contains("authentication") {
            tr!(
                "o servidor recusou usuário/senha (no Gmail/Microsoft 365 use uma senha de app)",
                "the server refused the user/password (on Gmail/Microsoft 365 use an app password)",
                "服务器拒绝了用户名/密码（Gmail/Microsoft 365 请使用应用专用密码）"
            )
            .into()
        } else if e.is_transient() || s.contains("timed out") || s.contains("Connection refused") {
            trf!(
                "não conectou ao SMTP {host}:{} ({s})",
                "could not connect to SMTP {host}:{} ({s})",
                "无法连接到 SMTP {host}:{}（{s}）",
                cfg.port
            )
        } else {
            s
        }
    })
}

/// Um e-mail com vários eventos juntos (para não lotar a caixa numa queda geral).
pub fn events_email(host: &str, items: &[(Subject, Event)], tz_offset_min: i32) -> (String, String, String) {
    let worst = items.iter().map(|(_, e)| e.level).max().unwrap_or(Level::Ok);
    let icon = match worst {
        Level::Critical => "🔴",
        Level::Warning => "🟡",
        _ => "🟢",
    };
    let subject = if items.len() == 1 {
        format!("{icon} {} — Monitor {host}", items[0].1.title)
    } else {
        trf!(
            "{icon} {} alertas do Monitor {host} — {}",
            "{icon} {} Monitor alerts {host} — {}",
            "{icon} {} 条监控告警 {host} — {}",
            items.len(),
            items[0].1.title
        )
    };
    let mut text = trf!(
        "Monitor do Comunic - Voip Tools em {host}\n\n",
        "Comunic - Voip Tools Monitor on {host}\n\n",
        "Comunic - Voip Tools 监控（{host}）\n\n"
    );
    let mut rows = String::new();
    for (t, e) in items {
        let when = fmt_time_tz(e.ts, tz_offset_min);
        text.push_str(&format!("• {when}  {} — {}\n  {} ({})\n", e.title, e.detail, t.address, t.group));
        rows.push_str(&format!(
            "<tr><td style=\"padding:8px 10px;border-bottom:1px solid #E3E8EF;white-space:nowrap;color:#5B6B82\">{when}</td>\
             <td style=\"padding:8px 10px;border-bottom:1px solid #E3E8EF\"><span style=\"display:inline-block;width:9px;height:9px;border-radius:50%;background:{}\"></span> \
             <b>{}</b><br><span style=\"color:#5B6B82\">{}</span></td>\
             <td style=\"padding:8px 10px;border-bottom:1px solid #E3E8EF;color:#5B6B82;font-family:monospace\">{}</td></tr>",
            dot(e.level),
            esc(&e.title),
            esc(&e.detail),
            esc(&t.address)
        ));
    }
    let html = wrap(
        &trf!("Alertas do Monitor · {}", "Monitor alerts · {}", "监控告警 · {}", esc(host)),
        &format!("<table style=\"border-collapse:collapse;width:100%;font-size:14px\">{rows}</table>"),
    );
    (subject, text, html)
}

pub fn wrap(title: &str, body: &str) -> String {
    format!(
        "<div style=\"font-family:Inter,Segoe UI,Arial,sans-serif;max-width:680px;margin:auto;color:#0B1B2E\">\
         <div style=\"padding:16px 20px;background:linear-gradient(90deg,#00C4E3,#00A0E1);color:#fff;border-radius:10px 10px 0 0\">\
         <b style=\"font-size:16px\">COMUNIC.SE</b> <span style=\"opacity:.85\">· Voip Tools</span><div style=\"font-size:18px;margin-top:4px\">{title}</div></div>\
         <div style=\"padding:16px 20px;border:1px solid #E3E8EF;border-top:0;border-radius:0 0 10px 10px\">{body}</div>\
         <p style=\"color:#8A94A6;font-size:12px;margin-top:10px\">{}</p></div>",
        tr!(
            "Enviado automaticamente pelo Monitor do Comunic - Voip Tools.",
            "Sent automatically by the Comunic - Voip Tools Monitor.",
            "由 Comunic - Voip Tools 监控自动发送。"
        )
    )
}

/// "04/11 17:42" em UTC-3 (o horário exato de cada evento vai também no webhook em unix).
pub fn fmt_time(ts: i64) -> String {
    fmt_time_tz(ts, -180)
}

pub fn fmt_time_tz(ts: i64, offset_min: i32) -> String {
    let t = ts + offset_min as i64 * 60;
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let (y, m, d) = civil(days);
    let _ = y;
    format!("{d:02}/{m:02} {:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

/// Dias desde 1970-01-01 → (ano, mês, dia). Algoritmo de Howard Hinnant.
pub fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_email_body() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_396), (2025, 11, 4));
        // 2025-11-04 20:42 UTC = 17:42 em Brasília
        assert_eq!(fmt_time(1_762_288_920), "04/11 17:42");
        let t = Target {
            id: "a".into(),
            name: "PABX".into(),
            group: "Cliente X".into(),
            enabled: true,
            interval_s: 0,
            check: crate::config::CheckSpec::Ping { host: "10.0.0.1".into() },
            thresholds: Default::default(),
        };
        let e = Event {
            id: 1,
            target: "a".into(),
            ts: 1_762_288_920,
            level: Level::Critical,
            kind: "down".into(),
            title: "PABX caiu".into(),
            detail: "sem <resposta>".into(),
        };
        let (s, txt, html) = events_email("NOTE", &[(Subject::from(&t), e)], -180);
        assert!(s.starts_with("🔴 PABX caiu"));
        assert!(txt.contains("10.0.0.1"));
        assert!(html.contains("sem &lt;resposta&gt;"));
    }
}
