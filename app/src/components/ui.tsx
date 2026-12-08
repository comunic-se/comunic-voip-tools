// Peças visuais compartilhadas do Sinal.
import type { ReactNode } from "react";
import { AlertTriangle, Check, CircleDashed, Loader2, OctagonAlert } from "lucide-react";
import { levelText, levelRank, type Finding, type Level } from "../lib/core";
import { t } from "../i18n";

export function Section(props: { id: string; title: string; subtitle?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className="panel" aria-labelledby={props.id}>
      <header className="section__head">
        <div className="section__titles">
          <h2 id={props.id} className="display-23">{props.title}</h2>
          {props.subtitle && <p className="muted">{props.subtitle}</p>}
        </div>
        {props.actions && <div className="section__actions">{props.actions}</div>}
      </header>
      {props.children}
    </section>
  );
}

export function LevelIcon({ level, size = 14 }: { level: Level; size?: number }) {
  const p = { size, strokeWidth: 2.4, "aria-hidden": true } as const;
  if (level === "ok") return <Check {...p} />;
  if (level === "warning") return <AlertTriangle {...p} />;
  if (level === "critical") return <OctagonAlert {...p} />;
  return <CircleDashed {...p} />;
}

export function Pill({ level, children }: { level: Level; children?: ReactNode }) {
  return (
    <span className={`pill pill--${level}`}>
      <LevelIcon level={level} size={12} />
      {children ?? levelText(level)}
    </span>
  );
}

/** Indicador do Status da Rede. `loading` mostra "Verificando…". */
export function Tile(props: {
  label: string;
  value?: ReactNode;
  sub?: ReactNode;
  level?: Level;
  loading?: boolean;
  mono?: boolean;
}) {
  const level = props.level ?? "no_data";
  return (
    <div className={`tile tile--${props.loading ? "loading" : level}`}>
      <span className="tile__label">{props.label}</span>
      {props.loading ? (
        <span className="tile__value tile__value--loading">
          <Loader2 size={16} className="spin" aria-hidden />{" "}{t("Verificando…")}
        </span>
      ) : (
        <span className={`tile__value${props.mono ? " mono" : ""}`}>{props.value ?? "—"}</span>
      )}
      {!props.loading && props.sub && <span className="tile__sub">{props.sub}</span>}
    </div>
  );
}

export function FindingList({ findings }: { findings: Finding[] }) {
  const sorted = [...findings].sort((a, b) => levelRank[b.level] - levelRank[a.level]);
  if (!sorted.length) return null;
  return (
    <ul className="findings">
      {sorted.map((f, i) => (
        <li key={i} className={`finding finding--${f.level}`}>
          <span className="finding__icon">
            <LevelIcon level={f.level} size={16} />
          </span>
          <div>
            <p className="strong">{f.title}</p>
            <p className="muted">{f.detail}</p>
            {f.action && <p className="finding__action">{f.action}</p>}
          </div>
        </li>
      ))}
    </ul>
  );
}

export function Progress({ value, label }: { value: number; label: string }) {
  return (
    <div className="progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(value * 100)} aria-label={label}>
      <div className="progress__bar" style={{ width: `${Math.max(2, Math.min(100, value * 100))}%` }} />
      <span className="progress__label">{label}</span>
    </div>
  );
}

/** Linha de tempo ao vivo (latência), com marca de perda. */
export function LiveChart({ values, height = 120, warn = 150, crit = 250, floor = 50 }: { values: (number | null)[]; height?: number; warn?: number; crit?: number; floor?: number }) {
  const W = 600;
  const nums = values.filter((v): v is number => v != null);
  const max = Math.max(floor, ...nums) * 1.15;
  const y = (v: number) => height - (v / max) * height;
  const step = W / Math.max(1, 59);
  const pts = values.slice(-60);
  let d = "";
  pts.forEach((v, i) => {
    if (v == null) return;
    d += `${d && pts[i - 1] != null ? "L" : "M"}${(i * step).toFixed(1)} ${y(v).toFixed(1)} `;
  });
  return (
    <svg className="chart" viewBox={`0 0 ${W} ${height}`} preserveAspectRatio="none" role="img" aria-label={t("Latência ao vivo")}>
      {warn < max && <path d={`M0 ${y(warn)}H${W}`} className="chart__warn" />}
      {crit < max && <path d={`M0 ${y(crit)}H${W}`} className="chart__crit" />}
      <path d={d} className="chart__line" />
      {pts.map((v, i) => (v == null ? <path key={i} d={`M${i * step} ${height - 10}V${height}`} className="chart__loss" /> : null))}
    </svg>
  );
}

/** Abas da página (o menu lateral só leva às páginas; o resto fica aqui dentro). */
export function Tabs<T extends string>(props: { tabs: { id: T; label: string; icon?: ReactNode }[]; value: T; onChange: (t: T) => void; label: string }) {
  return (
    <div className="tabs" role="tablist" aria-label={props.label}>
      {props.tabs.map((t) => (
        <button
          key={t.id}
          type="button"
          role="tab"
          aria-selected={props.value === t.id}
          className="tabs__tab"
          onClick={() => props.onChange(t.id)}
        >
          {t.icon}
          {t.label}
        </button>
      ))}
    </div>
  );
}

/** Formulário de uma linha: campo(s) + botão, que quebra em telas estreitas. */
export function InlineForm(props: { onSubmit: () => void; children: ReactNode }) {
  return (
    <form
      className="inline-form"
      onSubmit={(e) => {
        e.preventDefault();
        props.onSubmit();
      }}
    >
      {props.children}
    </form>
  );
}
