import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Bell, FileUp, Globe, Network, Phone, Plus, Server, ShieldCheck, X } from "lucide-react";
import {
  core,
  monitor,
  br,
  errorText,
  since,
  type Level,
  type AppPrefs,
  type MonitorConfig,
  type MonitorStatus,
  type MonitorTarget,
  type MonitorTargetView,
} from "../lib/core";
import { Pill } from "../components/ui";
import { ToolDrawer, type Tool } from "../components/ToolDrawer";
import { TargetEditor, kindLabel, newTarget } from "./monitor/TargetEditor";
import { notify } from "../lib/phone";
import { Settings } from "./monitor/Settings";
import { Detail, ms } from "./monitor/Detail";
import { t, tn, N_, rich } from "../i18n";

const statusText: Record<Level, string> = { critical: N_("Crítico"), warning: N_("Atenção"), ok: "OK", no_data: N_("Aguardando") };
const order: Record<Level, number> = { critical: 0, warning: 1, no_data: 2, ok: 3 };

function Spark({ values, level }: { values: (number | null)[]; level: Level }) {
  const W = 120;
  const H = 34;
  const nums = values.filter((v): v is number => v != null);
  const top = Math.max(10, ...nums) * 1.2;
  const step = W / 39;
  let d = "";
  values.forEach((v, i) => {
    if (v == null) return;
    d += `${d && values[i - 1] != null ? "L" : "M"}${(i * step).toFixed(1)} ${(H - 2 - (v / top) * (H - 4)).toFixed(1)} `;
  });
  return (
    <svg className={`spark-line spark-line--${level}`} viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden>
      {values.map((v, i) => (v == null ? <rect key={i} x={i * step - 1} y={0} width={2.5} height={H} className="tb--crit" opacity={0.7} /> : null))}
      <path d={d} />
    </svg>
  );
}

