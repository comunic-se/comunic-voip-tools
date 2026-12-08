import { useEffect, useState } from "react";
import { Play, Plus, RotateCcw, Square, Trash2 } from "lucide-react";
import {
  core,
  testes,
  br,
  dateTime,
  duration,
  errorText,
  newJob,
  type Level,
  type Metric,
  type Role,
  type StabilityReport,
  type StabilityTarget,
  type TargetSpec,
} from "../../lib/core";
import { FindingList, Progress, Section } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";
import { t, N_, locale } from "../../i18n";

const presets = [
  { s: 300, label: "5 min" },
  { s: 900, label: "15 min" },
  { s: 1800, label: "30 min" },
  { s: 3600, label: "1 h" },
  { s: 14400, label: "4 h" },
  { s: 0, label: N_("Até parar") },
];

const roles: { id: Role; label: string }[] = [
  { id: "gateway", label: N_("Gateway") },
  { id: "dns", label: "DNS" },
  { id: "internet", label: N_("Internet") },
  { id: "pabx", label: "PABX" },
  { id: "custom", label: N_("Outro") },
];

const fallback: TargetSpec[] = [
  { label: N_("Cloudflare"), host: "1.1.1.1", role: "internet" },
  { label: N_("Google"), host: "8.8.8.8", role: "internet" },
];

const ms = (v: number | null | undefined) => br(v, v != null && v < 10 ? 1 : 0);

