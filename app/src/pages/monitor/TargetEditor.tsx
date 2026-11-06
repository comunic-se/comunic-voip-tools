import { useEffect, useState } from "react";
import { X } from "lucide-react";
import type { CheckKind, CheckSpec, MonitorTarget, SipTransport } from "../../lib/core";
import { TransportPicker } from "../voip/Registro";

export const kinds: { id: CheckKind; label: string; hint: string }[] = [
  { id: "ping", label: "Ping", hint: "Latência, perda, jitter e MOS de roteador, link ou servidor." },
  { id: "sip", label: "SIP (OPTIONS)", hint: "PABX ou tronco respondendo SIP." },
  { id: "register", label: "Registro de ramal", hint: "Registra um ramal de teste e cancela o registro em seguida." },
  { id: "tcp", label: "Porta TCP/TLS", hint: "Porta aberta e, com TLS, o certificado." },
  { id: "http", label: "Página web", hint: "Site ou painel respondendo, e o certificado se for https." },
  { id: "internet", label: "Link de internet", hint: "Troca de IP público e velocidade/bufferbloat agendados." },
  { id: "route", label: "Rota (MTR)", hint: "Saltos, perda e latência até o destino; avisa quando o caminho muda." },
];
export const kindLabel = (k: CheckKind) => kinds.find((x) => x.id === k)?.label ?? k;

const intervals = [10, 30, 60, 120, 300, 600, 1800, 3600];
const ivLabel = (s: number) => (s < 60 ? `${s} s` : s < 3600 ? `${s / 60} min` : `${s / 3600} h`);
const defaults: Record<CheckKind, number> = { ping: 30, sip: 30, tcp: 60, http: 60, register: 300, internet: 300, route: 300 };

function blank(kind: CheckKind): CheckSpec {
  switch (kind) {
    case "ping":
      return { kind, host: "" };
    case "sip":
      return { kind, server: "", transport: "udp" };
    case "register":
      return { kind, server: "", transport: "udp", user: "", auth_user: "", domain: "", password: "" };
    case "tcp":
      return { kind, host: "", port: 5061, tls: true };
    case "http":
      return { kind, url: "https://", expect: null };
    case "internet":
      return { kind, speed_every_min: 60 };
    case "route":
      return { kind, host: "" };
  }
}

export const newTarget = (kind: CheckKind = "ping"): MonitorTarget => ({
  id: "",
  name: "",
  group: "",
  enabled: true,
  interval_s: 0,
  check: blank(kind),
  thresholds: { warn_ms: 150, crit_ms: 250, warn_loss: 1, crit_loss: 5 },
});

/** Cria/edita um item monitorado. */
/** Endereços digitados juntos (vírgula, espaço ou linha) viram um item cada, ao adicionar. */
function expand(t: MonitorTarget): MonitorTarget[] {
  const c = t.check;
  const key = c.kind === "ping" || c.kind === "tcp" || c.kind === "route" ? "host" : c.kind === "sip" ? "server" : c.kind === "http" ? "url" : null;
  if (!key) return [t];
  const raw = String((c as unknown as Record<string, unknown>)[key] ?? "");
  const list = [...new Set(raw.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean))];
  if (list.length <= 1) return [t];
  return list.map((a) => ({ ...t, name: t.name.trim() ? `${t.name.trim()} · ${a}` : a, check: { ...c, [key]: a } as CheckSpec }));
}

