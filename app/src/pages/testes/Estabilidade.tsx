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

const presets = [
  { s: 300, label: "5 min" },
  { s: 900, label: "15 min" },
  { s: 1800, label: "30 min" },
  { s: 3600, label: "1 h" },
  { s: 14400, label: "4 h" },
  { s: 0, label: "Até parar" },
];

const roles: { id: Role; label: string }[] = [
  { id: "gateway", label: "Gateway" },
  { id: "dns", label: "DNS" },
  { id: "internet", label: "Internet" },
  { id: "pabx", label: "PABX" },
  { id: "custom", label: "Outro" },
];

const fallback: TargetSpec[] = [
  { label: "Cloudflare", host: "1.1.1.1", role: "internet" },
  { label: "Google", host: "8.8.8.8", role: "internet" },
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
      .then((t) => setTargets(t.length ? t : fallback))
      .catch(() => setTargets(fallback));
  useEffect(() => {
    void loadDefaults();
  }, []);

  const edit = (i: number, p: Partial<TargetSpec>) => setTargets((ts) => ts.map((t, j) => (i === j ? { ...t, ...p } : t)));

  async function start() {
    const list = targets.filter((t) => t.host.trim()).map((t) => ({ ...t, label: t.label.trim() || t.host.trim(), host: t.host.trim() }));
    if (!list.length) return setErr("Informe ao menos um destino.");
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
      { key: "worst_loss", label: "Maior perda", value: Math.max(0, ...rep.targets.map((t) => t.loss_pct)), unit: "%", better: "lower" },
      { key: "outages", label: "Quedas", value: rep.targets.reduce((a, t) => a + t.outages.length, 0), unit: "", better: "lower" },
      { key: "spikes", label: "Picos", value: rep.targets.reduce((a, t) => a + t.spikes, 0), unit: "", better: "lower" },
    ];
    for (const t of rep.targets) {
      m.push({ key: `loss:${t.label}`, label: `Perda · ${t.label}`, value: t.loss_pct, unit: "%", better: "lower" });
      m.push({ key: `avg:${t.label}`, label: `Latência · ${t.label}`, value: t.avg_ms, unit: "ms", better: "lower" });
      m.push({ key: `jitter:${t.label}`, label: `Jitter · ${t.label}`, value: t.jitter_ms, unit: "ms", better: "lower" });
    }
    return m;
  };

  const running = job != null;
  return (
    <div className="page">
      <Section
        id="t-estab"
        title="Teste de estabilidade"
        subtitle="Pinga gateway, DNS, internet e o PABX ao mesmo tempo. Se o gateway cai junto, o problema é a rede local; se só a internet cai, é a operadora."
        actions={
          running ? (
            <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
              <Square size={14} aria-hidden /> Parar e ver resultado
            </button>
          ) : (
            <button type="button" className="btn btn--primary" onClick={start}>
              <Play size={15} aria-hidden /> Iniciar teste
            </button>
          )
        }
      >
        <fieldset className="targets" disabled={running}>
          <legend className="sr-only">Destinos</legend>
          {targets.map((t, i) => (
            <div key={i} className="targets__row">
              <select className="input input--sm" value={t.role} onChange={(e) => edit(i, { role: e.target.value as Role })} aria-label="Tipo">
                {roles.map((r) => (
                  <option key={r.id} value={r.id}>{r.label}</option>
                ))}
              </select>
              <input className="input input--sm" value={t.label} onChange={(e) => edit(i, { label: e.target.value })} placeholder="Nome" aria-label="Nome" />
              <input className="input input--sm mono" value={t.host} onChange={(e) => edit(i, { host: e.target.value })} placeholder="IP ou endereço" aria-label="Endereço" />
              <button type="button" className="icon-btn" onClick={() => setTargets((ts) => ts.filter((_, j) => j !== i))} aria-label={`Remover ${t.label}`}>
                <Trash2 size={15} aria-hidden />
              </button>
            </div>
          ))}
          <div className="toolbar">
            <button type="button" className="btn btn--sm" disabled={targets.length >= 8} onClick={() => setTargets((ts) => [...ts, { label: "PABX", host: "", role: "pabx" }])}>
              <Plus size={14} aria-hidden /> Adicionar PABX ou destino
            </button>
            <button type="button" className="btn btn--sm btn--ghost" onClick={loadDefaults}>
              <RotateCcw size={14} aria-hidden /> Destinos padrão
            </button>
            <div className="field field--inline push-right">
              <span>Duração</span>
              <div className="segmented" role="radiogroup" aria-label="Duração">
                {presets.map((p) => (
                  <button key={p.s} type="button" role="radio" aria-checked={dur === p.s} className="segmented__opt" onClick={() => setDur(p.s)}>
                    {p.label}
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
            label={rep.duration_s ? `${duration(rep.elapsed_s)} de ${duration(rep.duration_s)}` : `${duration(rep.elapsed_s)} · até parar`}
          />
        )}
        {running && !rep && <Progress value={0} label="Iniciando…" />}
        {!running && !rep && <p className="muted">Deixe rodando durante o horário em que o cliente reclama. Um ping por segundo para cada destino: não pesa no link.</p>}
      </Section>
      {rep && <StabilityResult rep={rep} running={running} metrics={metrics} />}
    </div>
  );
}

