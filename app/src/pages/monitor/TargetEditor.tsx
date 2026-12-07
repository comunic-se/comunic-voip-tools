import { useEffect, useState } from "react";
import { X } from "lucide-react";
import type { CheckKind, CheckSpec, MonitorTarget, SipTransport } from "../../lib/core";
import { TransportPicker } from "../voip/Registro";
import { ServerPort } from "../../components/ServerPort";
import { t, N_ } from "../../i18n";

export const kinds: { id: CheckKind; label: string; hint: string }[] = [
  { id: "ping", label: N_("Ping"), hint: N_("Latência, perda, jitter e MOS de roteador, link ou servidor.") },
  { id: "sip", label: N_("SIP (OPTIONS)"), hint: N_("PABX ou tronco respondendo SIP.") },
  { id: "register", label: N_("Registro de ramal"), hint: N_("Registra um ramal de teste e cancela o registro em seguida.") },
  { id: "tcp", label: N_("Porta TCP/TLS"), hint: N_("Porta aberta e, com TLS, o certificado.") },
  { id: "http", label: N_("Página web"), hint: N_("Site ou painel respondendo, e o certificado se for https.") },
  { id: "internet", label: N_("Link de internet"), hint: N_("Troca de IP público e velocidade/bufferbloat agendados.") },
  { id: "route", label: N_("Rota (MTR)"), hint: N_("Saltos, perda e latência até o destino; avisa quando o caminho muda.") },
];
export const kindLabel = (k: CheckKind) => { const l = kinds.find((x) => x.id === k)?.label; return l ? t(l) : k; };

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
function expand(tg: MonitorTarget): MonitorTarget[] {
  const c = tg.check;
  const key = c.kind === "ping" || c.kind === "tcp" || c.kind === "route" ? "host" : c.kind === "sip" ? "server" : c.kind === "http" ? "url" : null;
  if (!key) return [tg];
  const raw = String((c as unknown as Record<string, unknown>)[key] ?? "");
  const list = [...new Set(raw.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean))];
  if (list.length <= 1) return [tg];
  return list.map((a) => ({ ...tg, name: tg.name.trim() ? `${tg.name.trim()} · ${a}` : a, check: { ...c, [key]: a } as CheckSpec }));
}

