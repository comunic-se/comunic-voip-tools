import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  ArrowRightLeft,
  Delete,
  Grid3x3,
  History,
  Lock,
  Merge,
  Mic,
  MicOff,
  Pause,
  Phone,
  PhoneIncoming,
  PhoneOff,
  PhoneOutgoing,
  Play,
  RefreshCw,
  ScrollText,
  Settings,
  Split,
  Users,
  Voicemail,
} from "lucide-react";
import { br, errorText } from "../../lib/core";
import {
  accountStateText,
  duration,
  notify,
  phone,
  stateText,
  usePhone,
  who,
  type AccountView,
  type CallView,
  type MediaStats,
} from "../../lib/phone";
import { Config } from "./discador/Config";
import { Recentes } from "./discador/Recentes";
import { Contatos } from "./discador/Contatos";
import { LogSip } from "./discador/LogSip";
import { t, useLang } from "../../i18n";

const KEYS: [string, string][] = [
  ["1", ""], ["2", "ABC"], ["3", "DEF"],
  ["4", "GHI"], ["5", "JKL"], ["6", "MNO"],
  ["7", "PQRS"], ["8", "TUV"], ["9", "WXYZ"],
  ["*", ""], ["0", "+"], ["#", ""],
];

const run = (p: Promise<unknown>) => p.catch((e) => notify("error", errorText(e)));

function useNow(active: boolean) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [active]);
  return now;
}

/** Discador (softphone): várias contas, chamadas, transferência, conferência, histórico e contatos. */
export function Discador() {
  const st = usePhone();
  const [number, setNumber] = useState("");
  const [account, setAccount] = useState<string | null>(null);
  const [side, setSide] = useState<"recentes" | "contatos">("recentes");
  const [config, setConfig] = useState<false | "contas" | "nova">(false);
  const [log, setLog] = useState<string | null>(null);
  /** Consulta para transferência assistida: chamada original → chamada de consulta. */
  const [consult, setConsult] = useState<Record<string, string>>({});

  const live = st.calls.filter((c) => c.state !== "ended");
  const usable = st.accounts.filter((a) => a.state !== "disabled");
  const acc = usable.find((a) => a.id === account) ?? usable.find((a) => a.is_default) ?? usable[0];

  useEffect(() => {
    // consulta encerrada: esquece o vínculo
    const ids = new Set(live.map((c) => c.id));
    const entries = Object.entries(consult);
    const next = entries.filter(([a, b]) => ids.has(a) && ids.has(b));
    if (next.length !== entries.length) setConsult(Object.fromEntries(next));
  }, [live, consult]);

  async function dial(target = number) {
    const t = target.trim();
    if (!t) {
      // rediscar o último número
      const last = (await phone.history(20).catch(() => [])).find((h) => h.outgoing);
      if (last) setNumber(last.number);
      return;
    }
    try {
      await phone.dial(t, acc?.id);
      setNumber("");
    } catch (e) {
      notify("error", errorText(e));
    }
  }

  async function consultFor(original: string, target: string) {
    try {
      const id = await phone.dial(target, st.calls.find((c) => c.id === original)?.account);
      setConsult((c) => ({ ...c, [original]: id }));
    } catch (e) {
      notify("error", errorText(e));
    }
  }

  const noAccounts = st.ready && st.accounts.length === 0;

  return (
    <div className="phone">
      <div className="phone__main">
        <div className="phone-accounts" aria-label={t("Contas SIP")}>
          {st.accounts.map((a) => (
            <AccountChip key={a.id} a={a} onLog={() => setLog(a.id)} />
          ))}
          <button type="button" className="btn phone-accounts__cfg" onClick={() => setConfig("contas")}>
            <Settings size={16} aria-hidden />{" "}{t("Contas e áudio")}
          </button>
        </div>

        {noAccounts ? (
          <section className="panel phone-empty">
            <span className="phone-empty__icon" aria-hidden>
              <Phone size={26} />
            </span>
            <h2 className="display-23">{t("Cadastre um ramal para começar")}</h2>
            <p className="muted">
              {t("Informe o PABX, o ramal e a senha. Funciona com Yeastar, Asterisk, Issabel, 3CX e qualquer PABX SIP — por UDP, TCP ou TLS, com áudio cifrado (SRTP).")}
            </p>
            <button type="button" className="btn btn--primary" onClick={() => setConfig("nova")}>
              {t("Cadastrar conta")}
            </button>
          </section>
        ) : st.calls.length === 0 ? (
          <section className="panel phone-idle">
            <p className="display-23">{t("Nenhuma chamada agora")}</p>
            <p className="muted">
              {t("Digite um número ao lado ou escolha um contato. Chamadas recebidas tocam aqui e na bandeja, mesmo com a janela fechada.")}
            </p>
          </section>
        ) : (
          <div className="calls">
            {st.calls.map((c) => (
              <CallCard
                key={c.id}
                c={c}
                stats={st.stats[c.id]}
                others={live.filter((o) => o.id !== c.id)}
                consultId={consult[c.id]}
                consultOf={Object.entries(consult).find(([, b]) => b === c.id)?.[0]}
                onConsult={(t) => consultFor(c.id, t)}
              />
            ))}
          </div>
        )}
      </div>

      <aside className="phone__side">
        <Dialpad number={number} setNumber={setNumber} onDial={() => dial()} accounts={usable} account={acc ?? null} setAccount={setAccount} />
        <div className="panel phone-lists">
          <div className="tabs" role="tablist" aria-label={t("Recentes e contatos")}>
            <button type="button" role="tab" className="tabs__tab" aria-selected={side === "recentes"} onClick={() => setSide("recentes")}>
              <History size={15} aria-hidden />{" "}{t("Recentes")}
            </button>
            <button type="button" role="tab" className="tabs__tab" aria-selected={side === "contatos"} onClick={() => setSide("contatos")}>
              <Users size={15} aria-hidden />{" "}{t("Contatos")}
            </button>
          </div>
          {side === "recentes" ? (
            <Recentes rev={st.historyRev} onPick={setNumber} onCall={(n) => dial(n)} />
          ) : (
            <Contatos onPick={setNumber} onCall={(n) => dial(n)} />
          )}
        </div>
      </aside>

      {config && <Config startNew={config === "nova"} onClose={() => setConfig(false)} />}
      {log && <LogSip account={log} accounts={st.accounts} onClose={() => setLog(null)} />}
    </div>
  );
}

