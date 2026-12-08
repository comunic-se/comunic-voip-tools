// Partes do discador que aparecem em qualquer tela: chamada recebida, chamada em andamento na
// barra de cima e avisos.
import { useEffect, useState } from "react";
import { Phone, PhoneCall, PhoneOff, X } from "lucide-react";
import { errorText } from "../lib/core";
import { dismissNotice, duration, notify, phone, usePhone, who } from "../lib/phone";
import { t } from "../i18n";

/** Abre o menu VoIP na aba Discador. */
export function openDialer() {
  try {
    localStorage.setItem("voip.aba", "discador");
  } catch {
    /* sem armazenamento */
  }
  window.dispatchEvent(new CustomEvent("comunic:navegar", { detail: "voip" }));
  window.dispatchEvent(new CustomEvent("comunic:voip-aba", { detail: "discador" }));
}

/** Chamada recebida (fora da tela do discador) e avisos. */
export function PhoneOverlay({ onDialer }: { onDialer: boolean }) {
  const st = usePhone();
  const incoming = st.calls.filter((c) => c.state === "incoming");
  return (
    <>
      {!onDialer && incoming.length > 0 && (
        <div className="incoming" role="alertdialog" aria-label={t("Chamada recebida")}>
          {incoming.map((c) => (
            <div key={c.id} className="incoming__item">
              <span className="incoming__ring" aria-hidden>
                <PhoneCall size={20} />
              </span>
              <div className="incoming__who">
                <span className="muted small">{t("Chamada para {account_label}", { account_label: c.account_label })}</span>
                <span className="display-23">{who(c)}</span>
                {c.name && <span className="mono small muted">{c.number}</span>}
              </div>
              <button
                type="button"
                className="call-btn call-btn--go"
                aria-label={t("Atender")}
                title={t("Atender")}
                onClick={() =>
                  phone
                    .answer(c.id)
                    .then(openDialer)
                    .catch((e) => notify("error", errorText(e)))
                }
              >
                <Phone size={20} aria-hidden />
              </button>
              <button type="button" className="call-btn call-btn--end" aria-label={t("Recusar")} title={t("Recusar")} onClick={() => phone.reject(c.id).catch((e) => notify("error", errorText(e)))}>
                <PhoneOff size={20} aria-hidden />
              </button>
            </div>
          ))}
        </div>
      )}
      {st.notices.length > 0 && (
        <div className="toasts" role="status" aria-live="polite">
          {st.notices.map((n) => (
            <div key={n.id} className={`toast toast--${n.level}`}>
              <span>{n.text}</span>
              <button type="button" className="icon-btn" onClick={() => dismissNotice(n.id)} aria-label={t("Fechar aviso")}>
                <X size={14} aria-hidden />
              </button>
            </div>
          ))}
        </div>
      )}
    </>
  );
}

/** Indicador de chamada em andamento na barra de cima. */
export function CallPill({ onDialer }: { onDialer: boolean }) {
  const st = usePhone();
  const live = st.calls.filter((c) => c.state === "connected" || c.state === "dialing" || c.state === "ringing" || c.state === "early");
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!live.length) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [live.length]);
  if (!live.length || onDialer) return null;
  const c = live.find((x) => x.state === "connected" && !x.held) ?? live[0];
  const elapsed = c.connected ? duration((now - c.connected) / 1000) : t("chamando");
  return (
    <button type="button" className="call-pill" onClick={openDialer} title={t("Abrir o discador")}>
      <PhoneCall size={15} aria-hidden />
      <span>{who(c)}</span>
      <span className="mono">{elapsed}</span>
      {live.length > 1 && <span className="badge badge--accent">+{live.length - 1}</span>}
    </button>
  );
}
