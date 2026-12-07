import { useEffect, useMemo, useRef, useState } from "react";
import { Activity, Globe, Radar, Route, Search, Square } from "lucide-react";
import { core, br, errorText, ipKey, newJob, type ScanEvent, type ScanHost } from "../../lib/core";
import { Progress, Section } from "../../components/ui";
import type { Tool } from "../../components/ToolDrawer";
import { t } from "../../i18n";

/** Scanner de rede: dispositivos, fabricante, modelo, portas — com Ping, MTR e acesso web. */
export function Scanner({ onTool }: { onTool: (t: Tool) => void }) {
  const [range, setRange] = useState("");
  const [hosts, setHosts] = useState<ScanHost[]>([]);
  const [job, setJob] = useState<string | null>(null);
  const [prog, setProg] = useState<{ phase: string; done: number; total: number } | null>(null);
  const [summary, setSummary] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [onlyVoip, setOnlyVoip] = useState(false);
  const seen = useRef(new Set<string>());

  useEffect(() => {
    core.scanDefaultRange().then((r) => r && setRange((cur) => cur || r)).catch(() => {});
  }, []);

  async function start() {
    const id = newJob("scan");
    setJob(id);
    setErr(null);
    setSummary(null);
    setHosts([]);
    seen.current.clear();
    const on = (e: ScanEvent) => {
      if (e.event === "started") setProg({ phase: t("Procurando dispositivos"), done: 0, total: e.total });
      else if (e.event === "progress") setProg({ phase: e.phase, done: e.done, total: e.total });
      else if (e.event === "host") {
        const { event: _e, ...h } = e;
        if (!seen.current.has(h.ip)) {
          seen.current.add(h.ip);
          setHosts((hs) => [...hs, h].sort((a, b) => ipKey(a.ip) - ipKey(b.ip)));
        }
      } else if (e.event === "finished") setSummary(t("{found} dispositivo(s) em {seconds} s", { found: e.found, seconds: br(e.seconds, 0) }));
      else if (e.event === "failed") setErr(e.message);
    };
    try {
      await core.startScan(range, id, on);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
      setProg(null);
    }
  }

  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return hosts.filter(
      (h) =>
        (!onlyVoip || h.voip) &&
        (!q || [h.ip, h.mac, h.vendor, h.hostname, h.kind, h.sip_agent, h.web_title].some((v) => v?.toLowerCase().includes(q))),
    );
  }, [hosts, filter, onlyVoip]);
  const voipCount = hosts.filter((h) => h.voip).length;

  return (
    <Section
      id="t-scan"
      title={t("Scanner de rede")}
      subtitle={t("Dispositivos conectados, fabricante, modelo, serviços e portas abertas.")}
      actions={
        <>
          <label className="field field--inline">
            <span>{t("Faixa")}</span>
            <input className="input input--sm mono" value={range} onChange={(e) => setRange(e.target.value)} placeholder="192.168.0.0/24" disabled={!!job} />
          </label>
          {job ? (
            <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
              <Square size={14} aria-hidden />{" "}{t("Parar")}
            </button>
          ) : (
            <button type="button" className="btn btn--primary" onClick={start} disabled={!range.trim()}>
              <Radar size={15} aria-hidden />{" "}{t("Varrer rede")}
            </button>
          )}
        </>
      }
    >
      {prog && <Progress value={prog.total ? prog.done / prog.total : 0} label={t("{phase} · {done} de {total}", { phase: prog.phase, done: prog.done, total: prog.total })} />}
      {err && <p className="error">{err}</p>}
      {hosts.length > 0 && (
        <div className="toolbar">
          <label className="search search--sm">
            <Search size={15} aria-hidden />
            <span className="sr-only">{t("Filtrar dispositivos")}</span>
            <input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder={t("Filtrar por IP, MAC, fabricante, modelo…")} />
          </label>
          <label className="check">
            <input type="checkbox" checked={onlyVoip} onChange={(e) => setOnlyVoip(e.target.checked)} />
            {t("Só telefonia ({voipCount})", { voipCount })}
          </label>
          <span className="muted">{summary ?? t("{n} encontrado(s)", { n: hosts.length })}</span>
        </div>
      )}
      {!hosts.length && !prog && !err && <p className="muted">{t("Varre a faixa acima: ping, SIP na porta 5060, tabela ARP e portas comuns.")}</p>}
      {shown.length > 0 && (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>IP</th>
                <th>{t("Dispositivo")}</th>
                <th>{t("Fabricante / MAC")}</th>
                <th>{t("Portas")}</th>
                <th className="num">{t("Latência")}</th>
                <th><span className="sr-only">{t("Ações")}</span></th>
              </tr>
            </thead>
            <tbody>
              {shown.map((h) => (
                <tr key={h.ip} className={h.voip ? "row--voip" : undefined}>
                  <td className="mono">{h.ip}</td>
                  <td>
                    <div className="cell-main">
                      <span className="strong">{h.kind}{h.voip && <span className="badge badge--accent">VoIP</span>}</span>
                      <span className="muted">{h.sip_agent ?? h.web_title ?? h.hostname ?? ""}</span>
                    </div>
                  </td>
                  <td>
                    <div className="cell-main">
                      <span>{h.vendor ?? "—"}</span>
                      <span className="muted mono">{h.mac ?? ""}</span>
                    </div>
                  </td>
                  <td>
                    <div className="chips">
                      {h.ports.map((p) => (
                        <span key={p.port} className="chip mono" title={t(p.service)}>{p.port}</span>
                      ))}
                    </div>
                  </td>
                  <td className="num mono">{h.rtt_ms != null ? `${br(h.rtt_ms, 1)} ms` : "—"}</td>
                  <td>
                    <div className="row-actions">
                      <button type="button" className="icon-btn" title={t("Ping")} aria-label={t("Ping em {ip}", { ip: h.ip })} onClick={() => onTool({ kind: "ping", target: h.ip })}>
                        <Activity size={16} aria-hidden />
                      </button>
                      <button type="button" className="icon-btn" title="MTR" aria-label={t("MTR até {ip}", { ip: h.ip })} onClick={() => onTool({ kind: "mtr", target: h.ip })}>
                        <Route size={16} aria-hidden />
                      </button>
                      <button type="button" className="icon-btn" title={h.web_url ? t("Abrir {web_url}", { web_url: h.web_url }) : t("Sem interface web")} aria-label={t("Abrir a interface web de {ip}", { ip: h.ip })} disabled={!h.web_url} onClick={() => h.web_url && core.openWeb(h.web_url)}>
                        <Globe size={16} aria-hidden />
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Section>
  );
}
