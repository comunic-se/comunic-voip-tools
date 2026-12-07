// Endereço do PABX e porta SIP em campos separados, gravados juntos como "host:porta" (ou só
// "host": porta padrão do transporte ou SRV do DNS).
import type { SipTransport } from "../lib/core";
import { t } from "../i18n";

export function splitServer(s: string): [string, string] {
  const v = s.trim().replace(/^sips?:/, "");
  const m = v.match(/^([^:/;]+):(\d{1,5})$/);
  return m ? [m[1], m[2]] : [v, ""];
}

export function joinServer(host: string, port: string): string {
  const h = host.trim();
  const p = port.trim();
  return p ? `${h}:${p}` : h;
}

/** Dois campos (PABX + porta) para um valor "host:porta". */
export function ServerPort(props: {
  value: string;
  transport: SipTransport;
  onChange: (server: string) => void;
  hostLabel?: string;
  hostPlaceholder?: string;
}) {
  const [host, port] = splitServer(props.value);
  return (
    <>
      <label className="field form-grid__wide">
        <span>{props.hostLabel ?? t("PABX ou servidor SIP")}</span>
        <input
          className="input mono"
          value={host}
          onChange={(e) => {
            // colou "host:porta" no campo do endereço: separa
            const [h, p] = splitServer(e.target.value);
            props.onChange(joinServer(h, p || port));
          }}
          placeholder={props.hostPlaceholder ?? t("pabx.cliente.com.br ou 200.0.0.10")}
          autoComplete="off"
        />
      </label>
      <label className="field">
        <span>{t("Porta SIP")}</span>
        <input
          className="input mono"
          type="number"
          min={1}
          max={65535}
          value={port}
          onChange={(e) => props.onChange(joinServer(host, e.target.value.replace(/\D/g, "").slice(0, 5)))}
          placeholder={t("{v0} (padrão)", { v0: props.transport === "tls" ? 5061 : 5060 })}
        />
      </label>
    </>
  );
}