function levelOf(t: StabilityTarget): Level {
  if (t.ip == null) return "warning";
  if (t.sent < 3) return "no_data";
  if (t.loss_pct >= 2 || t.outages.length) return "critical";
  if (t.loss_pct > 0 || t.jitter_ms >= 30 || (t.avg_ms ?? 0) >= 150) return "warning";
  return "ok";
}

function StabilityResult({ rep, running, metrics }: { rep: StabilityReport; running: boolean; metrics: () => Metric[] }) {
  const max = Math.max(20, ...rep.targets.flatMap((t) => t.buckets.map((b) => b.max_ms ?? 0)));
  const span = Math.max(rep.done ? rep.elapsed_s : rep.duration_s || rep.elapsed_s, rep.elapsed_s, 1);
  const cols = Math.ceil(span / rep.bucket_s);
  return (
    <Section
      id="t-estab-res"
      title={running ? "Ao vivo" : "Resultado"}
      subtitle={`Início ${dateTime(rep.started_ms)} · ${duration(rep.elapsed_s)} medidos${rep.bucket_s > 1 ? ` · cada barra = ${duration(rep.bucket_s)}` : ""}`}
      actions={!running && <SaveHistory kind="stability" title={`Estabilidade · ${rep.targets.map((t) => t.label).join(", ")}`} metrics={metrics} data={() => rep} />}
    >
      <div className="timeline" role="table" aria-label="Linha do tempo por destino">
        {rep.targets.map((t) => {
          const lv = levelOf(t);
          return (
            <div key={t.label + t.host} className="timeline__row" role="row">
              <div className="timeline__who" role="cell">
                <span className={`dot dot--${lv}`} aria-hidden />
                <div className="cell-main">
                  <span className="strong">{t.label}</span>
                  <span className="muted mono">{t.ip ?? `${t.host} (inválido)`}</span>
                </div>
              </div>
              <svg className="timeline__bars" viewBox={`0 0 ${cols} 34`} preserveAspectRatio="none" role="cell" aria-label={`${t.label}: perda ${br(t.loss_pct, 1)}%, média ${ms(t.avg_ms)} ms`}>
                {t.buckets.map((b, i) => {
                  const lost = b.lost / Math.max(1, b.sent);
                  const h = lost >= 1 ? 34 : Math.max(2, ((b.avg_ms ?? 0) / max) * 30);
                  const cls = lost >= 1 ? "crit" : lost > 0 ? "warn" : (b.max_ms ?? 0) >= 150 ? "warn" : "ok";
                  return (
                    <rect key={i} x={i + 0.12} width={0.76} y={34 - h} height={h} className={`tb tb--${cls}`}>
                      <title>{`${duration(b.t_s)}: ${lost >= 1 ? "sem resposta" : `média ${ms(b.avg_ms)} ms, máx ${ms(b.max_ms)} ms`}${b.lost && lost < 1 ? `, ${b.lost} perdido(s)` : ""}`}</title>
                    </rect>
                  );
                })}
              </svg>
              <dl className="timeline__nums" role="cell">
                <div><dt>Perda</dt><dd className={t.loss_pct >= 2 ? "txt--crit" : t.loss_pct > 0 ? "txt--warn" : undefined}>{br(t.loss_pct, 1)}%</dd></div>
                <div><dt>Média</dt><dd>{t.avg_ms != null ? `${ms(t.avg_ms)} ms` : "—"}</dd></div>
                <div><dt>Pior</dt><dd>{t.worst_ms != null ? `${ms(t.worst_ms)} ms` : "—"}</dd></div>
                <div><dt>Jitter</dt><dd>{t.received > 1 ? `${br(t.jitter_ms, 1)} ms` : "—"}</dd></div>
                <div><dt>Quedas</dt><dd className={t.outages.length ? "txt--crit" : undefined}>{t.outages.length}</dd></div>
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
          <summary className="strong">{rep.events.length} evento(s): quedas e picos</summary>
          <ul>
            {[...rep.events].reverse().slice(0, 100).map((e, i) => (
              <li key={i}>
                <span className="mono muted">{new Date(rep.started_ms + e.t_s * 1000).toLocaleTimeString("pt-BR")}</span>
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