export function TargetEditor(props: { target: MonitorTarget; groups: string[]; onSave: (tg: MonitorTarget[]) => Promise<void>; onClose: () => void }) {
  const [tg, setT] = useState<MonitorTarget>(props.target);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const isNew = !props.target.id;
  const c = tg.check;
  const setCheck = (p: Partial<CheckSpec>) => setT((x) => ({ ...x, check: { ...x.check, ...p } as CheckSpec }));
  const th = tg.thresholds;

  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && props.onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [props]);

  async function save() {
    setBusy(true);
    setErr(null);
    try {
      await props.onSave(isNew ? expand(tg) : [tg]);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const interval = tg.interval_s || defaults[c.kind];
  return (
    <div className="drawer-backdrop" onClick={props.onClose}>
      <aside className="drawer drawer--form" role="dialog" aria-modal="true" aria-label={isNew ? t("Adicionar ao monitor") : t("Editar {name}", { name: tg.name })} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{isNew ? t("Adicionar ao monitor") : t("Editar")}</span>
            <h2 className="display-23">{tg.name || kindLabel(c.kind)}</h2>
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
          <div className="field">
            <span>{t("Tipo")}</span>
            <div className="kind-grid" role="radiogroup" aria-label={t("Tipo de verificação")}>
              {kinds.map((k) => (
                <button key={k.id} type="button" role="radio" aria-checked={c.kind === k.id} className="kind-opt" onClick={() => c.kind !== k.id && setT((x) => ({ ...x, check: blank(k.id), interval_s: 0 }))}>
                  <span className="strong">{t(k.label)}</span>
                  <span className="muted small">{t(k.hint)}</span>
                </button>
              ))}
            </div>
          </div>
          <div className="form-grid">
            <label className="field">
              <span>{t("Nome")}</span>
              <input className="input" value={tg.name} onChange={(e) => setT({ ...tg, name: e.target.value })} placeholder={t("PABX Matriz")} />
            </label>
            <label className="field">
              <span>{t("Grupo (cliente, filial…)")}</span>
              <input className="input" list="mon-groups" value={tg.group} onChange={(e) => setT({ ...tg, group: e.target.value })} placeholder={t("opcional")} />
              <datalist id="mon-groups">
                {props.groups.map((g) => (
                  <option key={g} value={g} />
                ))}
              </datalist>
            </label>

            {c.kind === "ping" && (
              <label className="field form-grid__wide">
                <span>{t("Endereço")}</span>
                <input className="input mono" value={c.host} onChange={(e) => setCheck({ host: e.target.value })} placeholder={t("192.168.1.1 ou servidor.com.br — vários: separe por vírgula")} />
              </label>
            )}
            {(c.kind === "sip" || c.kind === "register") && (
              <>
                <ServerPort value={c.server} transport={c.transport} onChange={(server) => setCheck({ server })} />
                <div className="field">
                  <span>{t("Transporte")}</span>
                  <TransportPicker value={c.transport} onChange={(tr: SipTransport) => setCheck({ transport: tr })} />
                </div>
              </>
            )}
            {c.kind === "register" && (
              <>
                <label className="field">
                  <span>{t("Ramal")}</span>
                  <input className="input mono" value={c.user} onChange={(e) => setCheck({ user: e.target.value })} />
                </label>
                <label className="field">
                  <span>{t("Senha")}</span>
                  <input className="input mono" type="password" value={c.password} onChange={(e) => setCheck({ password: e.target.value })} autoComplete="new-password" />
                </label>
                <label className="field">
                  <span>{t("Usuário de autenticação")}</span>
                  <input className="input mono" value={c.auth_user} onChange={(e) => setCheck({ auth_user: e.target.value })} placeholder={t("igual ao ramal")} />
                </label>
                <label className="field">
                  <span>{t("Domínio SIP")}</span>
                  <input className="input mono" value={c.domain} onChange={(e) => setCheck({ domain: e.target.value })} placeholder={t("igual ao servidor")} />
                </label>
                <p className="muted small form-grid__full">{t("Use um ramal só para teste: o monitor registra e cancela o registro a cada verificação. A senha fica guardada só neste computador.")}</p>
              </>
            )}
            {c.kind === "tcp" && (
              <>
                <label className="field">
                  <span>{t("Endereço")}</span>
                  <input className="input mono" value={c.host} onChange={(e) => setCheck({ host: e.target.value })} placeholder="pabx.cliente.com.br" />
                </label>
                <label className="field">
                  <span>{t("Porta")}</span>
                  <input className="input mono" type="number" min={1} max={65535} value={c.port} onChange={(e) => setCheck({ port: Number(e.target.value) })} />
                </label>
                <label className="check check--field">
                  <input type="checkbox" checked={c.tls} onChange={(e) => setCheck({ tls: e.target.checked })} />
                  {t("TLS (confere o certificado)")}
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
                  <span>{t("Código esperado")}</span>
                  <input className="input mono" type="number" value={c.expect ?? ""} onChange={(e) => setCheck({ expect: e.target.value ? Number(e.target.value) : null })} placeholder={t("qualquer < 400")} />
                </label>
              </>
            )}
            {c.kind === "internet" && (
              <label className="field">
                <span>{t("Velocidade a cada")}</span>
                <select className="input" value={c.speed_every_min} onChange={(e) => setCheck({ speed_every_min: Number(e.target.value) })}>
                  <option value={0}>{t("Não medir")}</option>
                  <option value={30}>30 min</option>
                  <option value={60}>1 h</option>
                  <option value={180}>3 h</option>
                  <option value={360}>6 h</option>
                  <option value={1440}>{t("1 dia")}</option>
                </select>
              </label>
            )}
            <label className="field">
              <span>{t("Verificar a cada")}</span>
              <select className="input" value={interval} onChange={(e) => setT({ ...tg, interval_s: Number(e.target.value) })}>
                {intervals.map((i) => (
                  <option key={i} value={i}>{ivLabel(i)}{i === defaults[c.kind] ? t(" (padrão)") : ""}</option>
                ))}
              </select>
            </label>
          </div>
          {c.kind !== "internet" && (
            <details className="form-grid__more">
              <summary className="muted small">{t("Limites de alerta")}</summary>
              <div className="form-grid">
                <label className="field">
                  <span>{t("Atenção acima de (ms)")}</span>
                  <input className="input mono" type="number" value={th.warn_ms} onChange={(e) => setT({ ...tg, thresholds: { ...th, warn_ms: Number(e.target.value) } })} />
                </label>
                <label className="field">
                  <span>{t("Crítico acima de (ms)")}</span>
                  <input className="input mono" type="number" value={th.crit_ms} onChange={(e) => setT({ ...tg, thresholds: { ...th, crit_ms: Number(e.target.value) } })} />
                </label>
                {c.kind === "ping" && (
                  <>
                    <label className="field">
                      <span>{t("Atenção com perda de (%)")}</span>
                      <input className="input mono" type="number" step="0.5" value={th.warn_loss} onChange={(e) => setT({ ...tg, thresholds: { ...th, warn_loss: Number(e.target.value) } })} />
                    </label>
                    <label className="field">
                      <span>{t("Crítico com perda de (%)")}</span>
                      <input className="input mono" type="number" step="0.5" value={th.crit_loss} onChange={(e) => setT({ ...tg, thresholds: { ...th, crit_loss: Number(e.target.value) } })} />
                    </label>
                  </>
                )}
              </div>
            </details>
          )}
          <label className="check">
            <input type="checkbox" checked={tg.enabled} onChange={(e) => setT({ ...tg, enabled: e.target.checked })} />
            {t("Monitorando (desmarque para pausar sem apagar o histórico)")}
          </label>
          {err && <p className="error">{err}</p>}
          <div className="toolbar">
            <button type="submit" className="btn btn--primary" disabled={busy}>
              {isNew ? t("Adicionar") : t("Salvar")}
            </button>
            <button type="button" className="btn" onClick={props.onClose}>
              {t("Cancelar")}
            </button>
          </div>
        </form>
      </aside>
    </div>
  );
}
