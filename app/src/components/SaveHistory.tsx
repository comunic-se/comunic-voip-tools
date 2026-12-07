// Botão "Salvar no histórico": abre um campo para dar nome ao resultado (ex.: "Antes de trocar o roteador").
import { useEffect, useRef, useState } from "react";
import { Check, History, X } from "lucide-react";
import { historico, errorText, type HistoryKind, type Metric } from "../lib/core";
import { t } from "../i18n";

export function SaveHistory(props: { kind: HistoryKind; title: string; metrics: () => Metric[]; data: () => unknown; disabled?: boolean }) {
  const [open, setOpen] = useState(false);
  const [label, setLabel] = useState("");
  const [state, setState] = useState<"idle" | "saving" | "saved">("idle");
  const [err, setErr] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) input.current?.focus();
  }, [open]);
  // Novo resultado → pode salvar de novo
  useEffect(() => setState("idle"), [props.title]);

  async function save() {
    setState("saving");
    setErr(null);
    try {
      await historico.save({ kind: props.kind, title: props.title, label, metrics: props.metrics(), data: props.data() });
      setState("saved");
      // testes ao vivo podem ser salvos de novo depois
      setTimeout(() => setState((s) => (s === "saved" ? "idle" : s)), 2500);
      setOpen(false);
      setLabel("");
    } catch (e) {
      setErr(errorText(e));
      setState("idle");
    }
  }

  if (!open) {
    return (
      <span className="save-history">
        <button type="button" className="btn btn--sm" disabled={props.disabled || state === "saved"} onClick={() => setOpen(true)}>
          {state === "saved" ? <Check size={14} aria-hidden /> : <History size={14} aria-hidden />}
          {state === "saved" ? t("Salvo no histórico") : t("Salvar no histórico")}
        </button>
        {err && <span className="error small">{err}</span>}
      </span>
    );
  }
  return (
    <form
      className="save-history save-history--open"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <input
        ref={input}
        className="input input--sm"
        value={label}
        maxLength={120}
        onChange={(e) => setLabel(e.target.value)}
        onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
        placeholder={t("Nome (ex.: antes de trocar o roteador)")}
        aria-label={t("Nome do resultado")}
      />
      <button type="submit" className="btn btn--sm btn--primary" disabled={state === "saving"}>
        {t("Salvar")}
      </button>
      <button type="button" className="icon-btn" onClick={() => setOpen(false)} aria-label={t("Cancelar")}>
        <X size={15} aria-hidden />
      </button>
    </form>
  );
}
