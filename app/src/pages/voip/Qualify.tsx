import { useState } from "react";
import { Play, Plus, Square, Trash2 } from "lucide-react";
import { core, voip, br, errorText, loadPref, newJob, savePref, type Level, type QualifyStat, type QualifyTarget, type SipTransport } from "../../lib/core";
import { Pill, Section } from "../../components/ui";
import { t } from "../../i18n";

const KEY = "voip.qualify";
const intervals = [1000, 2000, 5000, 10000];
const ms = (v: number | null) => (v == null ? "—" : `${br(v, v < 10 ? 1 : 0)} ms`);

function level(q: QualifyStat): Level {
  if (q.sent === 0) return q.error ? "critical" : "no_data";
  if (q.received === 0) return "critical";
  if (q.loss_pct >= 2 || (q.avg_ms ?? 0) >= 250) return "warning";
  return "ok";
}

/** Qualify: SIP OPTIONS contínuo para vários PABX e troncos. */
export function Qualify() {
  const [targets, setTargets] = useState<QualifyTarget[]>(() => loadPref(KEY, { list: [{ label: "PABX", server: "", transport: "udp" as SipTransport }] }).list);
  const [every, setEvery] = useState(2000);
  const [job, setJob] = useState<string | null>(null);
  const [stats, setStats] = useState<QualifyStat[]>([]);
  const [err, setErr] = useState<string | null>(null);

  const edit = (i: number, p: Partial<QualifyTarget>) => setTargets((ts) => ts.map((tg, j) => (i === j ? { ...tg, ...p } : tg)));

  async function start() {
    const list = targets.filter((tg) => tg.server.trim()).map((tg) => ({ ...tg, server: tg.server.trim(), label: tg.label.trim() || tg.server.trim() }));
    if (!list.length) return setErr(t("Informe ao menos um servidor."));
    savePref(KEY, { list: targets });
    const id = newJob("qualify");
    setErr(null);
    setStats([]);
    setJob(id);
    try {
      await voip.startQualify(list, every, id, setStats);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
    }
  }

  const running = job != null;
  return (
    <div className="page">
      <Section
        id="v-qual"
        title={t("Qualify")}
        subtitle={t("SIP OPTIONS contínuo para PABX e troncos: mostra se o servidor SIP responde, em quanto tempo e quem é ele. Qualquer resposta (até 401/404) conta como vivo.")}
        actions={
          running ? (
            <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
              <Square size={14} aria-hidden />{" "}{t("Parar")}
            </button>
          ) : (
            <button type="button" className="btn btn--primary" onClick={start}>
              <Play size={15} aria-hidden />{" "}{t("Iniciar")}
            </button>
          )
        }
      >
        <fieldset className="targets" disabled={running}>
          <legend className="sr-only">{t("Servidores")}</legend>
          {targets.map((tg, i) => (
            <div key={i} className="targets__row targets__row--sip">
              <input className="input input--sm" value={tg.label} onChange={(e) => edit(i, { label: e.target.value })} placeholder={t("Nome")} aria-label={t("Nome")} />
              <input className="input input--sm mono" value={tg.server} onChange={(e) => edit(i, { server: e.target.value })} placeholder="pabx.cliente.com.br:5060" aria-label={t("Servidor")} />
              <select className="input input--sm" value={tg.transport} onChange={(e) => edit(i, { transport: e.target.value as SipTransport })} aria-label={t("Transporte")}>
                <option value="udp">UDP</option>
                <option value="tcp">TCP</option>
                <option value="tls">TLS</option>
              </select>
              <button type="button" className="icon-btn" onClick={() => setTargets((ts) => ts.filter((_, j) => j !== i))} aria-label={t("Remover {label}", { label: tg.label })}>
                <Trash2 size={15} aria-hidden />
              </button>
            </div>
          ))}
          <div className="toolbar">
            <button type="button" className="btn btn--sm" disabled={targets.length >= 10} onClick={() => setTargets((ts) => [...ts, { label: "", server: "", transport: "udp" }])}>
              <Plus size={14} aria-hidden />{" "}{t("Adicionar servidor ou tronco")}
            </button>
            <div className="field field--inline push-right">
              <span>{t("Intervalo")}</span>
              <div className="segmented" role="radiogroup" aria-label={t("Intervalo")}>
                {intervals.map((v) => (
                  <button key={v} type="button" role="radio" aria-checked={every === v} className="segmented__opt" onClick={() => setEvery(v)}>
                    {v / 1000} s
                  </button>
                ))}
              </div>
            </div>
          </div>
        </fieldset>
        {err && <p className="error">{err}</p>}
      </Section>
      {stats.length > 0 && (
        <Section id="v-qual-res" title={running ? t("Ao vivo") : t("Resultado")} subtitle={t("Tempo de resposta SIP (não é ping: inclui o processamento do PABX).")}>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>{t("Servidor")}</th>
                  <th>{t("Resposta")}</th>
                  <th className="num">{t("Última")}</th>
                  <th className="num">{t("Média")}</th>
                  <th className="num">{t("Perda")}</th>
                  <th className="num">{t("Jitter")}</th>
                  <th>{t("Últimos 60")}</th>
                </tr>
              </thead>
              <tbody>
                {stats.map((q, i) => {
                  const lv = level(q);
                  const max = Math.max(20, ...q.history.map((h) => h ?? 0));
                  return (
                    <tr key={i}>
                      <td>
                        <div className="cell-main">
                          <span className="strong">{q.label} <span className="chip">{q.transport.toUpperCase()}</span></span>
                          <span className="muted mono">{q.target ?? q.server}</span>
                          {q.agent && <span className="muted">{q.agent}</span>}
                        </div>
                      </td>
                      <td>
                        <Pill level={lv}>{q.status ?? (q.error ? t("Sem resposta") : t("Aguardando"))}</Pill>
                        {q.error && <span className="muted small block">{q.error}</span>}
                        {q.tls_verified === false && <span className="txt--warn small block">{t("certificado não confiável")}</span>}
                      </td>
                      <td className="num mono">{ms(q.last_ms)}</td>
                      <td className="num mono">{ms(q.avg_ms)}</td>
                      <td className={`num mono ${q.loss_pct >= 2 ? "txt--crit" : ""}`}>{q.sent ? `${br(q.loss_pct, 1)}%` : "—"}</td>
                      <td className="num mono">{q.received > 1 ? ms(q.jitter_ms) : "—"}</td>
                      <td>
                        <svg className="spark" viewBox="0 0 60 20" preserveAspectRatio="none" aria-label={t("Últimas respostas")}>
                          {q.history.map((h, k) => (
                            <rect key={k} x={k + 0.15} width={0.7} y={h == null ? 0 : 20 - Math.max(1.5, (h / max) * 20)} height={h == null ? 20 : Math.max(1.5, (h / max) * 20)} className={h == null ? "tb--crit" : "tb--ok"} />
                          ))}
                        </svg>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </Section>
      )}
    </div>
  );
}
