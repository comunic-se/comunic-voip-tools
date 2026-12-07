import { useEffect, useState } from "react";
import { Navigation, Ruler, RefreshCw } from "lucide-react";
import { rede, errorText, type MtuResult, type PathInfo, type Route } from "../../lib/core";
import { FindingList, InlineForm, Section, Tile } from "../../components/ui";
import { t } from "../../i18n";

/** Rotas: por onde o tráfego sai para um destino, MTU do caminho e a tabela de rotas. */
export function Rotas() {
  const [target, setTarget] = useState("");
  const [path, setPath] = useState<PathInfo | null>(null);
  const [mtu, setMtu] = useState<MtuResult | null>(null);
  const [busy, setBusy] = useState<"rota" | "mtu" | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [table, setTable] = useState<Route[] | null>(null);
  const [tErr, setTErr] = useState<string | null>(null);

  const loadTable = () => rede.routes().then(setTable).catch((e) => setTErr(errorText(e)));
  useEffect(() => void loadTable(), []);

  async function run(kind: "rota" | "mtu") {
    if (!target.trim()) return setErr(t("Informe o destino (IP ou nome)."));
    setBusy(kind);
    setErr(null);
    try {
      setPath(await rede.routeTo(target));
      if (kind === "mtu") setMtu(await rede.mtu(target));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <div className="page">
      <Section id="t-rota" title={t("Por onde sai")} subtitle={t("Placa, IP local e gateway que o sistema usa para chegar a um destino — e o MTU do caminho.")}>
        <InlineForm onSubmit={() => run("rota")}>
          <label className="field grow-2">
            <span>{t("Destino")}</span>
            <input className="input mono" value={target} onChange={(e) => setTarget(e.target.value)} placeholder={t("IP ou nome do PABX / provedor SIP")} />
          </label>
          <button type="submit" className="btn" disabled={!!busy}>
            <Navigation size={15} aria-hidden /> {busy === "rota" ? t("Verificando…") : t("Ver rota")}
          </button>
          <button type="button" className="btn btn--primary" disabled={!!busy} onClick={() => run("mtu")}>
            <Ruler size={15} aria-hidden /> {busy === "mtu" ? t("Medindo MTU…") : t("Medir MTU")}
          </button>
        </InlineForm>
        {err && <p className="error">{err}</p>}
        {path && (
          <div className="tiles tiles--4">
            <Tile label={t("Destino")} mono value={path.ip} sub={path.target !== path.ip ? path.target : undefined} level="ok" />
            <Tile label={t("Sai pela placa")} value={path.adapter ?? "—"} sub={path.local_ip ? t("IP local {local_ip}", { local_ip: path.local_ip }) : undefined} level={path.adapter ? "ok" : "warning"} />
            <Tile label={t("Gateway")} mono value={path.on_link ? t("Rede local") : path.gateway ?? "—"} sub={path.route ? t("rota {destination}", { destination: path.route.destination }) : undefined} level="ok" />
            {mtu ? (
              <Tile label={t("MTU do caminho")} value={mtu.path_mtu ?? "—"} sub={mtu.interface_mtu ? t("placa {mtu}", { mtu: mtu.interface_mtu }) : undefined} level={mtu.finding.level} />
            ) : (
              <Tile label={t("MTU do caminho")} value="—" sub={t("clique em Medir MTU")} />
            )}
          </div>
        )}
        {mtu && <FindingList findings={[mtu.finding]} />}
      </Section>
      <Section
        id="t-rotas"
        title={t("Tabela de rotas")}
        subtitle={t("Rotas IPv4 do sistema; a padrão em destaque.")}
        actions={
          <button type="button" className="btn" onClick={loadTable}>
            <RefreshCw size={15} aria-hidden />{" "}{t("Atualizar")}
          </button>
        }
      >
        {tErr && <p className="error">{tErr}</p>}
        {table && (
          <div className="table-wrap">
            <table className="table table--dense">
              <thead>
                <tr>
                  <th>{t("Destino")}</th>
                  <th>{t("Gateway")}</th>
                  <th>{t("Placa")}</th>
                  <th className="num">{t("Métrica")}</th>
                </tr>
              </thead>
              <tbody>
                {table.map((r, i) => (
                  <tr key={i} className={r.is_default ? "row--voip" : undefined}>
                    <td className="mono">{r.destination}{r.is_default && <span className="badge badge--accent">{t("padrão")}</span>}</td>
                    <td className="mono">{r.gateway ?? t("rede direta")}</td>
                    <td>{r.interface}</td>
                    <td className="num mono">{r.metric}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Section>
    </div>
  );
}