function AccountChip({ a, onLog }: { a: AccountView; onLog: () => void }) {
  const level =
    a.state === "registered" || a.state === "no_register" ? "ok" : a.state === "failed" ? "critical" : a.state === "disabled" ? "no_data" : "warning";
  return (
    <div className={`acc-chip acc-chip--${level}`} title={a.detail}>
      <span className="acc-chip__dot" aria-hidden />
      <div className="acc-chip__text">
        <span className="strong">
          {a.label}
          {a.is_default && <span className="badge badge--accent">{t("padrão")}</span>}
          {a.dnd && <span className="badge badge--warn">{t("não perturbe")}</span>}
        </span>
        <span className="muted small acc-chip__detail">
          {accountStateText(a.state)} · {a.address ?? a.transport}
          {a.transport === "TLS" && a.tls_verified === false && t(" · certificado não confere")}
          {a.state === "failed" && ` · ${a.detail}`}
        </span>
      </div>
      {a.suggestion && (
        <button
          type="button"
          className="btn btn--sm btn--primary"
          title={t("O PABX não responde onde a conta aponta, mas respondeu SIP em {port}/{v1}{v2}", { port: a.suggestion.port, v1: a.suggestion.transport.toUpperCase(), v2: a.suggestion.agent ? ` (${a.suggestion.agent})` : "" })}
          onClick={() =>
            phone
              .usePort(a.id, a.suggestion!)
              .then(() => notify("info", t("{label}: agora em {port}/{v2}.", { label: a.label, port: a.suggestion!.port, v2: a.suggestion!.transport.toUpperCase() })))
              .catch((e) => notify("error", errorText(e)))
          }
        >
          {t("Usar porta {port}/{v3}", { port: a.suggestion.port, v3: a.suggestion.transport.toUpperCase() })}
        </button>
      )}
      {a.mwi_new > 0 && (
        <span className="acc-chip__mwi" title={t("{mwi_new} recado(s) novo(s) na caixa postal", { mwi_new: a.mwi_new })}>
          <Voicemail size={14} aria-hidden /> {a.mwi_new}
        </span>
      )}
      {a.state !== "disabled" && (
        <>
          <button type="button" className="icon-btn" onClick={onLog} aria-label={t("Log SIP de {label}", { label: a.label })} title={t("Log SIP (troca de mensagens)")}>
            <ScrollText size={15} aria-hidden />
          </button>
          <button type="button" className="icon-btn" onClick={() => run(phone.reregister(a.id))} aria-label={t("Registrar {label} de novo", { label: a.label })} title={t("Registrar de novo")}>
            <RefreshCw size={15} aria-hidden />
          </button>
        </>
      )}
    </div>
  );
}

