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

const statusText: Record<Level, string> = { critical: "Crítico", warning: "Atenção", ok: "OK", no_data: "Aguardando" };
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
    const t = window.setInterval(() => document.visibilityState === "visible" && void refresh(), 5000);
    return () => window.clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  async function save(c: MonitorConfig) {
    const saved = await monitor.saveConfig(c);
    setConfig(saved);
    setStatus(await monitor.status());
    return saved;
  }

  async function saveTarget(t: MonitorTarget | MonitorTarget[]) {
    if (!config) return;
    const list = Array.isArray(t) ? t : [t];
    const added = list.filter((x) => !x.id);
    let targets = config.targets.map((x) => list.find((y) => y.id && y.id === x.id) ?? x);
    targets = [...targets, ...added];
    const saved = await save({ ...config, targets });
    setEditing(null);
    if (added.length === 1) setSel(saved.targets[saved.targets.length - 1]?.id ?? null);
    if (added.length > 1) notify("info", `${added.length} itens adicionados ao Monitor.`);
  }

  async function remove(id: string) {
    if (!config) return;
    await save({ ...config, targets: config.targets.filter((t) => t.id !== id) });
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
    const t = newTarget("ping");
    t.name = "Gateway";
    try {
      const s = await core.localStatus();
      if (s.gateway) t.check = { kind: "ping", host: s.gateway };
    } catch {
      /* preenche à mão */
    }
    setEditing(t);
  }

  const groups = useMemo(() => [...new Set((config?.targets ?? []).map((t) => t.group).filter(Boolean))].sort(), [config]);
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
          <h1 className="display-37">Monitor</h1>
          <span className="muted">{status ? `${status.targets.length} ${status.targets.length === 1 ? "item" : "itens"} · ${status.host}` : "Conectando…"}</span>
        </div>
        <div className="section__actions">
          {counts.critical > 0 && <Pill level="critical">{counts.critical} crítico{counts.critical > 1 ? "s" : ""}</Pill>}
          {counts.warning > 0 && <Pill level="warning">{counts.warning} atenção</Pill>}
          {counts.ok > 0 && <Pill level="ok">{counts.ok} OK</Pill>}
          <button type="button" className="btn btn--sm" onClick={() => setImporting(true)} disabled={!config}>
            <FileUp size={14} aria-hidden /> Importar lista
          </button>
          <button type="button" className="btn btn--sm" onClick={() => setSettings(true)} disabled={!config}>
            <Bell size={14} aria-hidden /> Alertas
          </button>
          <button type="button" className="btn btn--primary" onClick={() => setEditing(newTarget())} disabled={!config}>
            <Plus size={15} aria-hidden /> Adicionar
          </button>
        </div>
      </header>

      <div className={`service-bar service-bar--${status && status.targets.length ? "embedded" : "off"}`}>
        <ShieldCheck size={18} aria-hidden />
        <div>
          <p className="strong">{status && status.targets.length ? "Monitor ativo neste computador" : "Monitor sem itens"}</p>
          <p className="muted small">
            {prefs?.close_to_tray ? "Ao fechar a janela ele continua na bandeja (perto do relógio) e segue avisando." : "Ao fechar a janela o monitor para."}
            {status?.webhook ? " Webhook ligado." : ""}
            {status?.email ? " E-mail ligado." : ""}
          </p>
        </div>
        {prefs && (
          <div className="service-bar__opts push-right">
            <label className="check">
              <input type="checkbox" checked={prefs.close_to_tray} onChange={(e) => changePrefs({ ...prefs, close_to_tray: e.target.checked })} />
              Continuar na bandeja ao fechar
            </label>
            <label className="check">
              <input type="checkbox" checked={prefs.autostart} onChange={(e) => changePrefs({ ...prefs, autostart: e.target.checked })} />
              Iniciar com o sistema
            </label>
          </div>
        )}
      </div>
      {err && <p className="error">{err}</p>}

      {config && views.length === 0 && (
        <section className="panel">
          <h2 className="display-23">O que você quer vigiar?</h2>
          <p className="muted">Comece pelo básico de um cliente de telefonia IP. Dá para mudar tudo depois.</p>
          <div className="quick-add">
            <button type="button" className="kind-opt" onClick={quickGateway}>
              <Network size={18} aria-hidden />
              <span className="strong">Gateway</span>
              <span className="muted small">O roteador do cliente (rede local).</span>
            </button>
            <button
              type="button"
              className="kind-opt"
              onClick={() => saveTarget({ ...newTarget("internet"), name: "Link de internet" }).catch((e) => setErr(errorText(e)))}
            >
              <Globe size={18} aria-hidden />
              <span className="strong">Link de internet</span>
              <span className="muted small">Troca de IP e velocidade a cada hora.</span>
            </button>
            <button type="button" className="kind-opt" onClick={() => setEditing({ ...newTarget("sip"), name: "PABX" })}>
              <Phone size={18} aria-hidden />
              <span className="strong">PABX</span>
              <span className="muted small">SIP respondendo (OPTIONS).</span>
            </button>
            <button type="button" className="kind-opt" onClick={() => setEditing({ ...newTarget("http"), name: "Painel web" })}>
              <Server size={18} aria-hidden />
              <span className="strong">Site ou painel</span>
              <span className="muted small">Página e certificado.</span>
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
                          <span className="tile__label">{v.kind === "internet" ? "Link" : "Latência"}</span>
                          <span className="mrow__value">{v.last?.ms != null ? ms(v.last.ms) : v.last ? (v.last.ok ? "OK" : "—") : "—"}</span>
                        </span>
                        <Spark values={v.spark} level={v.status} />
                        <span className="mrow__nums small muted">
                          {v.kind === "ping" && v.last?.ok ? (
                            <>
                              Perda {br(v.last.loss, 1)}% · Jitter {br(v.last.jitter, 1)}
                              <br />
                              MOS {br(v.last.mos, 1)}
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
                          {!v.enabled ? <span className="chip">Pausado</span> : v.status === "no_data" && v.last && !v.last.ok ? <Pill level="warning">Confirmando</Pill> : <Pill level={v.status}>{statusText[v.status]}</Pill>}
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
              target={config?.targets.find((t) => t.id === selected.id)}
              onClose={() => setSel(null)}
              onEdit={() => setEditing(config?.targets.find((t) => t.id === selected.id) ?? null)}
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
      const t = newTarget("ping");
      t.name = name || addr;
      t.group = group;
      if (kind === "sip" || kind.startsWith("sip/")) t.check = { kind: "sip", server: addr, transport: kind.endsWith("tcp") ? "tcp" : kind.endsWith("tls") ? "tls" : "udp" };
      else if (kind.startsWith("tcp") || kind.startsWith("tls")) {
        const port = Number(kind.split(":")[1] ?? (kind.startsWith("tls") ? 443 : 80));
        t.check = { kind: "tcp", host: addr, port, tls: kind.startsWith("tls") };
      } else if (kind === "http" || kind === "web" || addr.startsWith("http")) t.check = { kind: "http", url: addr.startsWith("http") ? addr : `https://${addr}`, expect: null };
      else if (kind === "ping") t.check = { kind: "ping", host: addr };
      else return bad.push(i + 1);
      out.push(t);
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
      <aside className="drawer drawer--form" role="dialog" aria-modal="true" aria-label="Importar lista" onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">Monitor</span>
            <h2 className="display-23">Importar lista</h2>
          </div>
          <button type="button" className="icon-btn" onClick={props.onClose} aria-label="Fechar">
            <X size={18} aria-hidden />
          </button>
        </header>
        <div className="drawer__body">
          <p className="muted small">
            Uma linha por item, separado por ponto e vírgula (ou cole direto do Excel): <code>nome;endereço;tipo;grupo</code>. Tipos: <code>ping</code> (padrão), <code>sip</code>, <code>sip/tcp</code>, <code>sip/tls</code>,{" "}
            <code>tcp:5060</code>, <code>tls:5061</code>, <code>web</code>.
          </p>
          <textarea
            className="input textarea mono"
            rows={12}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={"PABX Matriz;pabx.cliente.com.br;sip;Cliente X\nGateway Matriz;192.168.0.1;ping;Cliente X\nPainel Yeastar;https://pabx.cliente.com.br;web;Cliente X"}
          />
          <p className="muted small">
            {parsed.out.length} item(ns) reconhecido(s){parsed.bad.length ? ` · linhas ignoradas: ${parsed.bad.join(", ")}` : ""}
          </p>
          {err && <p className="error">{err}</p>}
          <div className="toolbar">
            <button type="button" className="btn btn--primary" disabled={!parsed.out.length} onClick={save}>
              Adicionar {parsed.out.length || ""}
            </button>
            <button type="button" className="btn" onClick={props.onClose}>
              Cancelar
            </button>
          </div>
        </div>
      </aside>
    </div>
  );
}
