import { useEffect, useState } from "react";
import { Pencil, RefreshCw, Route, Trash2, X } from "lucide-react";
import { monitor, br, dateTime, since, type MonitorEvent, type MonitorPoint, type MonitorTarget, type MonitorTargetView } from "../../lib/core";
import { Pill } from "../../components/ui";
import { kindLabel } from "./TargetEditor";

const ranges = [
  { id: "1h", label: "1 h", secs: 3600 },
  { id: "6h", label: "6 h", secs: 21600 },
  { id: "24h", label: "24 h", secs: 86400 },
  { id: "7d", label: "7 dias", secs: 604800 },
  { id: "30d", label: "30 dias", secs: 2592000 },
];

export const ms = (v: number | null | undefined) => (v == null ? "—" : `${br(v, v < 10 ? 1 : 0)} ms`);

function Chart({ points, from, to, warn, crit }: { points: MonitorPoint[]; from: number; to: number; warn: number; crit: number }) {
  const W = 600;
  const H = 160;
  const vals = points.flatMap((p) => [p.avg_ms ?? 0, p.max_ms ?? 0]);
  const top = Math.max(20, ...vals) * 1.15;
  const x = (t: number) => ((t - from) / Math.max(1, to - from)) * W;
  const y = (v: number) => H - (v / top) * H;
  const bw = Math.max(1.5, W / Math.max(points.length, 60) - 1);
  let line = "";
  let band = "";
  let prev: MonitorPoint | null = null;
  for (const p of points) {
    if (p.avg_ms == null) {
      prev = null;
      continue;
    }
    line += `${prev ? "L" : "M"}${x(p.t).toFixed(1)} ${y(p.avg_ms).toFixed(1)} `;
    prev = p;
  }
  const withMax = points.filter((p) => p.max_ms != null && p.avg_ms != null);
  if (withMax.length > 1) {
    band = withMax.map((p, i) => `${i ? "L" : "M"}${x(p.t).toFixed(1)} ${y(p.max_ms!).toFixed(1)}`).join(" ");
    band += " " + [...withMax].reverse().map((p) => `L${x(p.t).toFixed(1)} ${y(p.avg_ms!).toFixed(1)}`).join(" ") + " Z";
  }
  return (
    <svg className="chart chart--monitor" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label="Latência e falhas no período">
      {points.map((p, i) =>
        p.fail > 0 ? <rect key={i} x={x(p.t)} width={bw} y={H - Math.max(6, p.fail * H)} height={Math.max(6, p.fail * H)} className={p.fail >= 0.99 ? "tb--crit" : "tb--warn"} opacity={0.75} /> : null,
      )}
      {warn < top && <path d={`M0 ${y(warn)}H${W}`} className="chart__warn" />}
      {crit < top && <path d={`M0 ${y(crit)}H${W}`} className="chart__crit" />}
      {band && <path d={band} className="chart__band" />}
      <path d={line} className="chart__line" />
    </svg>
  );
}