/** Monitor 24/7: lista ao vivo, detalhes e alertas; continua na bandeja com a janela fechada. */
export function Monitor({ active }: { active: boolean }) {
  const [prefs, setPrefs] = useState<AppPrefs | null>(null);
  const [status, setStatus] = useState<MonitorStatus | null>(null);
  const [config, setConfig] = useState<MonitorConfig | null>(null);
  const [err, setErrState] = useState<string | null>(null);
  const lastErr = useRef<string | null>(null);
  // o erro também vira aviso flutuante (a mensagem do topo pode estar fora da tela)
  const setErr = (e: string | null) => {
    if (e && e !== lastErr.current) notify("error", e);
    lastErr.current = e;
    setErrState(e);
  };
  const [sel, setSel] = useState<string | null>(null);
  const [editing, setEditing] = useState<MonitorTarget | null>(null);
  const [settings, setSettings] = useState(false);
  const [importing, setImporting] = useState(false);
  const [tool, setTool] = useState<Tool | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [s, c] = await Promise.all([monitor.status(), config ? Promise.resolve(config) : monitor.config()]);
      setStatus(s);
      setConfig(c);
      setErr(null);
    } catch (e) {
      setErr(errorText(e));
    }
  }, [config]);

  useEffect(() => {
    if (!active) return;
    monitor.prefs().then(setPrefs).catch(() => setPrefs(null));
    void refresh();
    const timer = window.setInterval(() => document.visibilityState === "visible" && void refresh(), 5000);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  async function save(c: MonitorConfig) {
    const saved = await monitor.saveConfig(c);
    setConfig(saved);
    setStatus(await monitor.status());
    return saved;
  }

  async function saveTarget(tg: MonitorTarget | MonitorTarget[]) {
    if (!config) return;
    const list = Array.isArray(tg) ? tg : [tg];
    const added = list.filter((x) => !x.id);
    let targets = config.targets.map((x) => list.find((y) => y.id && y.id === x.id) ?? x);
    targets = [...targets, ...added];
    const saved = await save({ ...config, targets });
    setEditing(null);
    if (added.length === 1) setSel(saved.targets[saved.targets.length - 1]?.id ?? null);
    if (added.length > 1) notify("info", t("{length} itens adicionados ao Monitor.", { length: added.length }));
  }

  async function remove(id: string) {
    if (!config) return;
    await save({ ...config, targets: config.targets.filter((tg) => tg.id !== id) });
    setSel(null);
  }

  async function changePrefs(p: AppPrefs) {
    setErr(null);
    try {
      setPrefs(await monitor.setPrefs(p.close_to_tray, p.autostart));
    } catch (e) {
      setErr(errorText(e));
    }
  }

  async function quickGateway() {
    const tg = newTarget("ping");
    tg.name = t("Gateway");
    try {
      const s = await core.localStatus();
      if (s.gateway) tg.check = { kind: "ping", host: s.gateway };
    } catch {
      /* preenche à mão */
    }
    setEditing(tg);
  }

  const groups = useMemo(() => [...new Set((config?.targets ?? []).map((tg) => tg.group).filter(Boolean))].sort(), [config]);
  const views = useMemo(() => status?.targets ?? [], [status]);
  const counts = { critical: 0, warning: 0, ok: 0, no_data: 0 } as Record<Level, number>;
  views.filter((v) => v.enabled).forEach((v) => counts[v.status]++);
  const byGroup = useMemo(() => {
    const m = new Map<string, MonitorTargetView[]>();
    [...views].sort((a, b) => order[a.status] - order[b.status] || a.name.localeCompare(b.name)).forEach((v) => m.set(v.group, [...(m.get(v.group) ?? []), v]));
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [views]);
  const selected = views.find((v) => v.id === sel) ?? null;

  return (
    <div className="page">
      <header className="page__head">
        <div className="monitor__title">
          <h1 className="display-37">{t("Monitor")}</h1>
          <span className="muted">{status ? tn(status.targets.length, "{n} item · {host}", "{n} itens · {host}", { host: status.host }) : t("Conectando…")}</span>
        </div>
        <div className="section__actions">
          {counts.critical > 0 && <Pill level="critical">{tn(counts.critical, "{n} crítico", "{n} críticos")}</Pill>}
          {counts.warning > 0 && <Pill level="warning">{t("{n} atenção", { n: counts.warning })}</Pill>}
          {counts.ok > 0 && <Pill level="ok">{counts.ok} OK</Pill>}
          <button type="button" className="btn btn--sm" onClick={() => setImporting(true)} disabled={!config}>
            <FileUp size={14} aria-hidden />{" "}{t("Importar lista")}
          </button>
          <button type="button" className="btn btn--sm" onClick={() => setSettings(true)} disabled={!config}>
            <Bell size={14} aria-hidden />{" "}{t("Alertas")}
          </button>
          <button type="button" className="btn btn--primary" onClick={() => setEditing(newTarget())} disabled={!config}>
            <Plus size={15} aria-hidden />{" "}{t("Adicionar")}
          </button>
        </div>
      </header>

      <div className={`service-bar service-bar--${status && status.targets.length ? "embedded" : "off"}`}>
        <ShieldCheck size={18} aria-hidden />
        <div>
          <p className="strong">{status && status.targets.length ? t("Monitor ativo neste computador") : t("Monitor sem itens")}</p>
          <p className="muted small">
            {prefs?.close_to_tray ? t("Ao fechar a janela ele continua na bandeja (perto do relógio) e segue avisando.") : t("Ao fechar a janela o monitor para.")}
            {status?.webhook ? t(" Webhook ligado.") : ""}
            {status?.email ? t(" E-mail ligado.") : ""}
          </p>
        </div>
        {prefs && (
          <div className="service-bar__opts push-right">
            <label className="check">
              <input type="checkbox" checked={prefs.close_to_tray} onChange={(e) => changePrefs({ ...prefs, close_to_tray: e.target.checked })} />
              {t("Continuar na bandeja ao fechar")}
            </label>
            <label className="check">
              <input type="checkbox" checked={prefs.autostart} onChange={(e) => changePrefs({ ...prefs, autostart: e.target.checked })} />
              {t("Iniciar com o sistema")}
            </label>
          </div>
        )}
      </div>
      {err && <p className="error">{err}</p>}

      {config && views.length === 0 && (
        <section className="panel">
          <h2 className="display-23">{t("O que você quer vigiar?")}</h2>
          <p className="muted">{t("Comece pelo básico de um cliente de telefonia IP. Dá para mudar tudo depois.")}</p>
          <div className="quick-add">
            <button type="button" className="kind-opt" onClick={quickGateway}>
              <Network size={18} aria-hidden />
              <span className="strong">{t("Gateway")}</span>
              <span className="muted small">{t("O roteador do cliente (rede local).")}</span>
            </button>
            <button
              type="button"
              className="kind-opt"
              onClick={() => saveTarget({ ...newTarget("internet"), name: t("Link de internet") }).catch((e) => setErr(errorText(e)))}
            >
              <Globe size={18} aria-hidden />
              <span className="strong">{t("Link de internet")}</span>
              <span className="muted small">{t("Troca de IP e velocidade a cada hora.")}</span>
            </button>
            <button type="button" className="kind-opt" onClick={() => setEditing({ ...newTarget("sip"), name: "PABX" })}>
              <Phone size={18} aria-hidden />
              <span className="strong">PABX</span>
              <span className="muted small">{t("SIP respondendo (OPTIONS).")}</span>
            </button>
            <button type="button" className="kind-opt" onClick={() => setEditing({ ...newTarget("http"), name: t("Painel web") })}>
              <Server size={18} aria-hidden />
              <span className="strong">{t("Site ou painel")}</span>
              <span className="muted small">{t("Página e certificado.")}</span>
            </button>
          </div>
        </section>
      )}

      {views.length > 0 && (
        <div className={`monitor${selected ? " monitor--split" : ""}`}>
          <div className="panel monitor__list">
            {byGroup.map(([group, list]) => (
              <div key={group || "_"} className="monitor__group">
                {group && <h2 className="tile__label">{group}</h2>}
                <ul role="list">
                  {list.map((v) => (
                    <li key={v.id}>
                      <button type="button" className={`mrow mrow--${v.enabled ? v.status : "paused"}${sel === v.id ? " is-selected" : ""}`} onClick={() => setSel(sel === v.id ? null : v.id)} aria-pressed={sel === v.id}>
                        <span className={`dot dot--${v.enabled ? v.status : "no_data"}`} aria-hidden />
                        <span className="mrow__who">
                          <span className="strong">{v.name}</span>
                          <span className="muted mono small">{v.address}</span>
                        </span>
                        <span className="mrow__lat">
                          <span className="tile__label">{v.kind === "internet" ? t("Link") : t("Latência")}</span>
                          <span className="mrow__value">{v.last?.ms != null ? ms(v.last.ms) : v.last ? (v.last.ok ? "OK" : "—") : "—"}</span>
                        </span>
                        <Spark values={v.spark} level={v.status} />
                        <span className="mrow__nums small muted">
                          {v.kind === "ping" && v.last?.ok ? (
                            <>
                              {t("Perda {loss}% · Jitter {jitter}", { loss: br(v.last.loss, 1), jitter: br(v.last.jitter, 1) })}
                              <br />MOS {br(v.last.mos, 1)}
                            </>
                          ) : (
                            <>
                              {kindLabel(v.kind)}
                              <br />
                              {v.last?.detail ?? ""}
                            </>
                          )}
                        </span>
                        <span className="mrow__up small">
                          <span className="tile__label">24 h</span>
                          <span className="mono">{v.day.uptime != null ? `${br(v.day.uptime, v.day.uptime < 100 && v.day.uptime > 0 ? 2 : 0)}%` : "—"}</span>
                        </span>
                        <span className="mrow__status">
                          {!v.enabled ? <span className="chip">{t("Pausado")}</span> : v.status === "no_data" && v.last && !v.last.ok ? <Pill level="warning">{t("Confirmando")}</Pill> : <Pill level={v.status}>{t(statusText[v.status])}</Pill>}
                          <span className="muted small">{v.status === "ok" || !v.enabled ? since(v.since) : v.reason || v.last?.reason}</span>
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
          {selected && (
            <Detail
              view={selected}
              target={config?.targets.find((tg) => tg.id === selected.id)}
              onClose={() => setSel(null)}
              onEdit={() => setEditing(config?.targets.find((tg) => tg.id === selected.id) ?? null)}
              onDelete={() => remove(selected.id).catch((e) => setErr(errorText(e)))}
              onMtr={(host) => setTool({ kind: "mtr", target: host })}
            />
          )}
        </div>
      )}

      {editing && <TargetEditor target={editing} groups={groups} onSave={saveTarget} onClose={() => setEditing(null)} />}
      {settings && config && <Settings config={config} onSave={async (c) => void (await save(c))} onClose={() => setSettings(false)} />}
      {importing && config && <ImportList config={config} onSave={save} onClose={() => setImporting(false)} />}
      {tool && <ToolDrawer tool={tool} onClose={() => setTool(null)} />}
    </div>
  );
}

/** Importa vários itens colando uma lista: "nome;endereço;tipo;grupo". */
function ImportList(props: { config: MonitorConfig; onSave: (c: MonitorConfig) => Promise<MonitorConfig>; onClose: () => void }) {
  const [text, setText] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const parsed = useMemo(() => {
    const out: MonitorTarget[] = [];
    const bad: number[] = [];
    text.split(/\r?\n/).forEach((line, i) => {
      const l = line.trim();
      if (!l || l.startsWith("#") || /^nome[;,]/i.test(l)) return;
      const [name, addr, kindRaw = "ping", group = ""] = l.split(/[;\t]/).map((x) => x.trim());
      const kind = kindRaw.toLowerCase();
      if (!addr) return bad.push(i + 1);
      const tg = newTarget("ping");
      tg.name = name || addr;
      tg.group = group;
      if (kind === "sip" || kind.startsWith("sip/")) tg.check = { kind: "sip", server: addr, transport: kind.endsWith("tcp") ? "tcp" : kind.endsWith("tls") ? "tls" : "udp" };
      else if (kind.startsWith("tcp") || kind.startsWith("tls")) {
        const port = Number(kind.split(":")[1] ?? (kind.startsWith("tls") ? 443 : 80));
        tg.check = { kind: "tcp", host: addr, port, tls: kind.startsWith("tls") };
      } else if (kind === "http" || kind === "web" || addr.startsWith("http")) tg.check = { kind: "http", url: addr.startsWith("http") ? addr : `https://${addr}`, expect: null };
      else if (kind === "ping") tg.check = { kind: "ping", host: addr };
      else return bad.push(i + 1);
      out.push(tg);
    });
    return { out, bad };
  }, [text]);

  async function save() {
    try {
      await props.onSave({ ...props.config, targets: [...props.config.targets, ...parsed.out] });
      props.onClose();
    } catch (e) {
      setErr(errorText(e));
    }
  }

  return (
    <div className="drawer-backdrop" onClick={props.onClose}>
      <aside className="drawer drawer--form" role="dialog" aria-modal="true" aria-label={t("Importar lista")} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{t("Monitor")}</span>
            <h2 className="display-23">{t("Importar lista")}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={props.onClose} aria-label={t("Fechar")}>
            <X size={18} aria-hidden />
          </button>
        </header>
        <div className="drawer__body">
          <p className="muted small">
            {rich("Uma linha por item, separado por ponto e vírgula (ou cole direto do Excel): <code>nome;endereço;tipo;grupo</code>. Tipos: <code>ping</code> (padrão), <code>sip</code>, <code>sip/tcp</code>, <code>sip/tls</code>, <code>tcp:5060</code>, <code>tls:5061</code>, <code>web</code>.")}
          </p>
          <textarea
            className="input textarea mono"
            rows={12}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={t("PABX Matriz;pabx.cliente.com.br;sip;Cliente X\nGateway Matriz;192.168.0.1;ping;Cliente X\nPainel Yeastar;https://pabx.cliente.com.br;web;Cliente X")}
          />
          <p className="muted small">
            {t("{length} item(ns) reconhecido(s)", { length: parsed.out.length })}{parsed.bad.length ? t(" · linhas ignoradas: {v0}", { v0: parsed.bad.join(", ") }) : ""}
          </p>
          {err && <p className="error">{err}</p>}
          <div className="toolbar">
            <button type="button" className="btn btn--primary" disabled={!parsed.out.length} onClick={save}>
              {t("Adicionar")} {parsed.out.length || ""}
            </button>
            <button type="button" className="btn" onClick={props.onClose}>
              {t("Cancelar")}
            </button>
          </div>
        </div>
      </aside>
    </div>
  );
}
