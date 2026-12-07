import { useState } from "react";
import { Search, Timer } from "lucide-react";
import { rede, br, errorText, type DnsCompare, type DnsRecord, type SipDns } from "../../lib/core";
import { FindingList, InlineForm, Section } from "../../components/ui";
import { t } from "../../i18n";

/** DNS: registros SIP do domínio e comparação de servidores. */
export function Dns() {
  return (
    <div className="page">
      <RegistrosSip />
      <Comparar />
    </div>
  );
}

function RegistrosSip() {
  const [domain, setDomain] = useState("");
  const [server, setServer] = useState("");
  const [res, setRes] = useState<SipDns | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function run() {
    setBusy(true);
    setErr(null);
    try {
      setRes(await rede.dnsSip(domain, server || null));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const srvRows = res?.srv.flatMap((s) =>
    s.records.map((r) => ({ s, r: r as Extract<DnsRecord, { type: "srv" }> })),
  );
  return (
    <Section id="t-dns-sip" title={t("Registros SIP do domínio")} subtitle={t("O que o telefone encontra ao procurar o servidor: NAPTR, SRV (UDP, TCP, TLS) e A.")}>
      <InlineForm onSubmit={run}>
        <label className="field grow-2">
          <span>{t("Domínio SIP")}</span>
          <input className="input mono" value={domain} onChange={(e) => setDomain(e.target.value)} placeholder="sip.operadora.com.br" />
        </label>
        <label className="field grow">
          <span>{t("Servidor DNS (opcional)")}</span>
          <input className="input mono" value={server} onChange={(e) => setServer(e.target.value)} placeholder={t("o do computador")} />
        </label>
        <button type="submit" className="btn btn--primary" disabled={busy || !domain.trim()}>
          <Search size={15} aria-hidden /> {busy ? t("Consultando…") : t("Consultar")}
        </button>
      </InlineForm>
      {err && <p className="error">{err}</p>}
      {res && (
        <>
          <FindingList findings={res.findings} />
          <dl className="kv kv--wide">
            <div className="kv__row"><dt>{t("Servidor usado")}</dt><dd className="mono">{res.server}</dd></div>
            <div className="kv__row"><dt>{t("Endereços (A)")}</dt><dd className="mono">{res.a.join(", ") || "—"}</dd></div>
            {res.cname && <div className="kv__row"><dt>{t("Apelido (CNAME)")}</dt><dd className="mono">{res.cname}</dd></div>}
            <div className="kv__row"><dt>NAPTR</dt><dd className="mono">{res.naptr.length ? res.naptr.map((n) => (n.type === "naptr" ? `${n.order} ${n.service} → ${n.replacement}` : "")).join(" · ") : t("nenhum")}</dd></div>
          </dl>
          {srvRows && srvRows.length > 0 ? (
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>{t("Transporte")}</th>
                    <th>{t("Registro")}</th>
                    <th className="num">{t("Prioridade")}</th>
                    <th className="num">{t("Peso")}</th>
                    <th className="num">{t("Porta")}</th>
                    <th>{t("Alvo")}</th>
                    <th>{t("IPs do alvo")}</th>
                  </tr>
                </thead>
                <tbody>
                  {srvRows.map(({ s, r }, i) => (
                    <tr key={i}>
                      <td>{s.transport}</td>
                      <td className="mono">{s.service}</td>
                      <td className="num">{r.priority}</td>
                      <td className="num">{r.weight}</td>
                      <td className="num mono">{r.port}</td>
                      <td className="mono">{r.target}</td>
                      <td className="mono">{s.targets.find(([t]) => t === r.target)?.[1].join(", ") || t("não resolve")}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="muted">{t("Nenhum registro SRV (_sip._udp, _sip._tcp, _sips._tcp).")}</p>
          )}
        </>
      )}
    </Section>
  );
}

function Comparar() {
  const [name, setName] = useState("");
  const [res, setRes] = useState<DnsCompare | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function run() {
    setBusy(true);
    setErr(null);
    try {
      setRes(await rede.dnsCompare(name));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const best = res ? Math.min(...res.servers.map((s) => s.rtt_ms ?? Infinity)) : Infinity;
  return (
    <Section id="t-dns-cmp" title={t("Comparar servidores DNS")} subtitle={t("O DNS do computador contra Cloudflare, Google, Quad9 e OpenDNS: tempo e resposta.")}>
      <InlineForm onSubmit={run}>
        <label className="field grow-2">
          <span>{t("Nome para consultar")}</span>
          <input className="input mono" value={name} onChange={(e) => setName(e.target.value)} placeholder="pabx.cliente.com.br" />
        </label>
        <button type="submit" className="btn btn--primary" disabled={busy || !name.trim()}>
          <Timer size={15} aria-hidden /> {busy ? t("Medindo…") : t("Comparar")}
        </button>
      </InlineForm>
      {err && <p className="error">{err}</p>}
      {res && (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>{t("Servidor")}</th>
                  <th>{t("Endereço")}</th>
                  <th className="num">{t("Tempo")}</th>
                  <th>{t("Resposta")}</th>
                  <th>{t("Status")}</th>
                </tr>
              </thead>
              <tbody>
                {res.servers.map((s) => (
                  <tr key={s.server} className={s.system ? "row--voip" : undefined}>
                    <td>{s.label}{s.system && <span className="badge badge--accent">{t("em uso")}</span>}</td>
                    <td className="mono">{s.server}</td>
                    <td className="num mono">
                      {s.rtt_ms != null ? `${br(s.rtt_ms, 0)} ms` : "—"}
                      {s.rtt_ms === best && <span className="badge badge--accent">{t("mais rápido")}</span>}
                    </td>
                    <td className="mono">{s.answer.join(", ") || "—"}</td>
                    <td>{s.status}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <FindingList findings={res.findings} />
        </>
      )}
    </Section>
  );
}