/** Painel lateral do item selecionado: gráfico por período, números e eventos. */
export function Detail(props: {
  view: MonitorTargetView;
  target: MonitorTarget | undefined;
  onClose: () => void;
  onEdit: () => void;
  onDelete: () => void;
  onMtr: (host: string) => void;
}) {
  const v = props.view;
  const [range, setRange] = useState("24h");
  const [pts, setPts] = useState<MonitorPoint[]>([]);
  const [evs, setEvs] = useState<MonitorEvent[]>([]);
  const [confirm, setConfirm] = useState(false);
  const [tick, setTick] = useState(0);
  const secs = ranges.find((r) => r.id === range)!.secs;

  useEffect(() => {
    let alive = true;
    const load = () => {
      monitor.series(v.id, range).then((p) => alive && setPts(p)).catch(() => {});
      monitor.events(v.id, 30).then((e) => alive && setEvs(e)).catch(() => {});
    };
    load();
    const t = window.setInterval(load, 30_000);
    return () => {
      alive = false;
      window.clearInterval(t);
    };
  }, [v.id, range, tick]);
  useEffect(() => setConfirm(false), [v.id]);

  const now = Date.now() / 1000;
  const th = props.target?.thresholds ?? { warn_ms: 150, crit_ms: 250, warn_loss: 1, crit_loss: 5 };
  const host = props.target ? hostOf(props.target) : null;
  const ok = pts.filter((p) => p.avg_ms != null);
  const periodAvg = ok.length ? ok.reduce((a, p) => a + (p.avg_ms ?? 0), 0) / ok.length : null;
  const periodFail = pts.length ? pts.reduce((a, p) => a + p.fail, 0) / pts.length : null;

  return (
    <aside className={`detail panel detail--${v.status}`} aria-label={`Detalhes de ${v.name}`}>
      <header className="detail__head">
        <div className="detail__titles">
          <span className="tile__label">
            {v.status === "critical" ? "Crítico" : v.status === "warning" ? "Atenção" : v.status === "ok" ? "OK" : "Sem dados"} · {since(v.since)}
          </span>
          <h2 className="display-23">{v.name}</h2>
          <span className="muted mono small">{kindLabel(v.kind)} · {v.address}</span>
        </div>
        <button type="button" className="icon-btn" onClick={props.onClose} aria-label="Fechar detalhes">
          <X size={16} aria-hidden />
        </button>
      </header>
      {v.reason && v.status !== "ok" && <p className={`detail__reason txt--${v.status === "critical" ? "crit" : "warn"}`}>{v.reason}</p>}
      <div className="segmented" role="radiogroup" aria-label="Período">
        {ranges.map((r) => (
          <button key={r.id} type="button" role="radio" aria-checked={range === r.id} className="segmented__opt" onClick={() => setRange(r.id)}>
            {r.label}
          </button>
        ))}
      </div>
      <div>
        <Chart points={pts} from={now - secs} to={now} warn={th.warn_ms} crit={th.crit_ms} />
        <div className="chart__axis muted small mono">
          <span>{ranges.find((r) => r.id === range)!.label} atrás</span>
          <span>
            <span className="dot dot--warning" /> atenção {th.warn_ms} ms · <span className="dot dot--critical" /> crítico {th.crit_ms} ms
          </span>
          <span>agora</span>
        </div>
      </div>
      <dl className="detail__nums">
        <div><dt>Disponível</dt><dd>{periodFail == null ? "—" : `${br(100 - periodFail * 100, periodFail > 0 && periodFail < 1 ? 2 : 0)}%`}</dd></div>
        <div><dt>Média</dt><dd>{ms(periodAvg)}</dd></div>
        <div><dt>Perda</dt><dd>{v.last?.loss != null ? `${br(v.last.loss, 1)}%` : "—"}</dd></div>
        <div><dt>Jitter</dt><dd>{v.last?.jitter != null ? ms(v.last.jitter) : "—"}</dd></div>
        {v.last?.mos != null && <div><dt>MOS</dt><dd>{br(v.last.mos, 1)}</dd></div>}
      </dl>
      {v.last && (
        <p className="muted small">
          Última verificação {v.last_ts ? since(v.last_ts) : ""}: <span className="strong">{v.last.detail}</span>
          {typeof v.last.extra?.agent === "string" && ` · ${v.last.extra.agent}`}
          {typeof v.last.extra?.cert_days === "number" && ` · certificado vence em ${v.last.extra.cert_days} dias`}
        </p>
      )}
      <div className="detail__events">
        <h3 className="tile__label">Eventos</h3>
        {evs.length === 0 && <p className="muted small">Nenhum evento no período guardado.</p>}
        <ul>
          {evs.map((e) => (
            <li key={e.id}>
              <span className="mono muted small">{dateTime(e.ts * 1000)}</span>
              <Pill level={e.kind === "recovered" ? "ok" : e.level}>{e.kind === "recovered" ? "Normalizou" : e.kind === "down" ? "Caiu" : e.kind === "ip_changed" ? "IP" : e.level === "critical" ? "Crítico" : "Atenção"}</Pill>
              <span className="small">{e.detail}</span>
            </li>
          ))}
        </ul>
      </div>
      <div className="toolbar">
        <button
          type="button"
          className="btn btn--sm"
          onClick={() => {
            void monitor.checkNow(v.id);
            window.setTimeout(() => setTick((x) => x + 1), 6000);
          }}
        >
          <RefreshCw size={14} aria-hidden /> Verificar agora
        </button>
        {host && (
          <button type="button" className="btn btn--sm" onClick={() => props.onMtr(host)}>
            <Route size={14} aria-hidden /> Abrir MTR
          </button>
        )}
        {v.owner ? (
          <span className="muted small">Configurado no menu Yeastar</span>
        ) : (
          <button type="button" className="btn btn--sm" onClick={props.onEdit}>
            <Pencil size={14} aria-hidden /> Editar
          </button>
        )}
        {v.owner ? null : confirm ? (
          <button type="button" className="btn btn--sm btn--danger" onClick={props.onDelete}>
            Confirmar exclusão
          </button>
        ) : (
          <button type="button" className="icon-btn" onClick={() => setConfirm(true)} aria-label="Excluir" title="Excluir (apaga o histórico)">
            <Trash2 size={14} aria-hidden />
          </button>
        )}
      </div>
    </aside>
  );
}

/** Host para MTR a partir da verificação. */
export function hostOf(t: MonitorTarget): string | null {
  const c = t.check;
  const strip = (s: string) => s.replace(/^sips?:/, "").replace(/^.*@/, "").split(/[;/?]/)[0].replace(/:\d+$/, "");
  switch (c.kind) {
    case "ping":
    case "route":
      return c.host;
    case "sip":
    case "register":
      return strip(c.server);
    case "tcp":
      return c.host;
    case "http":
      try {
        return new URL(c.url).hostname;
      } catch {
        return null;
      }
    default:
      return "8.8.8.8";
  }
}