export function TargetEditor(props: { target: MonitorTarget; groups: string[]; onSave: (t: MonitorTarget[]) => Promise<void>; onClose: () => void }) {
  const [t, setT] = useState<MonitorTarget>(props.target);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const isNew = !props.target.id;
  const c = t.check;
  const setCheck = (p: Partial<CheckSpec>) => setT((x) => ({ ...x, check: { ...x.check, ...p } as CheckSpec }));
  const th = t.thresholds;

  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && props.onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [props]);

  async function save() {
    setBusy(true);
    setErr(null);
    try {
      await props.onSave(isNew ? expand(t) : [t]);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const interval = t.interval_s || defaults[c.kind];
  return (
    <div className="drawer-backdrop" onClick={props.onClose}>
      <aside className="drawer drawer--form" role="dialog" aria-modal="true" aria-label={isNew ? "Adicionar ao monitor" : `Editar ${t.name}`} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{isNew ? "Adicionar ao monitor" : "Editar"}</span>
            <h2 className="display-23">{t.name || kindLabel(c.kind)}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={props.onClose} aria-label="Fechar">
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
          <div className="field">
            <span>Tipo</span>
            <div className="kind-grid" role="radiogroup" aria-label="Tipo de verificação">
              {kinds.map((k) => (
                <button key={k.id} type="button" role="radio" aria-checked={c.kind === k.id} className="kind-opt" onClick={() => c.kind !== k.id && setT((x) => ({ ...x, check: blank(k.id), interval_s: 0 }))}>
                  <span className="strong">{k.label}</span>
                  <span className="muted small">{k.hint}</span>
                </button>
              ))}
            </div>
          </div>
          <div className="form-grid">
            <label className="field">
              <span>Nome</span>
              <input className="input" value={t.name} onChange={(e) => setT({ ...t, name: e.target.value })} placeholder="PABX Matriz" />
            </label>
            <label className="field">
              <span>Grupo (cliente, filial…)</span>
              <input className="input" list="mon-groups" value={t.group} onChange={(e) => setT({ ...t, group: e.target.value })} placeholder="opcional" />
              <datalist id="mon-groups">
                {props.groups.map((g) => (
                  <option key={g} value={g} />
                ))}
              </datalist>
            </label>

            {c.kind === "ping" && (
              <label className="field form-grid__wide">
                <span>Endereço</span>
                <input className="input mono" value={c.host} onChange={(e) => setCheck({ host: e.target.value })} placeholder="192.168.1.1 ou servidor.com.br — vários: separe por vírgula" />
              </label>
            )}
            {(c.kind === "sip" || c.kind === "register") && (
              <>
                <label className="field form-grid__wide">
                  <span>PABX ou servidor SIP</span>
                  <input className="input mono" value={c.server} onChange={(e) => setCheck({ server: e.target.value })} placeholder="pabx.cliente.com.br:5060" />
                </label>
                <div className="field">
                  <span>Transporte</span>
                  <TransportPicker value={c.transport} onChange={(tr: SipTransport) => setCheck({ transport: tr })} />
                </div>
              </>
            )}
            {c.kind === "register" && (
              <>
                <label className="field">
                  <span>Ramal</span>
                  <input className="input mono" value={c.user} onChange={(e) => setCheck({ user: e.target.value })} />
                </label>
                <label className="field">
                  <span>Senha</span>
                  <input className="input mono" type="password" value={c.password} onChange={(e) => setCheck({ password: e.target.value })} autoComplete="new-password" />
                </label>
                <label className="field">
                  <span>Usuário de autenticação</span>
                  <input className="input mono" value={c.auth_user} onChange={(e) => setCheck({ auth_user: e.target.value })} placeholder="igual ao ramal" />
                </label>
                <label className="field">
                  <span>Domínio SIP</span>
                  <input className="input mono" value={c.domain} onChange={(e) => setCheck({ domain: e.target.value })} placeholder="igual ao servidor" />
                </label>
                <p className="muted small form-grid__full">Use um ramal só para teste: o monitor registra e cancela o registro a cada verificação. A senha fica guardada só neste computador.</p>
              </>
            )}
            {c.kind === "tcp" && (
              <>
                <label className="field">
                  <span>Endereço</span>
                  <input className="input mono" value={c.host} onChange={(e) => setCheck({ host: e.target.value })} placeholder="pabx.cliente.com.br" />
                </label>
                <label className="field">
                  <span>Porta</span>
                  <input className="input mono" type="number" min={1} max={65535} value={c.port} onChange={(e) => setCheck({ port: Number(e.target.value) })} />
                </label>
                <label className="check check--field">
                  <input type="checkbox" checked={c.tls} onChange={(e) => setCheck({ tls: e.target.checked })} />
                  TLS (confere o certificado)
                </label>
              </>
            )}
            {c.kind === "http" && (
              <>
                <label className="field form-grid__wide">
                  <span>URL</span>
                  <input className="input mono" value={c.url} onChange={(e) => setCheck({ url: e.target.value })} placeholder="https://pabx.cliente.com.br" />
                </label>
                <label className="field">
                  <span>Código esperado</span>
                  <input className="input mono" type="number" value={c.expect ?? ""} onChange={(e) => setCheck({ expect: e.target.value ? Number(e.target.value) : null })} placeholder="qualquer < 400" />
                </label>
              </>
            )}
            {c.kind === "internet" && (
              <label className="field">
                <span>Velocidade a cada</span>
                <select className="input" value={c.speed_every_min} onChange={(e) => setCheck({ speed_every_min: Number(e.target.value) })}>
                  <option value={0}>Não medir</option>
                  <option value={30}>30 min</option>
                  <option value={60}>1 h</option>
                  <option value={180}>3 h</option>
                  <option value={360}>6 h</option>
                  <option value={1440}>1 dia</option>
                </select>
              </label>
            )}
            <label className="field">
              <span>Verificar a cada</span>
              <select className="input" value={interval} onChange={(e) => setT({ ...t, interval_s: Number(e.target.value) })}>
                {intervals.map((i) => (
                  <option key={i} value={i}>{ivLabel(i)}{i === defaults[c.kind] ? " (padrão)" : ""}</option>
                ))}
              </select>
            </label>
          </div>
          {c.kind !== "internet" && (
            <details className="form-grid__more">
              <summary className="muted small">Limites de alerta</summary>
              <div className="form-grid">
                <label className="field">
                  <span>Atenção acima de (ms)</span>
                  <input className="input mono" type="number" value={th.warn_ms} onChange={(e) => setT({ ...t, thresholds: { ...th, warn_ms: Number(e.target.value) } })} />
                </label>
                <label className="field">
                  <span>Crítico acima de (ms)</span>
                  <input className="input mono" type="number" value={th.crit_ms} onChange={(e) => setT({ ...t, thresholds: { ...th, crit_ms: Number(e.target.value) } })} />
                </label>
                {c.kind === "ping" && (
                  <>
                    <label className="field">
                      <span>Atenção com perda de (%)</span>
                      <input className="input mono" type="number" step="0.5" value={th.warn_loss} onChange={(e) => setT({ ...t, thresholds: { ...th, warn_loss: Number(e.target.value) } })} />
                    </label>
                    <label className="field">
                      <span>Crítico com perda de (%)</span>
                      <input className="input mono" type="number" step="0.5" value={th.crit_loss} onChange={(e) => setT({ ...t, thresholds: { ...th, crit_loss: Number(e.target.value) } })} />
                    </label>
                  </>
                )}
              </div>
            </details>
          )}
          <label className="check">
            <input type="checkbox" checked={t.enabled} onChange={(e) => setT({ ...t, enabled: e.target.checked })} />
            Monitorando (desmarque para pausar sem apagar o histórico)
          </label>
          {err && <p className="error">{err}</p>}
          <div className="toolbar">
            <button type="submit" className="btn btn--primary" disabled={busy}>
              {isNew ? "Adicionar" : "Salvar"}
            </button>
            <button type="button" className="btn" onClick={props.onClose}>
              Cancelar
            </button>
          </div>
        </form>
      </aside>
    </div>
  );
}