function Dialpad(props: {
  number: string;
  setNumber: (n: string) => void;
  onDial: () => void;
  accounts: AccountView[];
  account: AccountView | null;
  setAccount: (id: string) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const press = (k: string) => {
    props.setNumber(props.number + k);
    input.current?.focus();
  };
  const vm = props.account?.voicemail;
  return (
    <section className="panel dialpad" aria-label={t("Teclado do discador")}>
      <form
        className="dialpad__display"
        onSubmit={(e) => {
          e.preventDefault();
          props.onDial();
        }}
      >
        <input
          ref={input}
          className="dialpad__input mono"
          value={props.number}
          onChange={(e) => props.setNumber(e.target.value.replace(/[^\d*#+a-zA-Z@.:_-]/g, ""))}
          placeholder={t("Número ou ramal")}
          aria-label={t("Número")}
          inputMode="tel"
          autoComplete="off"
        />
        {props.number && (
          <button type="button" className="icon-btn" onClick={() => props.setNumber(props.number.slice(0, -1))} aria-label={t("Apagar")}>
            <Delete size={17} aria-hidden />
          </button>
        )}
      </form>
      <div className="keypad">
        {KEYS.map(([k, sub]) => (
          <button key={k} type="button" className="keypad__key" onClick={() => press(k)}>
            <span className="keypad__digit">{k}</span>
            <span className="keypad__sub">{sub}</span>
          </button>
        ))}
      </div>
      <div className="dialpad__foot">
        {props.accounts.length > 1 ? (
          <select className="input input--sm" value={props.account?.id ?? ""} onChange={(e) => props.setAccount(e.target.value)} aria-label={t("Ligar pela conta")}>
            {props.accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.label}
              </option>
            ))}
          </select>
        ) : (
          <span className="muted small dialpad__acc">{props.account ? props.account.label : t("Sem conta")}</span>
        )}
        {vm && (
          <button type="button" className="icon-btn" title={t("Caixa postal ({vm})", { vm })} aria-label={t("Caixa postal")} onClick={() => run(phone.dial(vm, props.account?.id))}>
            <Voicemail size={16} aria-hidden />
          </button>
        )}
        <button
          type="button"
          className="call-btn call-btn--go"
          onClick={props.onDial}
          disabled={!props.account}
          aria-label={props.number ? t("Ligar para {number}", { number: props.number }) : t("Rediscar")}
          title={props.number ? t("Ligar") : t("Rediscar o último número")}
        >
          <Phone size={22} aria-hidden />
        </button>
      </div>
    </section>
  );
}

function mosLevel(m: number | null | undefined) {
  if (m == null) return "no_data";
  return m >= 4 ? "ok" : m >= 3.6 ? "warning" : "critical";
}

function Quality({ s }: { s: MediaStats }) {
  return (
    <div className="quality" aria-label={t("Qualidade da chamada")}>
      <span className={`quality__mos quality__mos--${mosLevel(s.mos)}`} title={t("MOS: nota de 1 a 4,5 da qualidade de voz, calculada do jitter, da perda e do atraso reais")}>
        MOS {s.mos != null ? br(s.mos, 1) : "—"}
        {s.mos_label && <small>{s.mos_label}</small>}
      </span>
      <span title={t("Variação do atraso dos pacotes que chegam")}>
        jitter <b>{br(s.rx_jitter_ms, 1)} ms</b>
      </span>
      <span title={t("Pacotes perdidos no áudio que chega (último segundo)")} className={s.rx_loss_pct > 1 ? "quality__bad" : ""}>
        {t("perda ↓")}{" "}<b>{br(s.rx_loss_pct, 1)}%</b>
      </span>
      {s.remote_loss_pct != null && (
        <span title={t("Perda que o outro lado vê no áudio que enviamos (RTCP)")} className={s.remote_loss_pct > 1 ? "quality__bad" : ""}>
          {t("perda ↑")}{" "}<b>{br(s.remote_loss_pct, 1)}%</b>
        </span>
      )}
      {s.rtt_ms != null && (
        <span title={t("Ida e volta medida pelo RTCP")}>
          RTT <b>{br(s.rtt_ms, 0)} ms</b>
        </span>
      )}
      <span title={t("Áudio guardado para absorver o jitter")}>
        buffer <b>{s.buffer_ms} ms</b>
      </span>
      <span className="mono muted small quality__addr" title={t("Endereço de mídia do outro lado")}>
        {s.remote}
      </span>
    </div>
  );
}

function CallCard(props: {
  c: CallView;
  stats?: MediaStats;
  others: CallView[];
  consultId?: string;
  consultOf?: string;
  onConsult: (target: string) => void;
}) {
  const { c, stats } = props;
  const now = useNow(c.state !== "ended");
  const [panel, setPanel] = useState<null | "teclado" | "transferir">(null);
  const [target, setTarget] = useState("");
  const [digits, setDigits] = useState("");
  const connected = c.state === "connected";
  const elapsed = c.connected ? (now - c.connected) / 1000 : (now - c.started) / 1000;
  const consultCall = props.others.find((o) => o.id === props.consultId);
  const confPartners = props.others.filter((o) => o.state === "connected" && !o.conference);
  const lang = useLang();
  const st = useMemo(() => {
    if (c.state === "ended") return c.reason ?? t("Encerrada");
    if (c.transfer) return c.transfer;
    if (connected && c.held) return t("Em espera");
    if (connected && c.remote_held) return t("O outro lado colocou você em espera");
    return stateText(c.state);
  }, [c, connected, lang]); // eslint-disable-line react-hooks/exhaustive-deps

  const sendDigit = (k: string) => {
    setDigits((d) => (d + k).slice(-24));
    run(phone.dtmf(c.id, k));
  };

  useEffect(() => {
    if (panel !== "teclado") return;
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement) return;
      if (/^[0-9*#]$/.test(e.key)) sendDigit(e.key);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [panel]);

  const cls = ["call", `call--${c.state}`, c.held ? "call--held" : "", c.conference ? "call--conf" : ""].filter(Boolean).join(" ");
  return (
    <article className={cls} aria-label={t("Chamada com {c}", { c: who(c) })}>
      <header className="call__head">
        <span className="call__avatar" aria-hidden>
          {c.outgoing ? <PhoneOutgoing size={18} /> : <PhoneIncoming size={18} />}
        </span>
        <div className="call__who">
          <h3 className="display-23">{who(c)}</h3>
          <span className="muted small">
            {who(c) !== c.number ? `${c.number} · ` : ""}
            {c.account_label}
          </span>
        </div>
        <div className="call__state">
          <span className="call__timer mono">{c.state === "ended" ? "" : duration(elapsed)}</span>
          <span className="small call__status">{st}</span>
        </div>
      </header>
      {(c.codec || c.srtp || c.conference || c.muted) && (
        <div className="call__badges">
          {c.codec && <span className="chip">{c.codec}</span>}
          {c.srtp && (
            <span className="chip chip--ok">
              <Lock size={11} aria-hidden /> SRTP{c.tls ? " + TLS" : ""}
            </span>
          )}
          {c.conference && <span className="chip chip--accent">{t("Conferência")}</span>}
          {c.muted && <span className="chip chip--warn">{t("Microfone mudo")}</span>}
        </div>
      )}

      {connected && stats && <Quality s={stats} />}
      {connected && stats?.no_rtp_s != null && !c.held && !c.remote_held && (
        <p className="call__alert">
        {t("Nenhum áudio chegando há {no_rtp_s} s. Causa comum: NAT/firewall bloqueando o RTP ou SIP ALG no roteador. Rode o teste de SIP ALG (menu Testes) e confira se a faixa de portas RTP está liberada.", { no_rtp_s: stats.no_rtp_s })}
      </p>
      )}
      {connected && stats && stats.srtp_fail > 0 && (
        <p className="call__alert">{t("{srtp_fail} pacotes SRTP rejeitados (chave não confere). Confira o SRTP da conta no PABX.", { srtp_fail: stats.srtp_fail })}</p>
      )}

      {c.state !== "ended" && (
        <div className="call__actions">
          {c.state === "incoming" ? (
            <>
              <button type="button" className="call-btn call-btn--go call-btn--wide" onClick={() => run(phone.answer(c.id))}>
                <Phone size={18} aria-hidden />{" "}{t("Atender")}
              </button>
              <button type="button" className="btn" onClick={() => run(phone.reject(c.id, true))}>
                {t("Recusar")}
              </button>
            </>
          ) : (
            <>
              {connected && (
                <>
                  <ActionBtn on={c.muted} onClick={() => run(phone.mute(c.id, !c.muted))} icon={c.muted ? <MicOff size={17} /> : <Mic size={17} />} label={c.muted ? t("Ativar mic.") : t("Mudo")} />
                  <ActionBtn on={c.held} onClick={() => run(phone.hold(c.id, !c.held))} icon={c.held ? <Play size={17} /> : <Pause size={17} />} label={c.held ? t("Retomar") : t("Espera")} />
                  <ActionBtn on={panel === "teclado"} onClick={() => setPanel(panel === "teclado" ? null : "teclado")} icon={<Grid3x3 size={17} />} label={t("Teclado")} />
                  <ActionBtn on={panel === "transferir"} onClick={() => setPanel(panel === "transferir" ? null : "transferir")} icon={<ArrowRightLeft size={17} />} label={t("Transferir")} />
                  {c.conference ? (
                    <ActionBtn onClick={() => run(phone.split(c.id))} icon={<Split size={17} />} label={t("Separar")} />
                  ) : (
                    confPartners.length > 0 && (
                      <ActionBtn
                        onClick={() => run(phone.conference([c.id, ...confPartners.map((o) => o.id)].slice(0, 3)))}
                        icon={<Merge size={17} />}
                        label={t("Conferência")}
                        title={t("Juntar com {v0}", { v0: confPartners.map(who).join(" e ") })}
                      />
                    )
                  )}
                </>
              )}
              <button type="button" className="call-btn call-btn--end" onClick={() => run(phone.hangup(c.id))} aria-label={t("Desligar")} title={t("Desligar")}>
                <PhoneOff size={19} aria-hidden />
              </button>
            </>
          )}
        </div>
      )}

      {consultCall && connected && (
        <div className="call__consult">
          <span>
            {t("Consulta com")} <b>{who(consultCall)}</b> — {consultCall.state === "connected" ? t("atendeu") : stateText(consultCall.state).toLowerCase()}
          </span>
          <button type="button" className="btn btn--primary" disabled={consultCall.state !== "connected"} onClick={() => run(phone.attended(c.id, consultCall.id))}>
            {t("Concluir transferência")}
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => {
              run(phone.hangup(consultCall.id));
              run(phone.hold(c.id, false));
            }}
          >
            {t("Cancelar consulta")}
          </button>
        </div>
      )}
      {props.consultOf && c.state !== "ended" && <p className="muted small">{t("Consulta para transferência — conclua no cartão da chamada original.")}</p>}

      {panel === "teclado" && connected && (
        <div className="call__dtmf">
          <span className="mono call__digits">{digits || t("Os tons enviados aparecem aqui (também pelo teclado do computador)")}</span>
          <div className="keypad keypad--sm">
            {KEYS.map(([k]) => (
              <button key={k} type="button" className="keypad__key" onClick={() => sendDigit(k)}>
                <span className="keypad__digit">{k}</span>
              </button>
            ))}
          </div>
        </div>
      )}
      {panel === "transferir" && connected && (
        <form
          className="call__transfer"
          onSubmit={(e) => {
            e.preventDefault();
            if (!target.trim()) return;
            run(phone.transfer(c.id, target)).then(() => setPanel(null));
          }}
        >
          <input
            className="input input--sm mono"
            value={target}
            onChange={(e) => setTarget(e.target.value)}
            placeholder={t("Ramal ou número de destino")}
            aria-label={t("Destino da transferência")}
            autoFocus
          />
          <button type="submit" className="btn" disabled={!target.trim()} title={t("Transfere na hora, sem falar com o destino")}>
            {t("Transferir agora")}
          </button>
          <button
            type="button"
            className="btn btn--primary"
            disabled={!target.trim()}
            title={t("Coloca esta chamada em espera e liga para o destino; depois você conclui")}
            onClick={() => {
              props.onConsult(target.trim());
              setPanel(null);
            }}
          >
            {t("Falar antes (assistida)")}
          </button>
          {props.others
            .filter((o) => o.state === "connected")
            .map((o) => (
              <button key={o.id} type="button" className="btn" onClick={() => run(phone.attended(c.id, o.id)).then(() => setPanel(null))}>
                {t("Ligar com")}{" "}{who(o)}
              </button>
            ))}
        </form>
      )}
    </article>
  );
}

function ActionBtn(props: { on?: boolean; onClick: () => void; icon: ReactNode; label: string; title?: string }) {
  return (
    <button type="button" className="act" aria-pressed={props.on ?? false} onClick={props.onClick} title={props.title ?? props.label}>
      <span className="act__icon" aria-hidden>
        {props.icon}
      </span>
      <span className="act__label">{props.label}</span>
    </button>
  );
}
