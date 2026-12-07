import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, Loader2, Pencil, Plus, RefreshCw, Route, Save, Search, Star, Trash2, X } from "lucide-react";
import {
  monitor,
  yeastar,
  br,
  dateTime,
  errorText,
  since,
  type Level,
  type MonitorConfig,
  type MonitorEvent,
  type MonitorTargetView,
  type PbxConfig,
  type PbxView,
} from "../lib/core";
import { Pill, Section, Tabs } from "../components/ui";
import { TransportPicker } from "./voip/Registro";
import { ToolDrawer, type Tool } from "../components/ToolDrawer";
import { notify } from "../lib/phone";
import { t, tn, N_, rich } from "../i18n";

const statusText: Record<Level, string> = { critical: N_("Crítico"), warning: N_("Atenção"), ok: "OK", no_data: N_("Conectando") };

function uptime(s: number) {
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  return d ? t("{d} d {h} h", { d, h }) : t("{h} h {m} min", { h, m: Math.floor((s % 3600) / 60) });
}

const blank = (): PbxConfig => ({
  id: "",
  name: "",
  group: "",
  url: "",
  client_id: "",
  client_secret: "",
  insecure_tls: true,
  enabled: true,
  watch: [],
  alert_trunks: true,
  checks: {
    vm_host: "",
    ping: true,
    route: true,
    web: true,
    sip: true,
    sip_transport: "udp",
    sip_port: 0,
    trunks_all: true,
    trunks: [],
    ext_any_device: false,
    thresholds: { warn_ms: 150, crit_ms: 250, warn_loss: 1, crit_loss: 5 },
  },
});

/** Verificação de infraestrutura do PABX pela chave (vm, rota, web, sip). */
const infra = (v: PbxView, key: string) => v.infra.find((tg) => tg.id.endsWith(`:${key}`)) ?? null;
const msTxt = (n: number | null | undefined) => (n == null ? "—" : `${br(n, n < 10 ? 1 : 0)} ms`);

