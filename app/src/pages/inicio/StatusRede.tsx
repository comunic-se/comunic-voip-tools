import { useCallback, useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { core, br, errorText, type AlgResult, type CgnatResult, type Finding, type InternetStatus, type Level, type LocalStatus } from "../../lib/core";
import { FindingList, Section, Tile } from "../../components/ui";

type Slot<T> = { loading: boolean; data?: T; error?: string };
const idle = { loading: true };

/** Status da Rede: IP interno e externo, roteador, gateway, link, internet, CGNAT e SIP ALG. */
export function StatusRede() {
  const [local, setLocal] = useState<Slot<LocalStatus>>(idle);
  const [pub, setPub] = useState<Slot<string | null>>(idle);
  const [net, setNet] = useState<Slot<InternetStatus>>(idle);
  const [cg, setCg] = useState<Slot<CgnatResult>>(idle);
  const [alg, setAlg] = useState<Slot<AlgResult>>(idle);

  const run = useCallback(() => {
    const track = <T,>(p: Promise<T>, set: (s: Slot<T>) => void) => {
      set({ loading: true });
      return p.then((data) => (set({ loading: false, data }), data)).catch((e) => (set({ loading: false, error: errorText(e) }), undefined));
    };
    track(core.localStatus(), setLocal);
    track(core.internetStatus(), setNet);
    track(core.sipAlgStatus(), setAlg);
    setCg({ loading: true });
    track(core.publicIp(), setPub).then((ip) => track(core.cgnatStatus(ip ?? null), setCg));
  }, []);

  useEffect(run, [run]);

  const busy = [local, pub, net, cg, alg].some((s) => s.loading);
  const l = local.data;
  const vendor = l?.router_vendor && !l.router_vendor.startsWith("MAC aleatório") ? l.router_vendor : null;
  const n = net.data;
  const netValue = !n ? undefined : !n.online ? "Sem acesso" : !n.dns_ok ? "Sem DNS" : !n.http_ok ? "Com bloqueio" : "Com acesso";
  const findings: Finding[] = [l?.finding, net.data?.finding, cg.data?.finding, alg.data?.finding].filter(
    (f): f is Finding => !!f && f.level !== "ok",
  );
  const fail = (s: Slot<unknown>) => (s.error ? { value: "Erro", sub: s.error, level: "warning" as Level } : {});

  return (
    <Section
      id="t-status"
      title="Status da Rede"
      subtitle="Como este computador chega até a internet e o servidor SIP."
      actions={
        <button type="button" className="btn" onClick={run} disabled={busy}>
          <RefreshCw size={15} className={busy ? "spin" : undefined} aria-hidden /> Atualizar
        </button>
      }
    >
      <div className="tiles tiles--4">
        <Tile label="IP interno" loading={local.loading} mono level={l?.internal_ip ? "ok" : "critical"}
          value={l?.internal_ip ? `${l.internal_ip}${l.prefix != null ? `/${l.prefix}` : ""}` : "Sem IP"}
          sub={l?.adapter ?? undefined} {...fail(local)} />
        <Tile label="IP externo" loading={pub.loading} mono level={pub.data ? "ok" : "warning"}
          value={pub.data ?? "Não descoberto"} sub={pub.data ? "Visto pela internet" : "STUN e HTTPS sem resposta"} {...fail(pub)} />
        <Tile label="Gateway" loading={local.loading} mono level={l?.gateway ? (l.gateway_ms != null ? "ok" : "warning") : "critical"}
          value={l?.gateway ?? "Sem gateway"} sub={l?.gateway_ms != null ? `responde em ${br(l.gateway_ms, 1)} ms` : l?.gateway ? "não responde a ping" : undefined} {...fail(local)} />
        <Tile label="Roteador" loading={local.loading} level={vendor || l?.router_title ? "ok" : "no_data"}
          value={l?.router_title ?? vendor ?? "Não identificado"}
          sub={[l?.router_title ? vendor : null, l?.router_mac].filter(Boolean).join(" · ") || undefined} {...fail(local)} />
        <Tile label="Link" loading={local.loading} level={l?.link ? "ok" : "no_data"} value={l?.link ?? "—"}
          sub={l?.dns.length ? `DNS ${l.dns.slice(0, 2).join(", ")}` : undefined} {...fail(local)} />
        <Tile label="Internet" loading={net.loading} level={net.data?.finding.level}
          value={netValue}
          sub={net.data?.dns_ms != null ? `DNS em ${br(net.data.dns_ms, 0)} ms` : net.data?.finding.title} {...fail(net)} />
        <Tile label="CGNAT" loading={cg.loading} level={cg.data?.finding.level} value={cg.data?.status}
          sub={cg.data?.finding.detail} {...fail(cg)} />
        <Tile label="SIP ALG" loading={alg.loading} level={alg.data?.finding.level} value={alg.data?.status}
          sub={alg.data ? `Testado com o ${alg.data.server}` : undefined} {...fail(alg)} />
      </div>
      {!busy && <FindingList findings={findings} />}
    </Section>
  );
}
