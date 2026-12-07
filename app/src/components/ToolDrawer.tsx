// Painel lateral com Ping ou MTR ao vivo (aberto a partir do scanner ou de outras telas).
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { core, br, errorText, newJob, type MtrSnapshot, type PingUpdate } from "../lib/core";

/** Milissegundos: uma casa decimal abaixo de 10 ms (rede local), inteiro acima. */
const ms = (v: number | null) => br(v, v != null && v < 10 ? 1 : 0);
import { FindingList, LiveChart, Tile } from "./ui";
import { t } from "../i18n";

export type Tool = { kind: "ping" | "mtr"; target: string };

export function ToolDrawer({ tool, onClose }: { tool: Tool; onClose: () => void }) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose]);
  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <aside className="drawer" role="dialog" aria-modal="true" aria-label={`${tool.kind === "ping" ? t("Ping") : "MTR"} ${tool.target}`} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{tool.kind === "ping" ? t("Ping contínuo") : t("MTR (traceroute contínuo)")}</span>
            <h2 className="display-23 mono">{tool.target}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={onClose} aria-label={t("Fechar")}>
            <X size={18} aria-hidden />
          </button>
        </header>
        {tool.kind === "ping" ? <PingView target={tool.target} /> : <MtrView target={tool.target} />}
      </aside>
    </div>
  );
}

function useJob<T>(start: (job: string, on: (e: T) => void) => Promise<void>, deps: unknown[]) {
  const [last, setLast] = useState<T | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    const job = newJob("tool");
    setLast(null);
    setErr(null);
    start(job, setLast).catch((e) => setErr(errorText(e)));
    return () => void core.cancelJob(job);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  return { last, err };
}

function PingView({ target }: { target: string }) {
  const [series, setSeries] = useState<(number | null)[]>([]);
  const { last, err } = useJob<PingUpdate>(
    (job, on) =>
      core.startPing(target, job, (u) => {
        on(u);
        setSeries((s) => [...s.slice(-59), u.rtt_ms]);
      }),
    [target],
  );
  const lvl = (ok: boolean, warn: boolean) => (ok ? "ok" : warn ? "warning" : "critical");
  return (
    <div className="drawer__body">
      {err && <p className="error">{err}</p>}
      <LiveChart values={series} />
      {last && (
        <div className="tiles tiles--2">
          <Tile label={t("Última")} value={last.rtt_ms != null ? `${br(last.rtt_ms, 1)} ms` : t("Perdido")} level={last.rtt_ms != null ? "ok" : "critical"} />
          <Tile label={t("Média")} value={`${br(last.avg_ms, 1)} ms`} sub={t("mín {best_ms} · máx {worst_ms}", { best_ms: br(last.best_ms, 1), worst_ms: br(last.worst_ms, 1) })} level={lvl((last.avg_ms ?? 0) < 100, (last.avg_ms ?? 0) < 150)} />
          <Tile label={t("Perda")} value={`${br(last.loss_pct, 1)}%`} sub={t("{received} de {sent}", { received: last.received, sent: last.sent })} level={lvl(last.loss_pct < 1, last.loss_pct < 2)} />
          <Tile label={t("Jitter")} value={`${br(last.jitter_ms, 1)} ms`} level={lvl(last.jitter_ms < 20, last.jitter_ms < 30)} />
          <Tile label={t("MOS · G.711")} value={br(last.mos, 1)} sub={last.mos_label ?? undefined} level={last.mos == null ? "no_data" : lvl(last.mos >= 4, last.mos >= 3.6)} />
        </div>
      )}
      {!last && !err && <p className="muted">{t("Enviando pacotes…")}</p>}
    </div>
  );
}

function MtrView({ target }: { target: string }) {
  const { last, err } = useJob<MtrSnapshot>((job, on) => core.startMtr(target, job, on), [target]);
  return (
    <div className="drawer__body">
      {err && <p className="error">{err}</p>}
      {!last && !err && <p className="muted">{t("Descobrindo o caminho…")}</p>}
      {last && (
        <>
          <div className="table-wrap">
            <table className="table table--dense">
              <thead>
                <tr>
                  <th className="num">#</th>
                  <th>{t("Salto")}</th>
                  <th className="num">{t("Perda")}</th>
                  <th className="num">{t("Enviados")}</th>
                  <th className="num">{t("Últ.")}</th>
                  <th className="num">{t("Méd.")}</th>
                  <th className="num">{t("Mín.")}</th>
                  <th className="num">{t("Máx.")}</th>
                  <th className="num">{t("Jitter")}</th>
                </tr>
              </thead>
              <tbody>
                {last.hops.map((h) => (
                  <tr key={h.ttl} className={h.loss_pct >= 10 && h.received > 0 ? "row--warn" : undefined}>
                    <td className="num">{h.ttl}</td>
                    <td>
                      <div className="cell-main">
                        <span className="mono">{h.addr ?? "???"}</span>
                        {h.host && <span className="muted">{h.host}</span>}
                      </div>
                    </td>
                    <td className="num">{br(h.loss_pct, 0)}%</td>
                    <td className="num">{h.sent}</td>
                    <td className="num mono">{ms(h.last_ms)}</td>
                    <td className="num mono">{ms(h.avg_ms)}</td>
                    <td className="num mono">{ms(h.best_ms)}</td>
                    <td className="num mono">{ms(h.worst_ms)}</td>
                    <td className="num mono">{br(h.jitter_ms, 1)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <FindingList findings={last.findings} />
          <p className="muted">{t("Rodada {round}. Perda que aparece só no meio do caminho e some no destino é limitação do roteador, não problema.", { round: last.round })}</p>
        </>
      )}
    </div>
  );
}
