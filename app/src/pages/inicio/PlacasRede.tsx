import { useEffect, useState } from "react";
import { Cable, EthernetPort, Monitor, RefreshCw, Shield, Wifi } from "lucide-react";
import { core, bytes, errorText, type Adapter, type Finding } from "../../lib/core";
import { FindingList, Pill, Section } from "../../components/ui";

const icon = (k: Adapter["kind"]) =>
  k === "wifi" ? Wifi : k === "ethernet" ? EthernetPort : k === "vpn" ? Shield : k === "virtual" ? Monitor : Cable;

/** Placas de rede instaladas, com tudo o que importa para VoIP. */
export function PlacasRede() {
  const [data, setData] = useState<{ adapters: Adapter[]; warnings: Finding[] } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [all, setAll] = useState(false);

  const load = () => {
    setLoading(true);
    core
      .listAdapters()
      .then((d) => (setData(d), setErr(null)))
      .catch((e) => setErr(errorText(e)))
      .finally(() => setLoading(false));
  };
  useEffect(load, []);

  const list = (data?.adapters ?? []).filter((a) => all || (a.up && a.kind !== "loopback" && a.kind !== "virtual"));
  const hidden = (data?.adapters.length ?? 0) - list.length;
  return (
    <Section
      id="t-placas"
      title="Placas de rede"
      subtitle="Adaptadores instalados, endereços e características."
      actions={
        <>
          <label className="check">
            <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} />
            Mostrar virtuais e desconectadas{hidden > 0 && !all ? ` (${hidden})` : ""}
          </label>
          <button type="button" className="btn" onClick={load} disabled={loading}>
            <RefreshCw size={15} className={loading ? "spin" : undefined} aria-hidden /> Atualizar
          </button>
        </>
      }
    >
      {err && <p className="error">{err}</p>}
      {data && <FindingList findings={data.warnings.filter((w) => w.level !== "ok")} />}
      <div className="cards">
        {list.map((a) => {
          const Icon = icon(a.kind);
          const rows: [string, string | null | undefined, boolean?][] = [
            ["MAC", a.mac, true],
            ["Fabricante", a.vendor],
            ["IPv4", a.ipv4.join(", "), true],
            ["Gateway", a.gateway ? `${a.gateway}${a.gateway_mac ? ` · ${a.gateway_mac}` : ""}` : null, true],
            ["DNS", a.dns.join(", "), true],
            ["Velocidade", a.speed_mbps ? (a.speed_mbps >= 1000 ? `${a.speed_mbps / 1000} Gbps` : `${a.speed_mbps} Mbps`) : null],
            ["MTU", a.mtu?.toString()],
            ["Wi-Fi", a.wifi ? [a.wifi.ssid, a.wifi.signal_pct != null ? `sinal ${a.wifi.signal_pct}%` : null, a.wifi.channel ? `canal ${a.wifi.channel}` : null, a.wifi.rate].filter(Boolean).join(" · ") : null],
            ["Tráfego", a.rx_bytes != null ? `↓ ${bytes(a.rx_bytes)} · ↑ ${bytes(a.tx_bytes)}` : null],
            ["IPv6", a.ipv6.join(", "), true],
            ["Descrição", a.description],
          ];
          return (
            <article key={a.id} className={`card${a.is_default ? " card--accent" : ""}`}>
              <header className="card__head">
                <span className="card__icon"><Icon size={20} strokeWidth={1.7} aria-hidden /></span>
                <div className="card__titles">
                  <h3 className="strong">{a.name}</h3>
                  <span className="muted">{a.kind_label}</span>
                </div>
                <div className="card__badges">
                  {a.is_default && <span className="badge badge--accent">Rota padrão</span>}
                  <Pill level={a.up ? "ok" : "no_data"}>{a.up ? "Conectada" : "Desconectada"}</Pill>
                </div>
              </header>
              <dl className="kv">
                {rows.filter(([, v]) => v).map(([k, v, mono]) => (
                  <div key={k} className="kv__row">
                    <dt>{k}</dt>
                    <dd className={mono ? "mono" : undefined}>{v}</dd>
                  </div>
                ))}
              </dl>
            </article>
          );
        })}
      </div>
    </Section>
  );
}
