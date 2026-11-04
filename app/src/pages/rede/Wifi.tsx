import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { rede, errorText, type ChannelLoad, type WifiSurvey } from "../../lib/core";
import { FindingList, Section, Tile } from "../../components/ui";

/** Wi-Fi: redes próximas, ocupação de canais e o canal recomendado. Carrega ao abrir a aba. */
export function WifiTab({ active }: { active: boolean }) {
  const [data, setData] = useState<WifiSurvey | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = () => {
    setBusy(true);
    rede
      .wifi()
      .then((d) => (setData(d), setErr(null)))
      .catch((e) => setErr(errorText(e)))
      .finally(() => setBusy(false));
  };
  useEffect(() => {
    if (active && !data && !busy) load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  const cur = data?.networks.find((n) => n.connected);
  return (
    <div className="page">
      <Section
        id="t-wifi"
        title="Wi-Fi"
        subtitle="Redes próximas e disputa por canal. Voz em Wi-Fi sofre com canal congestionado e sinal fraco."
        actions={
          <button type="button" className="btn" onClick={load} disabled={busy}>
            <RefreshCw size={15} className={busy ? "spin" : undefined} aria-hidden /> {busy ? "Procurando…" : "Atualizar"}
          </button>
        }
      >
        {err && <p className="error">{err}</p>}
        {data && (
          <>
            <div className="tiles tiles--4">
              <Tile label="Conectado em" value={cur?.ssid ?? "—"} sub={cur ? `${cur.band} · canal ${cur.channel}` : data.has_adapter ? "sem conexão Wi-Fi" : "sem placa Wi-Fi"} level={cur ? "ok" : "no_data"} />
              <Tile label="Sinal" value={cur ? `${cur.signal_pct}%` : "—"} level={!cur ? "no_data" : cur.signal_pct >= 60 ? "ok" : cur.signal_pct >= 40 ? "warning" : "critical"} sub={cur?.radio ?? undefined} />
              <Tile label="Melhor canal 2,4 GHz" value={data.best_24 ?? "—"} sub={data.best_24 ? "entre 1, 6 e 11" : "sem redes de 2,4 GHz lidas"} level={data.best_24 ? "ok" : "no_data"} />
              <Tile label="Melhor canal 5 GHz" value={data.best_5 ?? "—"} sub={data.best_5 ? "sem DFS (36–48, 149–161)" : "sem redes de 5 GHz lidas"} level={data.best_5 ? "ok" : "no_data"} />
            </div>
            <FindingList findings={data.findings} />
            {data.networks.length > 0 && (
              <div className="channels">
                <ChannelChart title="2,4 GHz" loads={data.channels_24} best={data.best_24} current={cur?.band === "2,4 GHz" ? cur.channel : null} />
                <ChannelChart title="5 GHz" loads={data.channels_5} best={data.best_5} current={cur?.band === "5 GHz" ? cur.channel : null} />
              </div>
            )}
          </>
        )}
      </Section>
      {data && data.networks.length > 0 && (
        <Section id="t-wifi-redes" title={`Redes próximas (${data.networks.length})`}>
          <div className="table-wrap">
            <table className="table table--dense">
              <thead>
                <tr>
                  <th>Rede</th>
                  <th>BSSID</th>
                  <th>Sinal</th>
                  <th className="num">Canal</th>
                  <th>Banda</th>
                  <th>Segurança</th>
                </tr>
              </thead>
              <tbody>
                {data.networks.map((n, i) => (
                  <tr key={`${n.bssid}-${i}`} className={n.connected ? "row--voip" : undefined}>
                    <td>{n.ssid}{n.connected && <span className="badge badge--accent">conectado</span>}</td>
                    <td className="mono">{n.bssid ?? "—"}</td>
                    <td>
                      <span className="signal" aria-label={`${n.signal_pct}%`}>
                        <span className="signal__bar" style={{ width: `${n.signal_pct}%` }} />
                      </span>
                      <span className="mono small"> {n.signal_pct}%</span>
                    </td>
                    <td className="num mono">{n.channel}</td>
                    <td>{n.band}</td>
                    <td>{n.security ?? "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Section>
      )}
    </div>
  );
}

function ChannelChart({ title, loads, best, current }: { title: string; loads: ChannelLoad[]; best: number | null; current: number | null }) {
  const max = Math.max(1, ...loads.map((l) => l.load));
  return (
    <figure className="channel-chart">
      <figcaption className="small muted">Ocupação dos canais · {title}</figcaption>
      <div className="channel-chart__bars">
        {loads.map((l) => (
          <div key={l.channel} className="channel-chart__col" title={`Canal ${l.channel}: ${l.networks} rede(s)`}>
            <div
              className={`channel-chart__bar${l.channel === current ? " is-current" : ""}${l.channel === best ? " is-best" : ""}`}
              style={{ height: `${Math.max(3, (l.load / max) * 100)}%` }}
            />
            <span className="channel-chart__label mono">{l.channel}</span>
          </div>
        ))}
      </div>
      <div className="channel-chart__legend small muted">
        <span><i className="dot dot--current" /> canal atual</span>
        <span><i className="dot dot--best" /> recomendado</span>
      </div>
    </figure>
  );
}
