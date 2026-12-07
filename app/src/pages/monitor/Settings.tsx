import { useState } from "react";
import { BellRing, Mail, Send, X } from "lucide-react";
import { monitor, errorText, type MonitorConfig } from "../../lib/core";
import { t, rich } from "../../i18n";

/** Alertas (webhook n8n, e-mail, notificação), histerese e retenção. */
export function Settings(props: { config: MonitorConfig; onSave: (c: MonitorConfig) => Promise<void>; onClose: () => void }) {
  const [c, setC] = useState(props.config);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const a = c.alerts;
  const setA = (p: Partial<typeof a>) => setC({ ...c, alerts: { ...a, ...p } });
  const m = a.email;
  const setM = (p: Partial<typeof m>) => setA({ email: { ...m, ...p } });
  const [mailMsg, setMailMsg] = useState<{ ok: boolean; text: string } | null>(null);
  // fuso do técnico, para o relatório diário sair na hora certa
  const withTz = (): MonitorConfig => ({ ...c, alerts: { ...a, email: { ...m, tz_offset_min: -new Date().getTimezoneOffset() } } });

  async function mailTest(report: boolean) {
    setBusy(true);
    setMailMsg(null);
    try {
      await props.onSave(withTz());
      await monitor.emailTest(report);
      setMailMsg({ ok: true, text: report ? t("Relatório enviado. Confira a caixa de entrada (e o spam).") : t("E-mail de teste enviado. Confira a caixa de entrada (e o spam).") });
    } catch (e) {
      setMailMsg({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  }

  async function save(andTest = false) {
    setBusy(true);
    setMsg(null);
    try {
      await props.onSave(withTz());
      if (andTest) {
        const r = await monitor.webhookTest();
        setMsg({ ok: true, text: t("Mensagem de teste enviada (HTTP {code}).", { code: r.code }) });
      } else {
        props.onClose();
      }
    } catch (e) {
      setMsg({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="drawer-backdrop" onClick={props.onClose}>
      <aside className="drawer drawer--form" role="dialog" aria-modal="true" aria-label={t("Alertas do monitor")} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{t("Monitor")}</span>
            <h2 className="display-23">{t("Alertas e histórico")}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={props.onClose} aria-label={t("Fechar")}>
            <X size={18} aria-hidden />
          </button>
        </header>
        <form
          className="drawer__body"
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <section className="settings-block">
            <h3 className="strong">{t("Webhook (n8n)")}</h3>
            <p className="muted small">
              {rich("Cada queda, alerta e normalização vira um POST com JSON. No n8n, use um nó Webhook e repasse o campo <code>text</code> para WhatsApp, Telegram, e-mail ou o sistema de chamados.")}
            </p>
            <div className="input-group">
              <input className="input mono" value={a.webhook_url} onChange={(e) => setA({ webhook_url: e.target.value })} placeholder="https://n8n.comunic.se/webhook/monitor" aria-label={t("URL do webhook")} />
              <button type="button" className="btn btn--sm" disabled={busy || !a.webhook_url.trim()} onClick={() => save(true)}>
                <Send size={14} aria-hidden />{" "}{t("Salvar e testar")}
              </button>
            </div>
            {msg && <p className={msg.ok ? "txt--ok small" : "error small"}>{msg.text}</p>}
            <details>
              <summary className="muted small">{t("Exemplo do JSON enviado")}</summary>
              <pre className="diff">{"{\n  \"source\": \"comunic-voip-tools\",\n  \"host\": \"NOTE-SUPORTE\",\n  \"text\": \"🔴 PABX Matriz caiu — sem resposta ao ping (NOTE-SUPORTE)\",\n  \"event\": { \"id\": 42, \"ts\": 1762280000, \"level\": \"critical\",\n             \"kind\": \"down\", \"title\": \"PABX Matriz caiu\",\n             \"detail\": \"sem resposta ao ping\" },\n  \"target\": { \"id\": \"t8k2…\", \"name\": \"PABX Matriz\", \"group\": \"Cliente X\",\n              \"kind\": \"ping\", \"address\": \"200.170.10.5\" }\n}"}</pre>
            </details>
          </section>
          <section className="settings-block">
            <h3 className="strong">E-mail</h3>
            <label className="check">
              <input type="checkbox" checked={m.enabled} onChange={(e) => setM({ enabled: e.target.checked })} />
              {t("Enviar alertas por e-mail (agrupados: uma queda geral vira um e-mail só)")}
            </label>
            {m.enabled && (
              <>
                <div className="form-grid">
                  <label className="field form-grid__wide">
                    <span>{t("Servidor SMTP")}</span>
                    <input className="input mono" value={m.host} onChange={(e) => setM({ host: e.target.value })} placeholder="smtp.office365.com" />
                  </label>
                  <label className="field">
                    <span>{t("Segurança")}</span>
                    <select
                      className="input"
                      value={m.security}
                      onChange={(e) => {
                        const s = e.target.value as typeof m.security;
                        setM({ security: s, port: s === "tls" ? 465 : s === "none" ? 25 : 587 });
                      }}
                    >
                      <option value="starttls">{t("STARTTLS (587)")}</option>
                      <option value="tls">{t("SSL/TLS (465)")}</option>
                      <option value="none">{t("Sem criptografia (25)")}</option>
                    </select>
                  </label>
                  <label className="field">
                    <span>{t("Porta")}</span>
                    <input className="input mono" type="number" min={1} max={65535} value={m.port} onChange={(e) => setM({ port: Number(e.target.value) })} />
                  </label>
                  <label className="field">
                    <span>{t("Usuário")}</span>
                    <input className="input mono" value={m.user} onChange={(e) => setM({ user: e.target.value })} placeholder="monitor@suaempresa.com.br" autoComplete="off" />
                  </label>
                  <label className="field">
                    <span>{t("Senha")}</span>
                    <input className="input mono" type="password" value={m.password} onChange={(e) => setM({ password: e.target.value })} placeholder={t("senha de app")} autoComplete="new-password" />
                  </label>
                  <label className="field">
                    <span>{t("Remetente")}</span>
                    <input className="input mono" value={m.from} onChange={(e) => setM({ from: e.target.value })} placeholder="Monitor <monitor@suaempresa.com.br>" />
                  </label>
                  <label className="field form-grid__wide">
                    <span>{t("Destinatários (separe por vírgula)")}</span>
                    <input className="input mono" value={m.to} onChange={(e) => setM({ to: e.target.value })} placeholder="suporte@suaempresa.com.br, tecnico@cliente.com.br" />
                  </label>
                </div>
                <div className="toolbar">
                  <label className="check">
                    <input type="checkbox" checked={m.daily_report} onChange={(e) => setM({ daily_report: e.target.checked })} />
                    {t("Relatório diário às")}
                  </label>
                  <select className="input input--sm" value={m.report_hour} disabled={!m.daily_report} onChange={(e) => setM({ report_hour: Number(e.target.value) })} aria-label={t("Hora do relatório")}>
                    {Array.from({ length: 24 }, (_, h) => (
                      <option key={h} value={h}>{String(h).padStart(2, "0")}:00</option>
                    ))}
                  </select>
                  <span className="muted small">{t("disponibilidade e eventos das últimas 24 h")}</span>
                </div>
                <div className="toolbar">
                  <button type="button" className="btn btn--sm" disabled={busy} onClick={() => mailTest(false)}>
                    <Mail size={14} aria-hidden />{" "}{t("Salvar e enviar teste")}
                  </button>
                  <button type="button" className="btn btn--sm btn--ghost" disabled={busy} onClick={() => mailTest(true)}>
                    {t("Enviar relatório agora")}
                  </button>
                </div>
                <p className="muted small">{t("Gmail e Microsoft 365 exigem uma \"senha de app\" (a senha normal é recusada). A senha fica guardada separada, só neste computador.")}</p>
              </>
            )}
            {mailMsg && <p className={mailMsg.ok ? "txt--ok small" : "error small"}>{mailMsg.text}</p>}
          </section>
          <section className="settings-block">
            <h3 className="strong">{t("Notificações")}</h3>
            <label className="check">
              <input type="checkbox" checked={a.desktop} onChange={(e) => setA({ desktop: e.target.checked })} />
              {t("Notificação na área de trabalho (também com a janela fechada, pela bandeja)")}
            </label>
            <label className="check">
              <input type="checkbox" checked={a.warnings} onChange={(e) => setA({ warnings: e.target.checked })} />
              {t("Avisar também \"atenção\" (não só quedas e críticos)")}
            </label>
            <button type="button" className="btn btn--sm btn--ghost" onClick={() => monitor.testNotification().catch(() => {})}>
              <BellRing size={14} aria-hidden />{" "}{t("Testar notificação")}
            </button>
          </section>
          <section className="settings-block">
            <h3 className="strong">{t("Quando alertar")}</h3>
            <div className="form-grid">
              <label className="field">
                <span>{t("Falhas seguidas para alertar")}</span>
                <input className="input mono" type="number" min={1} max={20} value={a.fail_after} onChange={(e) => setA({ fail_after: Number(e.target.value) })} />
              </label>
              <label className="field">
                <span>{t("Verificações boas para normalizar")}</span>
                <input className="input mono" type="number" min={1} max={20} value={a.recover_after} onChange={(e) => setA({ recover_after: Number(e.target.value) })} />
              </label>
              <label className="field">
                <span>{t("Certificado: avisar com menos de (dias)")}</span>
                <input className="input mono" type="number" min={1} max={120} value={a.cert_warn_days} onChange={(e) => setA({ cert_warn_days: Number(e.target.value) })} />
              </label>
              <label className="field">
                <span>{t("Guardar histórico por (dias)")}</span>
                <input className="input mono" type="number" min={1} max={365} value={c.retention_days} onChange={(e) => setC({ ...c, retention_days: Number(e.target.value) })} />
              </label>
            </div>
            <p className="muted small">{t("Com 3 falhas seguidas e verificação a cada 30 s, uma queda é avisada em cerca de 1 min e meio — sem alarme falso por um pacote perdido.")}</p>
          </section>
          <div className="toolbar">
            <button type="submit" className="btn btn--primary" disabled={busy}>
              {t("Salvar")}
            </button>
            <button type="button" className="btn" onClick={props.onClose}>
              {t("Cancelar")}
            </button>
          </div>
        </form>
      </aside>
    </div>
  );
}
