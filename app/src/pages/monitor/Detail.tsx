import { useEffect, useState } from "react";
import { Pencil, RefreshCw, Route, Trash2, X } from "lucide-react";
import { monitor, br, dateTime, since, type MonitorEvent, type MonitorPoint, type MonitorTarget, type MonitorTargetView } from "../../lib/core";
import { Pill } from "../../components/ui";
import { kindLabel } from "./TargetEditor";
import { t, N_ } from "../../i18n";

const ranges = [
  { id: "1h", label: "1 h", secs: 3600 },
  { id: "6h", label: "6 h", secs: 21600 },
  { id: "24h", label: "24 h", secs: 86400 },
  { id: "7d", label: N_("7 dias"), secs: 604800 },
  { id: "30d", label: N_("30 dias"), secs: 2592000 },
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
    <svg className="chart chart--monitor" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={t("Latência e falhas no período")}>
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
    <aside className={`detail panel detail--${v.status}`} aria-label={t("Detalhes de {name}", { name: v.name })}>
      <header className="detail__head">
        <div className="detail__titles">
          <span className="tile__label">
            {v.status === "critical" ? t("Crítico") : v.status === "warning" ? t("Atenção") : v.status === "ok" ? "OK" : t("Sem dados")} · {since(v.since)}
          </span>
          <h2 className="display-23">{v.name}</h2>
          <span className="muted mono small">{kindLabel(v.kind)} · {v.address}</span>
        </div>
        <button type="button" className="icon-btn" onClick={props.onClose} aria-label={t("Fechar detalhes")}>
          <X size={16} aria-hidden />
        </button>
      </header>
      {v.reason && v.status !== "ok" && <p className={`detail__reason txt--${v.status === "critical" ? "crit" : "warn"}`}>{v.reason}</p>}
      <div className="segmented" role="radiogroup" aria-label={t("Período")}>
        {ranges.map((r) => (
          <button key={r.id} type="button" role="radio" aria-checked={range === r.id} className="segmented__opt" onClick={() => setRange(r.id)}>
            {r.label}
          </button>
        ))}
      </div>
      <div>
        <Chart points={pts} from={now - secs} to={now} warn={th.warn_ms} crit={th.crit_ms} />
        <div className="chart__axis muted small mono">
          <span>{t("{label} atrás", { label: t(ranges.find((r) => r.id === range)!.label) })}</span>
          <span>
            <span className="dot dot--warning" />{" "}{t("atenção {warn_ms} ms", { warn_ms: th.warn_ms })} ·{" "}<span className="dot dot--critical" />{" "}{t("crítico {crit_ms} ms", { crit_ms: th.crit_ms })}
          </span>
          <span>{t("agora")}</span>
        </div>
      </div>
      <dl className="detail__nums">
        <div><dt>{t("Disponível")}</dt><dd>{periodFail == null ? "—" : `${br(100 - periodFail * 100, periodFail > 0 && periodFail < 1 ? 2 : 0)}%`}</dd></div>
        <div><dt>{t("Média")}</dt><dd>{ms(periodAvg)}</dd></div>
        <div><dt>{t("Perda")}</dt><dd>{v.last?.loss != null ? `${br(v.last.loss, 1)}%` : "—"}</dd></div>
        <div><dt>{t("Jitter")}</dt><dd>{v.last?.jitter != null ? ms(v.last.jitter) : "—"}</dd></div>
        {v.last?.mos != null && <div><dt>MOS</dt><dd>{br(v.last.mos, 1)}</dd></div>}
      </dl>
      {v.last && (
        <p className="muted small">
          {t("Última verificação")}{" "}{v.last_ts ? since(v.last_ts) : ""}: <span className="strong">{v.last.detail}</span>
          {typeof v.last.extra?.agent === "string" && ` · ${v.last.extra.agent}`}
          {typeof v.last.extra?.cert_days === "number" && t(" · certificado vence em {cert_days} dias", { cert_days: v.last.extra.cert_days })}
        </p>
      )}
      <div className="detail__events">
        <h3 className="tile__label">{t("Eventos")}</h3>
        {evs.length === 0 && <p className="muted small">{t("Nenhum evento no período guardado.")}</p>}
        <ul>
          {evs.map((e) => (
            <li key={e.id}>
              <span className="mono muted small">{dateTime(e.ts * 1000)}</span>
              <Pill level={e.kind === "recovered" ? "ok" : e.level}>{e.kind === "recovered" ? t("Normalizou") : e.kind === "down" ? t("Caiu") : e.kind === "ip_changed" ? "IP" : e.level === "critical" ? t("Crítico") : t("Atenção")}</Pill>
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
          <RefreshCw size={14} aria-hidden />{" "}{t("Verificar agora")}
        </button>
        {host && (
          <button type="button" className="btn btn--sm" onClick={() => props.onMtr(host)}>
            <Route size={14} aria-hidden />{" "}{t("Abrir MTR")}
          </button>
        )}
        {v.owner ? (
          <span className="muted small">{t("Configurado no menu Yeastar")}</span>
        ) : (
          <button type="button" className="btn btn--sm" onClick={props.onEdit}>
            <Pencil size={14} aria-hidden />{" "}{t("Editar")}
          </button>
        )}
        {v.owner ? null : confirm ? (
          <button type="button" className="btn btn--sm btn--danger" onClick={props.onDelete}>
            {t("Confirmar exclusão")}
          </button>
        ) : (
          <button type="button" className="icon-btn" onClick={() => setConfirm(true)} aria-label={t("Excluir")} title={t("Excluir (apaga o histórico)")}>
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
