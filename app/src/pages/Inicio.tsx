import { useState } from "react";
import { Globe, Monitor, Play, Router, Server, type LucideIcon } from "lucide-react";
import { br, estimateMos, inApp, levelLabel, type Codec, type VoiceQuality } from "../lib/core";

const camadas: { nome: string; icon: LucideIcon }[] = [
  { nome: "Este computador", icon: Monitor },
  { nome: "Roteador / NAT", icon: Router },
  { nome: "Link / Operadora", icon: Globe },
  { nome: "Servidor SIP", icon: Server },
];

export function Inicio() {
  return (
    <div className="page">
      <section className="panel" aria-labelledby="t-diag">
        <div className="panel__head">
          <div>
            <h1 id="t-diag" className="display-37">Diagnóstico guiado</h1>
            <p className="muted">Escolha o servidor SIP ou PABX e diagnostique as quatro camadas da chamada.</p>
          </div>
          <div className="field">
            <label htmlFor="alvo">Servidor SIP / PABX</label>
            <input id="alvo" className="input mono" placeholder="pabx.cliente.com.br" />
          </div>
          <button type="button" className="btn btn--primary" disabled title="Chega na Fase 1">
            <Play size={15} aria-hidden /> Diagnosticar
          </button>
        </div>
        <ol className="path" aria-label="Caminho da chamada">
          {camadas.map(({ nome, icon: Icon }, i) => (
            <li key={nome} className="path__step">
              {i > 0 && <span className="path__wire" aria-hidden />}
              <span className="path__node">
                <Icon size={26} strokeWidth={1.7} aria-hidden />
              </span>
              <span className="path__name">{nome}</span>
              <span className="pill pill--no_data">Aguardando</span>
            </li>
          ))}
        </ol>
      </section>
      <MosCard />
    </div>
  );
}

/** Calculadora de MOS: primeiro recurso que passa pela ponte interface → motor em Rust. */
function MosCard() {
  const [rtt, setRtt] = useState(40);
  const [jitter, setJitter] = useState(5);
  const [perda, setPerda] = useState(0.5);
  const [codec, setCodec] = useState<Codec>("g711");
  const [q, setQ] = useState<VoiceQuality | null>(null);

  async function calcular() {
    setQ(await estimateMos(rtt, jitter, perda, codec));
  }

  return (
    <section className="split" aria-labelledby="t-mos">
      <div className="panel split__main">
        <h2 id="t-mos" className="display-23">Qualidade de voz estimada</h2>
        <p className="muted">E-model (ITU-T G.107) calculado pelo motor em Rust.</p>
        <div className="row">
          <NumberField id="rtt" label="Latência (ida e volta, ms)" value={rtt} onChange={setRtt} />
          <NumberField id="jit" label="Jitter (ms)" value={jitter} onChange={setJitter} />
          <NumberField id="loss" label="Perda (%)" value={perda} onChange={setPerda} step={0.1} />
          <div className="field">
            <label htmlFor="codec">Codec</label>
            <select id="codec" className="input" value={codec} onChange={(e) => setCodec(e.target.value as Codec)}>
              <option value="g711">G.711</option>
              <option value="g729">G.729</option>
            </select>
          </div>
          <button type="button" className="btn btn--primary" onClick={calcular} disabled={!inApp()}>
            Calcular
          </button>
        </div>
        {!inApp() && <p className="muted">Abra pelo aplicativo (pnpm tauri dev) para usar o motor.</p>}
      </div>
      <div className="panel split__side" aria-live="polite">
        {q ? (
          <>
            <span className={`pill pill--${q.finding.level}`}>{levelLabel[q.finding.level]}</span>
            <div className="metric">
              <span className="display-46">{br(q.mos)}</span>
              <span className="muted">MOS · {q.label} · R {br(q.r_factor)}</span>
            </div>
            <p className="strong">{q.finding.title}</p>
            <p className="muted">{q.finding.detail}</p>
            {q.finding.action && <p>{q.finding.action}</p>}
          </>
        ) : (
          <p className="muted">O resultado aparece aqui.</p>
        )}
      </div>
    </section>
  );
}

function NumberField(props: { id: string; label: string; value: number; onChange: (n: number) => void; step?: number }) {
  return (
    <div className="field">
      <label htmlFor={props.id}>{props.label}</label>
      <input
        id={props.id}
        className="input mono"
        type="number"
        min={0}
        step={props.step ?? 1}
        value={props.value}
        onChange={(e) => props.onChange(Number(e.target.value))}
      />
    </div>
  );
}