/** PABX Yeastar P-Series acompanhados pela API: troncos, ramais e alertas. */
export function Yeastar({ active }: { active: boolean }) {
  const [views, setViews] = useState<PbxView[] | null>(null);
  const [config, setConfig] = useState<MonitorConfig | null>(null);
  const [sel, setSel] = useState<string | null>(null);
  const [editing, setEditing] = useState<PbxConfig | null>(null);
  const [err, setErrState] = useState<string | null>(null);
  const lastErr = useRef<string | null>(null);
  // o erro também vira aviso flutuante (a mensagem do topo pode estar fora da tela)
  const setErr = (e: string | null) => {
    if (e && e !== lastErr.current) notify("error", e);
    lastErr.current = e;
    setErrState(e);
  };
  const [tool, setTool] = useState<Tool | null>(null);

  const refresh = useCallback(async () => {
    try {
      setViews(await yeastar.status());
      setErr(null);
    } catch (e) {
      setErr(errorText(e));
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    monitor.config().then(setConfig).catch((e) => setErr(errorText(e)));
    void refresh();
    const timer = window.setInterval(() => document.visibilityState === "visible" && void refresh(), 4000);
    return () => window.clearInterval(timer);
  }, [active, refresh]);

  async function savePbx(list: PbxConfig[]) {
    if (!config) return;
    const saved = await monitor.saveConfig({ ...config, pbx: list });
    setConfig(saved);
    await refresh();
    return saved;
  }

  async function saveOne(p: PbxConfig) {
    if (!config) return;
    const isNew = !p.id;
    const list = isNew ? [...config.pbx, p] : config.pbx.map((x) => (x.id === p.id ? p : x));
    const saved = await savePbx(list);
    setEditing(null);
    if (isNew && saved) setSel(saved.pbx[saved.pbx.length - 1]?.id ?? null);
  }

  async function removePbx(id: string) {
    try {
      await savePbx((config?.pbx ?? []).filter((p) => p.id !== id));
      setSel(null);
      setEditing(null);
      notify("info", t("PABX removido."));
    } catch (e) {
      setErr(errorText(e));
    }
  }

  async function toggleWatch(id: string, ext: string) {
    if (!config) return;
    const list = config.pbx.map((p) => (p.id !== id ? p : { ...p, watch: p.watch.includes(ext) ? p.watch.filter((w) => w !== ext) : [...p.watch, ext] }));
    await savePbx(list).catch((e) => setErr(errorText(e)));
  }

  const list = views ?? [];
  const counts = { critical: 0, warning: 0, ok: 0, no_data: 0 } as Record<Level, number>;
  list.filter((v) => v.enabled).forEach((v) => counts[v.status]++);
  const selected = list.find((v) => v.id === sel) ?? null;
  const selCfg = config?.pbx.find((p) => p.id === sel);

  return (
    <div className="page">
      <header className="page__head">
        <div className="monitor__title">
          <h1 className="display-37">{t("Yeastar")}</h1>
          <span className="muted">{t("P-Series pela API · {n} PABX", { n: list.length })}</span>
        </div>
        <div className="section__actions">
          {counts.critical > 0 && <Pill level="critical">{tn(counts.critical, "{n} crítico", "{n} críticos")}</Pill>}
          {counts.warning > 0 && <Pill level="warning">{t("{n} atenção", { n: counts.warning })}</Pill>}
          {counts.ok > 0 && <Pill level="ok">{counts.ok} OK</Pill>}
          <button type="button" className="btn btn--primary" onClick={() => setEditing(blank())} disabled={!config}>
            <Plus size={15} aria-hidden />{" "}{t("Adicionar PABX")}
          </button>
        </div>
      </header>
      {err && <p className="error">{err}</p>}

      {views && list.length === 0 && (
        <Section id="y-vazio" title={t("Acompanhe os PABX dos clientes")} subtitle={t("Troncos e ramais ao vivo, com alerta quando um tronco cai ou um telefone importante desregistra.")}>
          <ol className="steps-list">
            <li>{rich("No PABX, abra <b>Integrações → API</b> e ative a API.")}</li>
            <li>{rich("Em <b>Configurações avançadas</b>, ligue o <b>monitor de status de registro</b> dos ramais e dos troncos (é o que faz os avisos chegarem na hora).")}</li>
            <li>{rich("Se usar restrição de IP, libere o IP de onde este app roda. Copie o <b>Client ID</b> e o <b>Client Secret</b>.")}</li>
            <li>{t("Clique em “Adicionar PABX” e cole os dados.")}</li>
          </ol>
          <div className="toolbar">
            <button type="button" className="btn btn--primary" onClick={() => setEditing(blank())} disabled={!config}>
              <Plus size={15} aria-hidden />{" "}{t("Adicionar PABX")}
            </button>
          </div>
        </Section>
      )}

      {list.length > 0 && (
        <div className="pbx-grid">
          {list.map((v) => (
            <button key={v.id} type="button" className={`pbx-card pbx-card--${v.enabled ? v.status : "no_data"}${sel === v.id ? " is-selected" : ""}`} onClick={() => setSel(sel === v.id ? null : v.id)} aria-pressed={sel === v.id}>
              <span className="pbx-card__head">
                <span className="pbx-card__titles">
                  <span className="strong">{v.name}</span>
                  <span className="muted small">{v.system ? `${v.system.model_name} · ${v.system.firmware_version}` : v.url}</span>
                </span>
                {!v.enabled ? <span className="chip">{t("Pausado")}</span> : <Pill level={v.status}>{t(statusText[v.status])}</Pill>}
              </span>
              <span className="pbx-card__stats">
                <span>
                  <span className="tile__label">{t("Troncos")}</span>
                  <span className={`pbx-card__num${v.trunks_bad ? " txt--crit" : ""}`}>
                    {v.trunks_monitored ? `${v.trunks_monitored - v.trunks_bad}/${v.trunks_monitored}` : "—"}
                  </span>
                </span>
                <span>
                  <span className="tile__label">{t("Ramais vigiados")}</span>
                  <span className={`pbx-card__num${v.watched_online < v.watched_total ? " txt--warn" : ""}`}>
                    {v.watched_total ? `${v.watched_online}/${v.watched_total}` : "—"}
                  </span>
                </span>
                <span>
                  <span className="tile__label">VM</span>
                  <span className={`pbx-card__num${infra(v, "vm") && infra(v, "vm")!.status === "critical" ? " txt--crit" : ""}`}>
                    {infra(v, "vm")?.last?.ok ? msTxt(infra(v, "vm")!.last!.ms) : infra(v, "vm")?.last ? "fora" : "—"}
                  </span>
                </span>
              </span>
              <span className="pbx-card__foot muted small">
                {v.live && (
                  <span className="live live--on">{t("ao vivo")}</span>
                )}
                {v.error ? <span className="txt--crit">{v.error}</span> : v.reason || (v.last_poll ? `atualizado ${since(v.last_poll)}` : "conectando…")}
              </span>
            </button>
          ))}
        </div>
      )}

      {selected && selCfg && (
        <PbxDetail
          view={selected}
          cfg={selCfg}
          onClose={() => setSel(null)}
          onEdit={() => setEditing(selCfg)}
          onDelete={() => removePbx(selected.id)}
          onRefresh={() => yeastar.refresh(selected.id).then(() => window.setTimeout(refresh, 1500))}
          onWatch={(ext) => toggleWatch(selected.id, ext)}
          onMtr={(host) => setTool({ kind: "mtr", target: host })}
          onSaveCfg={(p) => saveOne(p)}
        />
      )}

      {editing && (
        <PbxEditor
          pbx={editing}
          onSave={saveOne}
          onDelete={editing.id ? () => removePbx(editing.id) : undefined}
          onClose={() => setEditing(null)}
        />
      )}
      {tool && <ToolDrawer tool={tool} onClose={() => setTool(null)} />}
    </div>
  );
}

type DetailTab = "saude" | "troncos" | "ramais" | "eventos" | "config";

function PbxDetail(props: {
  view: PbxView;
  cfg: PbxConfig;
  onClose: () => void;
  onEdit: () => void;
  onDelete: () => void;
  onRefresh: () => void;
  onWatch: (ext: string) => void;
  onMtr: (host: string) => void;
  onSaveCfg: (p: PbxConfig) => Promise<void>;
}) {
  const v = props.view;
  const [tab, setTab] = useState<DetailTab>("saude");
  const [filter, setFilter] = useState<"todos" | "online" | "offline" | "vigiados">(props.cfg.watch.length ? "vigiados" : "todos");
  const [q, setQ] = useState("");
  const [events, setEvents] = useState<MonitorEvent[]>([]);
  const [confirm, setConfirm] = useState(false);

  useEffect(() => {
    if (tab !== "eventos") return;
    const load = () =>
      monitor
        .events(null, 500)
        .then((all) => setEvents(all.filter((e) => e.target === `pbx:${v.id}` || e.target.startsWith(`pbx:${v.id}:`))))
        .catch(() => {});
    void load();
    const timer = window.setInterval(load, 5000);
    return () => window.clearInterval(timer);
  }, [tab, v.id]);

  const exts = useMemo(() => {
    const s = q.trim().toLowerCase();
    return v.extensions
      .filter((e) => (filter === "online" ? e.sip || e.linkus_desktop || e.linkus_mobile || e.linkus_web : filter === "offline" ? !e.sip && !e.linkus_desktop && !e.linkus_mobile && !e.linkus_web : filter === "vigiados" ? v.watch.includes(e.number) : true))
      .filter((e) => !s || e.number.includes(s) || e.name.toLowerCase().includes(s))
      .sort((a, b) => a.number.localeCompare(b.number, undefined, { numeric: true }));
  }, [v.extensions, v.watch, filter, q]);

  return (
    <Section
      id="y-det"
      title={v.name}
      subtitle={
        <>
          {v.system ? t("{device_name} · {model_name} · firmware {firmware_version} · ligado há {up_time}", { device_name: v.system.device_name, model_name: v.system.model_name, firmware_version: v.system.firmware_version, up_time: uptime(v.system.up_time) }) + " · " : ""}
          <span className="mono">{v.url}</span>
          {v.live ? t(" · eventos ao vivo") : t(" · atualiza a cada minuto")}
        </>
      }
      actions={
        <>
          <button type="button" className="btn btn--sm" onClick={props.onRefresh}>
            <RefreshCw size={14} aria-hidden />{" "}{t("Atualizar")}
          </button>
          <button type="button" className="btn btn--sm" onClick={props.onEdit}>
            <Pencil size={14} aria-hidden />{" "}{t("Editar")}
          </button>
          {confirm ? (
            <button type="button" className="btn btn--sm btn--danger" onClick={props.onDelete}>
              {t("Confirmar remoção")}
            </button>
          ) : (
            <button type="button" className="icon-btn" onClick={() => setConfirm(true)} aria-label={t("Remover PABX")} title={t("Remover")}>
              <Trash2 size={15} aria-hidden />
            </button>
          )}
          <button type="button" className="icon-btn" onClick={props.onClose} aria-label={t("Fechar")}>
            <X size={16} aria-hidden />
          </button>
        </>
      }
    >
      {v.error && <p className="error">{v.error}</p>}
      <Tabs
        label={t("Detalhes do PABX")}
        value={tab}
        onChange={setTab}
        tabs={[
          { id: "saude", label: t("Saúde") },
          { id: "troncos", label: t("Troncos ({trunks_monitored}/{length})", { trunks_monitored: v.trunks_monitored, length: v.trunks.length }) },
          { id: "ramais", label: t("Ramais ({watched_total} vigiados)", { watched_total: v.watched_total }) },
          { id: "eventos", label: t("Eventos") },
          { id: "config", label: t("O que monitorar") },
        ]}
      />
      {tab === "saude" && <Health v={v} cfg={props.cfg} onMtr={props.onMtr} />}
      {tab === "config" && <Checks cfg={props.cfg} v={v} onSave={props.onSaveCfg} />}
      {tab === "troncos" && (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>{t("Monitorar")}</th>
                <th>{t("Tronco")}</th>
                <th>{t("Tipo")}</th>
                <th>{t("Servidor")}</th>
                <th>{t("Estado")}</th>
                <th aria-label={t("Ações")} />
              </tr>
            </thead>
            <tbody>
              {v.trunks.map((tg) => (
                <tr key={tg.id} className={tg.bad && tg.monitored ? "row--bad" : tg.monitored ? undefined : "row--off"}>
                  <td>
                    <input
                      type="checkbox"
                      className="check__box"
                      checked={tg.monitored}
                      disabled={!props.cfg.alert_trunks}
                      aria-label={t("Monitorar {name}", { name: tg.name })}
                      onChange={(e) => {
                        const c = props.cfg.checks;
                        const current = c.trunks_all ? v.trunks.map((x) => x.name) : c.trunks;
                        const list = e.target.checked ? [...new Set([...current, tg.name])] : current.filter((n) => n !== tg.name);
                        void props.onSaveCfg({ ...props.cfg, checks: { ...c, trunks_all: false, trunks: list } });
                      }}
                    />
                  </td>
                  <td className="strong">{tg.name}</td>
                  <td>{{ register: t("Registro"), peer: t("Peer"), account: t("Conta"), webtrunk: t("WebRTC") }[tg.kind] ?? tg.kind}</td>
                  <td className="mono small">{tg.host || "—"}</td>
                  <td>
                    <Pill level={tg.bad ? "critical" : tg.status === 44 || tg.status === 0 ? "no_data" : "ok"}>{tg.label}</Pill>
                  </td>
                  <td>
                    {tg.host && (
                      <div className="row-actions">
                        <button type="button" className="icon-btn" onClick={() => props.onMtr(tg.host.split(":")[0])} aria-label={t("MTR até {host}", { host: tg.host })} title={t("MTR até o servidor do tronco (deste computador)")}>
                          <Route size={14} aria-hidden />
                        </button>
                      </div>
                    )}
                  </td>
                </tr>
              ))}
              {!v.trunks.length && (
                <tr>
                  <td colSpan={6} className="muted">
                    {t("Nenhum tronco.")}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      )}
      {tab === "ramais" && (
        <>
          <div className="toolbar">
            <div className="segmented" role="radiogroup" aria-label={t("Filtro")}>
              {(["todos", "online", "offline", "vigiados"] as const).map((f) => (
                <button key={f} type="button" role="radio" aria-checked={filter === f} className="segmented__opt" onClick={() => setFilter(f)}>
                  {{ todos: t("Todos"), online: t("Online"), offline: t("Offline"), vigiados: t("Vigiados") }[f]}
                </button>
              ))}
            </div>
            <label className="search search--sm">
              <Search size={15} aria-hidden />
              <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Ramal ou nome")} aria-label={t("Buscar ramal")} />
            </label>
            <span className="muted small">{t("★ = alerta quando o telefone SIP desregistrar")}</span>
          </div>
          <div className="table-wrap table-wrap--tall">
            <table className="table table--dense">
              <thead>
                <tr>
                  <th aria-label={t("Vigiar")} />
                  <th>{t("Ramal")}</th>
                  <th>{t("Telefone SIP")}</th>
                  <th>{t("Linkus")}</th>
                  <th>{t("Presença")}</th>
                </tr>
              </thead>
              <tbody>
                {exts.map((e) => {
                  const watched = v.watch.includes(e.number);
                  return (
                    <tr key={e.number} className={watched && !e.sip ? "row--warn" : undefined}>
                      <td>
                        <button type="button" className={`star${watched ? " star--on" : ""}`} onClick={() => props.onWatch(e.number)} aria-pressed={watched} aria-label={watched ? t("Parar de vigiar {number}", { number: e.number }) : t("Vigiar {number}", { number: e.number })} title={watched ? t("Vigiado: alerta se desregistrar") : t("Vigiar este ramal")}>
                          <Star size={15} aria-hidden />
                        </button>
                      </td>
                      <td>
                        <div className="cell-main">
                          <span className="strong mono">{e.number}</span>
                          {e.name && <span className="muted">{e.name}</span>}
                        </div>
                      </td>
                      <td>
                        {e.sip ? (
                          <span className="reg reg--on">
                            <Check size={13} aria-hidden /> <span className="mono">{e.sip_ip ?? "registrado"}</span>
                          </span>
                        ) : (
                          <span className="reg">{t("não registrado")}</span>
                        )}
                      </td>
                      <td>
                        <span className="chips">
                          {e.linkus_desktop && <span className="chip">{t("Desktop")}</span>}
                          {e.linkus_mobile && <span className="chip">{t("Celular")}</span>}
                          {e.linkus_web && <span className="chip">{t("Web")}</span>}
                          {!e.linkus_desktop && !e.linkus_mobile && !e.linkus_web && <span className="muted">—</span>}
                        </span>
                      </td>
                      <td className="small">{presence[e.presence] ? t(presence[e.presence]) : e.presence}</td>
                    </tr>
                  );
                })}
                {!exts.length && (
                  <tr>
                    <td colSpan={5} className="muted">
                      {t("Nenhum ramal neste filtro.")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </>
      )}
      {tab === "eventos" && (
        <ul className="event-list">
          {events.map((e) => (
            <li key={e.id}>
              <span className="mono muted small">{dateTime(e.ts * 1000)}</span>
              <Pill level={e.level}>{e.kind === "recovered" ? t("Normalizou") : t(statusText[e.level])}</Pill>
              <span>
                <span className="strong">{e.title.replace(`${v.name}: `, "")}</span>
                {e.detail && <span className="muted"> — {e.detail}</span>}
              </span>
            </li>
          ))}
          {!events.length && <li className="muted">{t("Nenhum evento ainda. Quedas e normalizações de troncos e ramais vigiados aparecem aqui.")}</li>}
        </ul>
      )}
    </Section>
  );
}

const presence: Record<string, string> = {
  available: N_("Disponível"),
  away: N_("Ausente"),
  business_trip: N_("Viagem"),
  do_not_disturb: N_("Não perturbe"),
  lunch: N_("Almoço"),
  off_work: N_("Fora do expediente"),
};

function PbxEditor(props: { pbx: PbxConfig; onSave: (p: PbxConfig) => Promise<void>; onDelete?: () => Promise<void>; onClose: () => void }) {
  const [confirmDel, setConfirmDel] = useState(false);
  const [p, setP] = useState<PbxConfig>(props.pbx);
  const [watch, setWatch] = useState(props.pbx.watch.join(", "));
  const [busy, setBusy] = useState<"test" | "save" | null>(null);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const set = (x: Partial<PbxConfig>) => setP((o) => ({ ...o, ...x }));
  const isNew = !props.pbx.id;

  async function test() {
    setBusy("test");
    setMsg(null);
    try {
      const r = await yeastar.test({ id: p.id || null, url: p.url, clientId: p.client_id, clientSecret: p.client_secret, insecureTls: p.insecure_tls });
      setMsg({ ok: true, text: t("Conectado: {model_name} {firmware_version} ({device_name}) · {trunks} troncos · {extensions} ramais · {base_url}", { model_name: r.system.model_name, firmware_version: r.system.firmware_version, device_name: r.system.device_name, trunks: r.trunks, extensions: r.extensions, base_url: r.base_url }) });
      if (!p.name.trim()) set({ name: r.system.device_name });
    } catch (e) {
      setMsg({ ok: false, text: errorText(e) });
    } finally {
      setBusy(null);
    }
  }

  async function save() {
    setBusy("save");
    setMsg(null);
    try {
      await props.onSave({ ...p, watch: watch.split(/[\s,;]+/).filter(Boolean) });
    } catch (e) {
      setMsg({ ok: false, text: errorText(e) });
      setBusy(null);
    }
  }

  return (
    <div className="drawer-backdrop" onClick={props.onClose}>
      <aside className="drawer drawer--form" role="dialog" aria-modal="true" aria-label={isNew ? t("Adicionar PABX") : t("Editar {name}", { name: p.name })} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{t("Yeastar P-Series")}</span>
            <h2 className="display-23">{isNew ? t("Adicionar PABX") : p.name}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={props.onClose} aria-label={t("Fechar")}>
            <X size={18} aria-hidden />
          </button>
        </header>
        <form
          className="drawer__body"
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <div className="form-grid">
            <label className="field">
              <span>{t("Nome")}</span>
              <input className="input" value={p.name} onChange={(e) => set({ name: e.target.value })} placeholder={t("Cliente X — Matriz")} />
            </label>
            <label className="field">
              <span>{t("Grupo / cliente")}</span>
              <input className="input" value={p.group} onChange={(e) => set({ group: e.target.value })} placeholder={t("Cliente X")} />
            </label>
            <label className="field form-grid__wide">
              <span>{t("Endereço do PABX (porta 8088 se não informar)")}</span>
              <input className="input mono" value={p.url} onChange={(e) => set({ url: e.target.value })} placeholder={t("pabx.cliente.com.br ou https://200.0.0.10:8088")} />
            </label>
            <label className="field">
              <span>{t("Client ID")}</span>
              <input className="input mono" value={p.client_id} onChange={(e) => set({ client_id: e.target.value })} autoComplete="off" />
            </label>
            <label className="field">
              <span>{t("Client Secret")}</span>
              <input className="input mono" type="password" value={p.client_secret} onChange={(e) => set({ client_secret: e.target.value })} autoComplete="new-password" />
            </label>
          </div>
          <label className="check">
            <input type="checkbox" checked={p.insecure_tls} onChange={(e) => set({ insecure_tls: e.target.checked })} />
            {t("Aceitar o certificado próprio do PABX (padrão de fábrica do Software Edition)")}
          </label>
          <label className="check">
            <input type="checkbox" checked={p.alert_trunks} onChange={(e) => set({ alert_trunks: e.target.checked })} />
            {t("Alertar quando um tronco cair")}
          </label>
          <label className="check">
            <input type="checkbox" checked={p.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
            {t("Acompanhar este PABX")}
          </label>
          <label className="field">
            <span>{t("Ramais vigiados (alerta se o telefone SIP desregistrar)")}</span>
            <input className="input mono" value={watch} onChange={(e) => setWatch(e.target.value)} placeholder="1000, 1001, 2000" />
          </label>
          <p className="muted small">
            {rich("Client ID e Secret ficam em <b>Integrações → API</b> no PABX. O Secret fica guardado separado, só neste computador. Muitas tentativas com credencial errada fazem o PABX bloquear o IP — por isso o app espera 15 min antes de tentar de novo.")}
          </p>
          {msg && <p className={msg.ok ? "txt--ok small" : "error small"}>{msg.text}</p>}
          <div className="toolbar">
            <button type="button" className="btn" onClick={test} disabled={busy != null || !p.url.trim() || !p.client_id.trim() || !p.client_secret}>
              {busy === "test" && <Loader2 size={14} className="spin" aria-hidden />}{" "}{t("Testar conexão")}
            </button>
            <button type="submit" className="btn btn--primary" disabled={busy != null}>
              {busy === "save" && <Loader2 size={14} className="spin" aria-hidden />}{" "}{t("Salvar")}
            </button>
            <button type="button" className="btn btn--ghost" onClick={props.onClose}>
              {t("Cancelar")}
            </button>
            {props.onDelete &&
              (confirmDel ? (
                <button type="button" className="btn btn--danger push-right" onClick={() => void props.onDelete?.()}>
                  <Trash2 size={14} aria-hidden />{" "}{t("Confirmar: remover este PABX")}
                </button>
              ) : (
                <button type="button" className="btn btn--ghost push-right" onClick={() => setConfirmDel(true)}>
                  <Trash2 size={14} aria-hidden />{" "}{t("Remover PABX")}
                </button>
              ))}
          </div>
        </form>
      </aside>
    </div>
  );
}

const infraLabel: Record<string, string> = { vm: N_("VM (ping)"), rota: N_("Rota até a VM"), web: N_("Portal web/API"), sip: N_("Serviço SIP") };

function Spark({ values }: { values: (number | null)[] }) {
  const max = Math.max(10, ...values.map((x) => x ?? 0));
  const n = Math.max(values.length, 40);
  return (
    <svg className="spark spark--wide" viewBox={`0 0 ${n} 20`} preserveAspectRatio="none" aria-hidden>
      {values.map((h, k) => (
        <rect key={k} x={n - values.length + k + 0.15} width={0.7} y={h == null ? 0 : 20 - Math.max(1.5, (h / max) * 20)} height={h == null ? 20 : Math.max(1.5, (h / max) * 20)} className={h == null ? "tb--crit" : "tb--ok"} />
      ))}
    </svg>
  );
}

function sub(tg: MonitorTargetView): string {
  const l = tg.last;
  if (!l) return t("aguardando a primeira verificação");
  if (!l.ok) return l.reason || l.detail;
  if (tg.kind === "ping") return t("perda {loss}% · jitter {jitter} ms · MOS {mos}", { loss: br(l.loss, 1), jitter: br(l.jitter, 1), mos: br(l.mos, 1) });
  if (tg.kind === "tcp") {
    const days = l.extra?.cert_days as number | undefined;
    return days != null ? t("HTTPS ok · certificado vence em {days} dias", { days }) : l.detail;
  }
  return l.reason ? `${l.detail} · ${l.reason}` : l.detail;
}

/** Saúde do PABX: API, VM, rota, portal, SIP, troncos e ramais selecionados. */
function Health({ v, cfg, onMtr }: { v: PbxView; cfg: PbxConfig; onMtr: (host: string) => void }) {
  const rota = infra(v, "rota");
  const hops = (rota?.last?.extra?.hops as { ttl: number; addr: string | null; host: string | null; loss: number; avg: number | null }[] | undefined) ?? [];
  const vmHost = cfg.checks.vm_host || v.url.replace(/^\w+:\/\//, "").replace(/:\d+$/, "");
  const apiLevel: Level = v.error ? "critical" : v.last_poll ? "ok" : "no_data";
  return (
    <>
      <div className="health">
        <div className={`hcard hcard--${apiLevel}`}>
          <span className="hcard__head">
            <span className="tile__label">{t("API Yeastar")}</span>
            <Pill level={apiLevel}>{v.error ? t("Falhou") : v.last_poll ? t("Respondendo") : t("Conectando")}</Pill>
          </span>
          <span className="hcard__value">{msTxt(v.api_ms)}</span>
          <span className="muted small">{v.error ?? (v.last_poll ? t("consultada {when}", { when: since(v.last_poll) }) + (v.live ? t(" · eventos ao vivo") : "") : "—")}</span>
        </div>
        {v.infra.map((tg) => {
          const key = tg.id.split(":").pop() ?? "";
          return (
            <div key={tg.id} className={`hcard hcard--${tg.status}`}>
              <span className="hcard__head">
                <span className="tile__label">{infraLabel[key] ? t(infraLabel[key]) : tg.name}</span>
                <Pill level={tg.status === "no_data" && tg.last && !tg.last.ok ? "warning" : tg.status}>{tg.status === "no_data" ? (tg.last && !tg.last.ok ? t("Confirmando") : t("Aguardando")) : tg.last?.ok ? (tg.status === "ok" ? "OK" : t("Atenção")) : t("Fora")}</Pill>
              </span>
              <span className="hcard__value">{tg.last?.ok ? msTxt(tg.last.ms) : tg.last ? "—" : "…"}</span>
              <span className="muted small">{sub(tg)}</span>
              <span className="mono muted small">{tg.address}</span>
              {tg.spark.length > 0 && <Spark values={tg.spark} />}
              {tg.day.uptime != null && <span className="muted small">{t("24 h: {uptime}% disponível", { uptime: br(tg.day.uptime, tg.day.uptime > 0 && tg.day.uptime < 100 ? 2 : 0) })}</span>}
            </div>
          );
        })}
        <div className={`hcard hcard--${v.trunks_bad ? "critical" : v.trunks_monitored ? "ok" : "no_data"}`}>
          <span className="hcard__head">
            <span className="tile__label">{t("Troncos monitorados")}</span>
          </span>
          <span className="hcard__value">{v.trunks_monitored ? `${v.trunks_monitored - v.trunks_bad}/${v.trunks_monitored}` : "—"}</span>
          <span className="muted small">
            {v.trunks.filter((tg) => tg.monitored).map((tg) => `${tg.name}: ${tg.label}`).join(" · ") || (cfg.alert_trunks ? t("nenhum selecionado") : t("alerta de tronco desligado"))}
          </span>
        </div>
        <div className={`hcard hcard--${v.watched_online < v.watched_total ? "warning" : v.watched_total ? "ok" : "no_data"}`}>
          <span className="hcard__head">
            <span className="tile__label">{t("Ramais vigiados")}</span>
          </span>
          <span className="hcard__value">{v.watched_total ? `${v.watched_online}/${v.watched_total}` : "—"}</span>
          <span className="muted small">
            {v.watched_total
              ? v.extensions.filter((e) => v.watch.includes(e.number) && !(cfg.checks.ext_any_device ? e.sip || e.linkus_desktop || e.linkus_mobile || e.linkus_web : e.sip)).map((e) => t("{number} sem registro", { number: e.number })).join(" · ") || t("todos registrados")
              : t("marque com ★ na aba Ramais")}
          </span>
        </div>
      </div>
      {rota && (
        <div className="route-box">
          <div className="toolbar">
            <span className="strong">{t("Rota até a VM")}</span>
            <span className="muted small">{rota.last ? t("medida {v0} · a cada 5 min", { v0: since(rota.last_ts ?? 0) }) : t("primeira medição em andamento (≈10 s)")}</span>
            <button type="button" className="btn btn--sm push-right" onClick={() => onMtr(vmHost)}>
              <Route size={14} aria-hidden />{" "}{t("MTR ao vivo")}
            </button>
          </div>
          {hops.length > 0 && (
            <div className="table-wrap">
              <table className="table table--dense">
                <thead>
                  <tr>
                    <th className="num">#</th>
                    <th>{t("Salto")}</th>
                    <th className="num">{t("Perda")}</th>
                    <th className="num">{t("Média")}</th>
                  </tr>
                </thead>
                <tbody>
                  {hops.map((h) => (
                    <tr key={h.ttl} className={h.loss >= 10 && h.addr ? "row--warn" : undefined}>
                      <td className="num">{h.ttl}</td>
                      <td>
                        <div className="cell-main">
                          <span className="mono">{h.addr ?? "???"}</span>
                          {h.host && <span className="muted">{h.host}</span>}
                        </div>
                      </td>
                      <td className="num">{br(h.loss, 0)}%</td>
                      <td className="num mono">{msTxt(h.avg)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}
    </>
  );
}

/** O que monitorar neste PABX. */
function Checks({ cfg, v, onSave }: { cfg: PbxConfig; v: PbxView; onSave: (p: PbxConfig) => Promise<void> }) {
  const [c, setC] = useState(cfg.checks);
  const [alertTrunks, setAlertTrunks] = useState(cfg.alert_trunks);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  useEffect(() => {
    setC(cfg.checks);
    setAlertTrunks(cfg.alert_trunks);
  }, [cfg]);
  const set = (x: Partial<typeof c>) => setC((o) => ({ ...o, ...x }));
  const th = c.thresholds;
  const setTh = (x: Partial<typeof th>) => set({ thresholds: { ...th, ...x } });
  const host = v.url.replace(/^\w+:\/\//, "").replace(/:\d+$/, "");

  async function save() {
    setBusy(true);
    setMsg(null);
    try {
      await onSave({ ...cfg, alert_trunks: alertTrunks, checks: c });
      setMsg({ ok: true, text: t("Salvo. As verificações novas começam em instantes.") });
    } catch (e) {
      setMsg({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="checks-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <section className="settings-block">
        <h3 className="strong">{t("Servidor (VM)")}</h3>
        <label className="field">
          <span>{t("IP ou nome da VM para ping, rota e SIP")}</span>
          <input className="input mono" value={c.vm_host} onChange={(e) => set({ vm_host: e.target.value })} placeholder={host} />
        </label>
        <div className="check-grid">
          <label className="check">
            <input type="checkbox" checked={c.ping} onChange={(e) => set({ ping: e.target.checked })} />
            <span>
              <b>{t("VM respondendo")}</b>{" "}{t("— ping a cada 30 s: latência, perda, jitter e MOS")}
            </span>
          </label>
          <label className="check">
            <input type="checkbox" checked={c.route} onChange={(e) => set({ route: e.target.checked })} />
            <span>
              <b>{t("Rota até a VM")}</b>{" "}{t("— MTR a cada 5 min; avisa perda no caminho e quando a rota muda")}
            </span>
          </label>
          <label className="check">
            <input type="checkbox" checked={c.web} onChange={(e) => set({ web: e.target.checked })} />
            <span>
              <b>{t("Portal web/API")}</b>{" "}{t("— porta do PABX aberta e validade do certificado HTTPS")}
            </span>
          </label>
          <label className="check">
            <input type="checkbox" checked={c.sip} onChange={(e) => set({ sip: e.target.checked })} />
            <span>
              <b>{t("Serviço SIP")}</b>{" "}{t("— o PABX responde SIP (OPTIONS) a cada 30 s")}
            </span>
          </label>
        </div>
        {c.sip && (
          <div className="toolbar">
            <TransportPicker value={c.sip_transport} onChange={(tg) => set({ sip_transport: tg })} />
            <label className="field field--inline field--narrow">
              <span>{t("Porta")}</span>
              <input className="input input--sm mono" type="number" min={0} max={65535} value={c.sip_port || ""} placeholder={c.sip_transport === "tls" ? "5061" : "5060"} onChange={(e) => set({ sip_port: Number(e.target.value) || 0 })} />
            </label>
          </div>
        )}
      </section>
      <section className="settings-block">
        <h3 className="strong">{t("Troncos")}</h3>
        <label className="check">
          <input type="checkbox" checked={alertTrunks} onChange={(e) => setAlertTrunks(e.target.checked)} />
          {t("Alertar queda de tronco")}
        </label>
        {alertTrunks && (
          <div className="segmented" role="radiogroup" aria-label={t("Quais troncos")}>
            <button type="button" role="radio" aria-checked={c.trunks_all} className="segmented__opt" onClick={() => set({ trunks_all: true })}>
              {t("Todos os troncos")}
            </button>
            <button type="button" role="radio" aria-checked={!c.trunks_all} className="segmented__opt" onClick={() => set({ trunks_all: false, trunks: c.trunks.length ? c.trunks : v.trunks.map((tg) => tg.name) })}>
              {t("Só os selecionados")}
            </button>
          </div>
        )}
        {alertTrunks && !c.trunks_all && (
          <div className="check-grid">
            {v.trunks.map((tg) => (
              <label key={tg.id} className="check">
                <input type="checkbox" checked={c.trunks.includes(tg.name)} onChange={(e) => set({ trunks: e.target.checked ? [...c.trunks, tg.name] : c.trunks.filter((n) => n !== tg.name) })} />
                {tg.name} <span className="muted small">{tg.host}</span>
              </label>
            ))}
          </div>
        )}
      </section>
      <section className="settings-block">
        <h3 className="strong">{t("Ramais")}</h3>
        <p className="muted small">{t("Escolha os ramais vigiados com ★ na aba Ramais ({length} hoje).", { length: cfg.watch.length })}</p>
        <label className="check">
          <input type="checkbox" checked={c.ext_any_device} onChange={(e) => set({ ext_any_device: e.target.checked })} />
          {t("Considerar registrado com qualquer aparelho (Linkus também), não só o telefone SIP")}
        </label>
      </section>
      <section className="settings-block">
        <h3 className="strong">{t("Limites")}</h3>
        <div className="form-grid">
          <label className="field">
            <span>{t("Latência — atenção (ms)")}</span>
            <input className="input mono" type="number" value={th.warn_ms} onChange={(e) => setTh({ warn_ms: Number(e.target.value) })} />
          </label>
          <label className="field">
            <span>{t("Latência — crítico (ms)")}</span>
            <input className="input mono" type="number" value={th.crit_ms} onChange={(e) => setTh({ crit_ms: Number(e.target.value) })} />
          </label>
          <label className="field">
            <span>{t("Perda — atenção (%)")}</span>
            <input className="input mono" type="number" step="0.5" value={th.warn_loss} onChange={(e) => setTh({ warn_loss: Number(e.target.value) })} />
          </label>
          <label className="field">
            <span>{t("Perda — crítico (%)")}</span>
            <input className="input mono" type="number" step="0.5" value={th.crit_loss} onChange={(e) => setTh({ crit_loss: Number(e.target.value) })} />
          </label>
        </div>
      </section>
      {msg && <p className={msg.ok ? "txt--ok small" : "error small"}>{msg.text}</p>}
      <div className="toolbar">
        <button type="submit" className="btn btn--primary" disabled={busy}>
          {busy ? <Loader2 size={14} className="spin" aria-hidden /> : <Save size={14} aria-hidden />}{" "}{t("Salvar monitoramento")}
        </button>
      </div>
    </form>
  );
}