/** Teste de estabilidade: vários destinos pingados juntos, para isolar onde está a queda. */
export function Estabilidade() {
  const [targets, setTargets] = useState<TargetSpec[]>([]);
  const [dur, setDur] = useState(900);
  const [job, setJob] = useState<string | null>(null);
  const [rep, setRep] = useState<StabilityReport | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const loadDefaults = () =>
    testes
      .stabilityDefaults()
      .then((tg) => setTargets(tg.length ? tg : fallback))
      .catch(() => setTargets(fallback));
  useEffect(() => {
    void loadDefaults();
  }, []);

  const edit = (i: number, p: Partial<TargetSpec>) => setTargets((ts) => ts.map((tg, j) => (i === j ? { ...tg, ...p } : tg)));

  async function start() {
    const list = targets.filter((tg) => tg.host.trim()).map((tg) => ({ ...tg, label: tg.label.trim() || tg.host.trim(), host: tg.host.trim() }));
    if (!list.length) return setErr(t("Informe ao menos um destino."));
    const id = newJob("estabilidade");
    setJob(id);
    setErr(null);
    setRep(null);
    try {
      setRep(await testes.startStability(list, dur, id, setRep));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
    }
  }

  const metrics = (): Metric[] => {
    if (!rep) return [];
    const m: Metric[] = [
      { key: "worst_loss", label: t("Maior perda"), value: Math.max(0, ...rep.targets.map((tg) => tg.loss_pct)), unit: "%", better: "lower" },
      { key: "outages", label: t("Quedas"), value: rep.targets.reduce((a, tg) => a + tg.outages.length, 0), unit: "", better: "lower" },
      { key: "spikes", label: t("Picos"), value: rep.targets.reduce((a, tg) => a + tg.spikes, 0), unit: "", better: "lower" },
    ];
    for (const tg of rep.targets) {
      m.push({ key: `loss:${tg.label}`, label: t("Perda · {label}", { label: tg.label }), value: tg.loss_pct, unit: "%", better: "lower" });
      m.push({ key: `avg:${tg.label}`, label: t("Latência · {label}", { label: tg.label }), value: tg.avg_ms, unit: "ms", better: "lower" });
      m.push({ key: `jitter:${tg.label}`, label: t("Jitter · {label}", { label: tg.label }), value: tg.jitter_ms, unit: "ms", better: "lower" });
    }
    return m;
  };

  const running = job != null;
  return (
    <div className="page">
      <Section
        id="t-estab"
        title={t("Teste de estabilidade")}
        subtitle={t("Pinga gateway, DNS, internet e o PABX ao mesmo tempo. Se o gateway cai junto, o problema é a rede local; se só a internet cai, é a operadora.")}
        actions={
          running ? (
            <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
              <Square size={14} aria-hidden />{" "}{t("Parar e ver resultado")}
            </button>
          ) : (
            <button type="button" className="btn btn--primary" onClick={start}>
              <Play size={15} aria-hidden />{" "}{t("Iniciar teste")}
            </button>
          )
        }
      >
        <fieldset className="targets" disabled={running}>
          <legend className="sr-only">{t("Destinos")}</legend>
          {targets.map((tg, i) => (
            <div key={i} className="targets__row">
              <select className="input input--sm" value={tg.role} onChange={(e) => edit(i, { role: e.target.value as Role })} aria-label={t("Tipo")}>
                {roles.map((r) => (
                  <option key={r.id} value={r.id}>{t(r.label)}</option>
                ))}
              </select>
              <input className="input input--sm" value={tg.label} onChange={(e) => edit(i, { label: e.target.value })} placeholder={t("Nome")} aria-label={t("Nome")} />
              <input className="input input--sm mono" value={tg.host} onChange={(e) => edit(i, { host: e.target.value })} placeholder={t("IP ou endereço")} aria-label={t("Endereço")} />
              <button type="button" className="icon-btn" onClick={() => setTargets((ts) => ts.filter((_, j) => j !== i))} aria-label={t("Remover {label}", { label: tg.label })}>
                <Trash2 size={15} aria-hidden />
              </button>
            </div>
          ))}
          <div className="toolbar">
            <button type="button" className="btn btn--sm" disabled={targets.length >= 8} onClick={() => setTargets((ts) => [...ts, { label: "PABX", host: "", role: "pabx" }])}>
              <Plus size={14} aria-hidden />{" "}{t("Adicionar PABX ou destino")}
            </button>
            <button type="button" className="btn btn--sm btn--ghost" onClick={loadDefaults}>
              <RotateCcw size={14} aria-hidden />{" "}{t("Destinos padrão")}
            </button>
            <div className="field field--inline push-right">
              <span>{t("Duração")}</span>
              <div className="segmented" role="radiogroup" aria-label={t("Duração")}>
                {presets.map((p) => (
                  <button key={p.s} type="button" role="radio" aria-checked={dur === p.s} className="segmented__opt" onClick={() => setDur(p.s)}>
                    {t(p.label)}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </fieldset>
        {err && <p className="error">{err}</p>}
        {running && rep && (
          <Progress
            value={rep.duration_s ? rep.elapsed_s / rep.duration_s : (rep.elapsed_s % 60) / 60}
            label={rep.duration_s ? t("{elapsed} de {total}", { elapsed: duration(rep.elapsed_s), total: duration(rep.duration_s) }) : t("{elapsed_s} · até parar", { elapsed_s: duration(rep.elapsed_s) })}
          />
        )}
        {running && !rep && <Progress value={0} label={t("Iniciando…")} />}
        {!running && !rep && <p className="muted">{t("Deixe rodando durante o horário em que o cliente reclama. Um ping por segundo para cada destino: não pesa no link.")}</p>}
      </Section>
      {rep && <StabilityResult rep={rep} running={running} metrics={metrics} />}
    </div>
  );
}

function levelOf(tg: StabilityTarget): Level {
  if (tg.ip == null) return "warning";
  if (tg.sent < 3) return "no_data";
  if (tg.loss_pct >= 2 || tg.outages.length) return "critical";
  if (tg.loss_pct > 0 || tg.jitter_ms >= 30 || (tg.avg_ms ?? 0) >= 150) return "warning";
  return "ok";
}

function StabilityResult({ rep, running, metrics }: { rep: StabilityReport; running: boolean; metrics: () => Metric[] }) {
  const max = Math.max(20, ...rep.targets.flatMap((tg) => tg.buckets.map((b) => b.max_ms ?? 0)));
  const span = Math.max(rep.done ? rep.elapsed_s : rep.duration_s || rep.elapsed_s, rep.elapsed_s, 1);
  const cols = Math.ceil(span / rep.bucket_s);
  return (
    <Section
      id="t-estab-res"
      title={running ? t("Ao vivo") : t("Resultado")}
      subtitle={t("Início {started_ms} · {elapsed_s} medidos{v2}", { started_ms: dateTime(rep.started_ms), elapsed_s: duration(rep.elapsed_s), v2: rep.bucket_s > 1 ? t(" · cada barra = {bucket_s}", { bucket_s: duration(rep.bucket_s) }) : "" })}
      actions={!running && <SaveHistory kind="stability" title={t("Estabilidade · {v0}", { v0: rep.targets.map((tg) => tg.label).join(", ") })} metrics={metrics} data={() => rep} />}
    >
      <div className="timeline" role="table" aria-label={t("Linha do tempo por destino")}>
        {rep.targets.map((tg) => {
          const lv = levelOf(tg);
          return (
            <div key={tg.label + tg.host} className="timeline__row" role="row">
              <div className="timeline__who" role="cell">
                <span className={`dot dot--${lv}`} aria-hidden />
                <div className="cell-main">
                  <span className="strong">{tg.label}</span>
                  <span className="muted mono">{tg.ip ?? t("{host} (inválido)", { host: tg.host })}</span>
                </div>
              </div>
              <svg className="timeline__bars" viewBox={`0 0 ${cols} 34`} preserveAspectRatio="none" role="cell" aria-label={t("{label}: perda {loss_pct}%, média {avg_ms} ms", { label: tg.label, loss_pct: br(tg.loss_pct, 1), avg_ms: ms(tg.avg_ms) })}>
                {tg.buckets.map((b, i) => {
                  const lost = b.lost / Math.max(1, b.sent);
                  const h = lost >= 1 ? 34 : Math.max(2, ((b.avg_ms ?? 0) / max) * 30);
                  const cls = lost >= 1 ? "crit" : lost > 0 ? "warn" : (b.max_ms ?? 0) >= 150 ? "warn" : "ok";
                  return (
                    <rect key={i} x={i + 0.12} width={0.76} y={34 - h} height={h} className={`tb tb--${cls}`}>
                      <title>{`${duration(b.t_s)}: ${lost >= 1 ? t("sem resposta") : t("média {avg_ms} ms, máx {max_ms} ms", { avg_ms: ms(b.avg_ms), max_ms: ms(b.max_ms) })}${b.lost && lost < 1 ? t(", {n} perdido(s)", { n: b.lost }) : ""}`}</title>
                    </rect>
                  );
                })}
              </svg>
              <dl className="timeline__nums" role="cell">
                <div><dt>{t("Perda")}</dt><dd className={tg.loss_pct >= 2 ? "txt--crit" : tg.loss_pct > 0 ? "txt--warn" : undefined}>{br(tg.loss_pct, 1)}%</dd></div>
                <div><dt>{t("Média")}</dt><dd>{tg.avg_ms != null ? `${ms(tg.avg_ms)} ms` : "—"}</dd></div>
                <div><dt>{t("Pior")}</dt><dd>{tg.worst_ms != null ? `${ms(tg.worst_ms)} ms` : "—"}</dd></div>
                <div><dt>{t("Jitter")}</dt><dd>{tg.received > 1 ? `${br(tg.jitter_ms, 1)} ms` : "—"}</dd></div>
                <div><dt>{t("Quedas")}</dt><dd className={tg.outages.length ? "txt--crit" : undefined}>{tg.outages.length}</dd></div>
              </dl>
            </div>
          );
        })}
        <div className="timeline__axis" aria-hidden>
          <span />
          <div>
            <span>0</span>
            <span>{duration(Math.round(span / 2))}</span>
            <span>{duration(span)}</span>
          </div>
          <span />
        </div>
      </div>
      <FindingList findings={rep.findings} />
      {rep.events.length > 0 && (
        <details className="events" open={rep.events.length <= 8}>
          <summary className="strong">{t("{length} evento(s): quedas e picos", { length: rep.events.length })}</summary>
          <ul>
            {[...rep.events].reverse().slice(0, 100).map((e, i) => (
              <li key={i}>
                <span className="mono muted">{new Date(rep.started_ms + e.t_s * 1000).toLocaleTimeString(locale())}</span>
                <span className={`badge ${e.kind === "queda" ? "badge--crit" : "badge--warn"}`}>{e.kind}</span>
                <span className="strong">{e.target}</span>
                <span className="muted">{e.detail}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </Section>
  );
}
