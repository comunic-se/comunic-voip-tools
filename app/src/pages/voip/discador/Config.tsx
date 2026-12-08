import { useEffect, useState } from "react";
import { ChevronDown, ChevronUp, Eye, EyeOff, Plus, Trash2, Volume2, X } from "lucide-react";
import { errorText, inApp, yeastar, type PbxView } from "../../../lib/core";
import {
  codecLabel,
  newAccount,
  notify,
  phone,
  usePhone,
  type AccountConfig,
  type CodecId,
  type FoundPort,
  type Devices,
  type PhoneConfig,
} from "../../../lib/phone";
import { TransportPicker } from "../Registro";
import { t, locale } from "../../../i18n";

const ALL_CODECS: CodecId[] = ["g722", "pcma", "pcmu"];

/** Configurações do discador: contas SIP, microfone e fone, preferências de chamada. */
export function Config({ startNew, onClose }: { startNew: boolean; onClose: () => void }) {
  const [cfg, setCfg] = useState<PhoneConfig | null>(null);
  const [devices, setDevices] = useState<Devices | null>(null);
  const [pbxs, setPbxs] = useState<PbxView[]>([]);
  const [editing, setEditing] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const live = usePhone();

  useEffect(() => {
    phone
      .config()
      .then((c) => {
        if (startNew) {
          c = { ...c, accounts: [...c.accounts, newAccount()] };
          setEditing(c.accounts.length - 1);
          setDirty(true);
        }
        setCfg(c);
      })
      .catch((e) => setErr(errorText(e)));
    phone.devices().then(setDevices).catch(() => setDevices(null));
    if (inApp()) yeastar.status().then(setPbxs).catch(() => setPbxs([]));
  }, [startNew]);

  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && !dirty && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose, dirty]);

  const upd = (p: Partial<PhoneConfig>) => {
    setCfg((c) => (c ? { ...c, ...p } : c));
    setDirty(true);
  };
  const updAcc = (i: number, p: Partial<AccountConfig>) => {
    setCfg((c) => (c ? { ...c, accounts: c.accounts.map((a, j) => (j === i ? { ...a, ...p } : a)) } : c));
    setDirty(true);
  };

  async function save() {
    if (!cfg) return;
    for (const a of cfg.accounts) {
      if (!a.server.trim() || !a.user.trim()) {
        setErr(t("Cada conta precisa do PABX e do ramal."));
        return;
      }
    }
    setSaving(true);
    setErr(null);
    try {
      const saved = await phone.saveConfig(cfg);
      setCfg(saved);
      setDirty(false);
      setEditing(null);
      notify("info", t("Configurações do discador salvas."));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="drawer-backdrop" onClick={() => !dirty && onClose()}>
      <aside className="drawer drawer--wide" role="dialog" aria-modal="true" aria-label={t("Configurações do discador")} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{t("Discador")}</span>
            <h2 className="display-23">{t("Contas e áudio")}</h2>
          </div>
          <button
            type="button"
            className="icon-btn"
            onClick={() => (!dirty || window.confirm(t("Sair sem salvar as alterações?"))) && onClose()}
            aria-label={t("Fechar")}
          >
            <X size={18} aria-hidden />
          </button>
        </header>
        {!cfg ? (
          <p className="muted">{err ?? t("Carregando…")}</p>
        ) : (
          <div className="drawer__body">
            <section className="cfg-block">
              <div className="cfg-block__head">
                <h3 className="strong">{t("Contas SIP (ramais)")}</h3>
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    upd({ accounts: [...cfg.accounts, newAccount()] });
                    setEditing(cfg.accounts.length);
                  }}
                >
                  <Plus size={15} aria-hidden />{" "}{t("Adicionar conta")}
                </button>
              </div>
              {cfg.accounts.length === 0 && <p className="muted">{t("Nenhuma conta. Adicione o ramal que o discador vai usar.")}</p>}
              <ul className="acc-list">
                {cfg.accounts.map((a, i) => {
                  const view = live.accounts.find((v) => v.id === a.id);
                  return (
                    <li key={a.id || `nova-${i}`} className="acc-list__item">
                      <div className="acc-list__row">
                        <div className="acc-list__titles">
                          <span className="strong">{a.label || (a.user ? `${a.user}@${a.server}` : t("Nova conta"))}</span>
                          <span className="muted small">
                            {a.user || "—"} · {a.server || t("sem PABX")}
                            {a.port ? `:${a.port}` : ""} · {a.transport.toUpperCase()}
                            {a.srtp !== "off" && " · SRTP"}
                            {view && ` · ${view.detail}`}
                          </span>
                        </div>
                        <label className="check" title={t("Conta usada para ligar quando não se escolhe outra")}>
                          <input type="radio" name="padrao" checked={cfg.default_account === a.id || (!cfg.default_account && i === 0)} onChange={() => upd({ default_account: a.id || null })} />
                          {t("Padrão")}
                        </label>
                        <label className="check">
                          <input type="checkbox" checked={a.enabled} onChange={(e) => updAcc(i, { enabled: e.target.checked })} />{" "}{t("Ativa")}
                        </label>
                        <button type="button" className="btn" onClick={() => setEditing(editing === i ? null : i)}>
                          {editing === i ? t("Fechar") : t("Editar")}
                        </button>
                        <button
                          type="button"
                          className="icon-btn"
                          aria-label={t("Remover conta")}
                          title={t("Remover conta")}
                          onClick={() => {
                            if (!window.confirm(t("Remover a conta {v0}?", { v0: a.label || a.user }))) return;
                            upd({ accounts: cfg.accounts.filter((_, j) => j !== i) });
                            setEditing(null);
                          }}
                        >
                          <Trash2 size={15} aria-hidden />
                        </button>
                      </div>
                      {editing === i && <AccountEditor a={a} pbxs={pbxs} onChange={(p) => updAcc(i, p)} />}
                    </li>
                  );
                })}
              </ul>
            </section>

            <section className="cfg-block">
              <h3 className="strong">{t("Microfone e fone")}</h3>
              <div className="cfg-grid">
                <label className="field">
                  <span>{t("Microfone")}</span>
                  <select className="input" value={cfg.input ?? ""} onChange={(e) => upd({ input: e.target.value || null })}>
                    <option value="">{t("Padrão do sistema")}{devices?.default_input ? ` (${devices.default_input})` : ""}</option>
                    {devices?.inputs.map((d) => (
                      <option key={d} value={d}>
                        {d}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="field">
                  <span>{t("Fone / alto-falante")}</span>
                  <select className="input" value={cfg.output ?? ""} onChange={(e) => upd({ output: e.target.value || null })}>
                    <option value="">{t("Padrão do sistema")}{devices?.default_output ? ` (${devices.default_output})` : ""}</option>
                    {devices?.outputs.map((d) => (
                      <option key={d} value={d}>
                        {d}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="field">
                  <span>{t("Volume do microfone ({v1}%)", { v1: Math.round(cfg.mic_gain * 100) })}</span>
                  <input type="range" min={0} max={3} step={0.05} value={cfg.mic_gain} onChange={(e) => upd({ mic_gain: Number(e.target.value) })} />
                </label>
                <label className="field">
                  <span>{t("Volume do fone ({v1}%)", { v1: Math.round(cfg.speaker_gain * 100) })}</span>
                  <input type="range" min={0} max={3} step={0.05} value={cfg.speaker_gain} onChange={(e) => upd({ speaker_gain: Number(e.target.value) })} />
                </label>
              </div>
              <div className="toolbar">
                <button type="button" className="btn" onClick={() => phone.testSpeaker().catch((e) => notify("error", errorText(e)))}>
                  <Volume2 size={15} aria-hidden />{" "}{t("Testar fone (toque)")}
                </button>
                <span className="muted small">{t("Salve antes de testar um dispositivo novo. Use fone de ouvido: o discador não cancela eco do alto-falante.")}</span>
              </div>
            </section>

            <section className="cfg-block">
              <h3 className="strong">{t("Chamadas")}</h3>
              <div className="cfg-grid">
                <label className="check">
                  <input type="checkbox" checked={cfg.ring} onChange={(e) => upd({ ring: e.target.checked })} />{" "}{t("Tocar ao receber chamada")}
                </label>
                <label className="check">
                  <input type="checkbox" checked={cfg.call_waiting} onChange={(e) => upd({ call_waiting: e.target.checked })} />{" "}{t("Chamada em espera (aceitar uma segunda chamada durante outra)")}
                </label>
                <div className="field">
                  <span>{t("Faixa de portas de áudio (RTP)")}</span>
                  <div className="port-range">
                    <input
                      className="input input--sm mono"
                      type="number"
                      min={1024}
                      max={65000}
                      value={cfg.rtp_ports[0]}
                      onChange={(e) => upd({ rtp_ports: [Number(e.target.value), cfg.rtp_ports[1]] })}
                      aria-label={t("Porta inicial")}
                    />
                    <span className="muted">a</span>
                    <input
                      className="input input--sm mono"
                      type="number"
                      min={1026}
                      max={65535}
                      value={cfg.rtp_ports[1]}
                      onChange={(e) => upd({ rtp_ports: [cfg.rtp_ports[0], Number(e.target.value)] })}
                      aria-label={t("Porta final")}
                    />
                  </div>
                </div>
              </div>
            </section>

            {err && <p className="error">{err}</p>}
            <div className="toolbar cfg-save">
              <button type="button" className="btn btn--primary" onClick={save} disabled={saving || !dirty}>
                {saving ? t("Salvando…") : t("Salvar")}
              </button>
              {dirty && <span className="muted small">{t("Alterações não salvas.")}</span>}
            </div>
          </div>
        )}
      </aside>
    </div>
  );
}

/** Procura em quais portas o PABX responde SIP e deixa escolher uma. */
function PortFinder({ server, onPick }: { server: string; onPick: (f: FoundPort) => void }) {
  const [busy, setBusy] = useState(false);
  const [found, setFound] = useState<FoundPort[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  async function go() {
    setBusy(true);
    setErr(null);
    setFound(null);
    try {
      setFound(await phone.findPorts(server.trim()));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="port-finder">
      <button type="button" className="btn btn--sm" onClick={go} disabled={busy || !server.trim()} title={t("Manda um OPTIONS SIP nas portas mais usadas (UDP, TCP e TLS) e mostra onde o PABX responde")}>
        {busy ? t("Procurando…") : t("Procurar a porta no PABX")}
      </button>
      {err && <span className="error small">{err}</span>}
      {found && found.length === 0 && (
        <span className="muted small">{t("Nenhuma porta SIP comum respondeu. Confira o endereço, o firewall ou se o PABX bloqueou este IP.")}</span>
      )}
      {found && found.length > 0 && (
        <ul className="port-finder__list">
          {found.map((f) => (
            <li key={`${f.transport}-${f.port}`}>
              <span className="mono">
                {f.port}/{f.transport.toUpperCase()}
              </span>
              <span className="muted small">
                {f.ms.toLocaleString(locale())} ms · {f.status}
                {f.agent && ` · ${f.agent}`}
              </span>
              <button type="button" className="btn btn--sm" onClick={() => onPick(f)}>
                {t("Usar")}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function AccountEditor({ a, pbxs, onChange }: { a: AccountConfig; pbxs: PbxView[]; onChange: (p: Partial<AccountConfig>) => void }) {
  const [show, setShow] = useState(false);
  const move = (i: number, d: number) => {
    const c = [...a.codecs];
    const j = i + d;
    if (j < 0 || j >= c.length) return;
    [c[i], c[j]] = [c[j], c[i]];
    onChange({ codecs: c });
  };
  const toggle = (id: CodecId, on: boolean) => {
    const c = on ? [...a.codecs, id] : a.codecs.filter((x) => x !== id);
    if (c.length) onChange({ codecs: c });
  };
  const order = [...a.codecs, ...ALL_CODECS.filter((c) => !a.codecs.includes(c))];
  return (
    <div className="acc-edit">
      <div className="cfg-grid">
        <label className="field">
          <span>{t("Nome da conta (opcional)")}</span>
          <input className="input" value={a.label} onChange={(e) => onChange({ label: e.target.value })} placeholder={t("Ex.: Suporte – 1001")} />
        </label>
        <label className="field">
          <span>{t("PABX (endereço)")}</span>
          <input
            className="input mono"
            value={a.server}
            onChange={(e) => onChange({ server: e.target.value })}
            onBlur={() => {
              // "pabx:5080" digitado junto: a porta vai para o campo dela
              const m = a.server.trim().match(/^(?:sips?:)?([^:/;]+):(\d{1,5})$/);
              if (m) onChange({ server: m[1], port: a.port ?? Number(m[2]) });
            }}
            placeholder={t("pabx.cliente.com.br ou 200.0.0.10")}
          />
        </label>
        <div className="field">
          <span>{t("Porta SIP")}</span>
          <input
            className="input mono"
            type="number"
            min={1}
            max={65535}
            value={a.port ?? ""}
            onChange={(e) => {
              const n = Number(e.target.value);
              onChange({ port: e.target.value === "" || !n ? null : Math.min(65535, Math.max(1, Math.round(n))) });
            }}
            placeholder={t("{v0} (padrão) ou SRV do DNS", { v0: a.transport === "tls" ? 5061 : 5060 })}
          />
          <PortFinder server={a.server} onPick={(f) => onChange({ port: f.port, transport: f.transport })} />
        </div>
        <label className="field">
          <span>{t("Ramal")}</span>
          <input className="input mono" value={a.user} onChange={(e) => onChange({ user: e.target.value })} placeholder="1001" />
        </label>
        <label className="field">
          <span>{t("Senha de registro")}</span>
          <span className="pwd">
            <input
              className="input mono"
              type={show ? "text" : "password"}
              value={a.password}
              onChange={(e) => onChange({ password: e.target.value })}
              onFocus={(e) => a.password === "••••••" && e.target.select()}
              autoComplete="new-password"
            />
            <button type="button" className="icon-btn" onClick={() => setShow(!show)} aria-label={show ? t("Esconder senha") : t("Mostrar senha")}>
              {show ? <EyeOff size={15} aria-hidden /> : <Eye size={15} aria-hidden />}
            </button>
          </span>
        </label>
        <label className="field">
          <span>{t("Usuário de autenticação (se diferente)")}</span>
          <input className="input mono" value={a.auth_user} onChange={(e) => onChange({ auth_user: e.target.value })} placeholder={t("igual ao ramal")} />
        </label>
        <label className="field">
          <span>{t("Domínio SIP (multi-tenant)")}</span>
          <input className="input mono" value={a.domain} onChange={(e) => onChange({ domain: e.target.value })} placeholder={t("igual ao PABX")} />
        </label>
        <label className="field">
          <span>{t("Nome exibido")}</span>
          <input className="input" value={a.display_name} onChange={(e) => onChange({ display_name: e.target.value })} placeholder={t("Como aparece para quem recebe")} />
        </label>
        <div className="field">
          <span>{t("Transporte")}</span>
          <TransportPicker value={a.transport} onChange={(t) => onChange({ transport: t, srtp: t === "tls" && a.srtp === "off" ? "required" : a.srtp })} />
        </div>
        <div className="field">
          <span>{t("Áudio cifrado (SRTP)")}</span>
          <div className="segmented" role="radiogroup" aria-label="SRTP">
            {(
              [
                ["off", t("Desligado")],
                ["optional", t("Se o PABX aceitar")],
                ["required", t("Obrigatório")],
              ] as const
            ).map(([v, l]) => (
              <button key={v} type="button" role="radio" aria-checked={a.srtp === v} className="segmented__opt" onClick={() => onChange({ srtp: v })}>
                {l}
              </button>
            ))}
          </div>
        </div>
        <div className="field">
          <span>{t("DTMF (teclas na chamada)")}</span>
          <div className="segmented" role="radiogroup" aria-label="DTMF">
            {(
              [
                ["auto", t("Automático")],
                ["rfc2833", t("RFC 2833")],
                ["info", t("SIP INFO")],
              ] as const
            ).map(([v, l]) => (
              <button key={v} type="button" role="radio" aria-checked={a.dtmf === v} className="segmented__opt" onClick={() => onChange({ dtmf: v })}>
                {l}
              </button>
            ))}
          </div>
        </div>
        <div className="field">
          <span>{t("Codecs (ordem de preferência)")}</span>
          <ul className="codec-list">
            {order.map((c) => {
              const on = a.codecs.includes(c);
              const i = a.codecs.indexOf(c);
              return (
                <li key={c} className={on ? "" : "codec-list__off"}>
                  <label className="check">
                    <input type="checkbox" checked={on} onChange={(e) => toggle(c, e.target.checked)} /> {codecLabel[c]}
                  </label>
                  {on && (
                    <span className="codec-list__move">
                      <button type="button" className="icon-btn" onClick={() => move(i, -1)} disabled={i === 0} aria-label={t("Subir {v0}", { v0: codecLabel[c] })}>
                        <ChevronUp size={14} aria-hidden />
                      </button>
                      <button type="button" className="icon-btn" onClick={() => move(i, 1)} disabled={i === a.codecs.length - 1} aria-label={t("Descer {v0}", { v0: codecLabel[c] })}>
                        <ChevronDown size={14} aria-hidden />
                      </button>
                    </span>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
        <label className="field">
          <span>{t("Caixa postal (código)")}</span>
          <input className="input mono" value={a.voicemail} onChange={(e) => onChange({ voicemail: e.target.value })} placeholder={t("*2 na Yeastar")} />
        </label>
        <label className="field">
          <span>{t("Validade do registro (s)")}</span>
          <input className="input mono" type="number" min={60} max={3600} value={a.expires} onChange={(e) => onChange({ expires: Number(e.target.value) || 300 })} />
        </label>
        {pbxs.length > 0 && (
          <label className="field">
            <span>{t("Yeastar do Monitor (contatos e presença)")}</span>
            <select className="input" value={a.pbx_id ?? ""} onChange={(e) => onChange({ pbx_id: e.target.value || null })}>
              <option value="">{t("Nenhuma")}</option>
              {pbxs.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      <div className="acc-edit__checks">
        <label className="check">
          <input type="checkbox" checked={a.register} onChange={(e) => onChange({ register: e.target.checked })} />{" "}{t("Registrar no PABX (receber chamadas)")}
        </label>
        <label className="check">
          <input type="checkbox" checked={a.auto_answer} onChange={(e) => onChange({ auto_answer: e.target.checked })} />{" "}{t("Atender automaticamente")}
        </label>
        <label className="check">
          <input type="checkbox" checked={a.dnd} onChange={(e) => onChange({ dnd: e.target.checked })} />{" "}{t("Não perturbe (recusa as chamadas recebidas)")}
        </label>
      </div>
      {a.transport === "tls" && (
        <p className="muted small">
          {t("Yeastar: em Configurações SIP → Transporte, habilite TLS (porta 5061) e, no ramal, SRTP. Com TLS a senha e a sinalização vão cifradas; com SRTP, o áudio.")}
        </p>
      )}
    </div>
  );
}
