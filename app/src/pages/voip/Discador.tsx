import { Check, Circle, Loader2 } from "lucide-react";
import { Section } from "../../components/ui";

const etapas: { titulo: string; itens: string; estado: "feito" | "agora" | "depois" }[] = [
  { titulo: "Base SIP", itens: "UDP, TCP e TLS · autenticação digest · registro, qualify e NAT", estado: "feito" },
  { titulo: "Chamadas", itens: "Registrar ramais · ligar e atender · microfone e fone · G.711 · DTMF · mudo e espera · qualidade ao vivo (jitter, perda, MOS do RTP)", estado: "agora" },
  { titulo: "Recursos de PABX", itens: "Transferência cega e assistida · conferência a 3 · vários ramais · histórico e contatos", estado: "depois" },
  { titulo: "Segurança e codecs", itens: "TLS + SRTP · G.722 · Opus", estado: "depois" },
  { titulo: "Teste de mídia", itens: "RTP de ida e volta com o Servidor Comunic · faixa de portas de mídia", estado: "depois" },
];

/** Discador (softphone): em construção por etapas. */
export function Discador() {
  return (
    <Section id="v-disc" title="Discador" subtitle="Softphone completo para testar e atender pelo próprio computador. Está sendo construído em etapas; a base SIP já é a mesma do teste de registro.">
      <ol className="roadmap">
        {etapas.map((e) => (
          <li key={e.titulo} className={`roadmap__step roadmap__step--${e.estado}`}>
            <span className="roadmap__icon" aria-hidden>
              {e.estado === "feito" ? <Check size={15} /> : e.estado === "agora" ? <Loader2 size={15} /> : <Circle size={10} />}
            </span>
            <div>
              <p className="strong">
                {e.titulo} <span className="muted small">{e.estado === "feito" ? "pronto" : e.estado === "agora" ? "próxima entrega" : "planejado"}</span>
              </p>
              <p className="muted">{e.itens}</p>
            </div>
          </li>
        ))}
      </ol>
    </Section>
  );
}
