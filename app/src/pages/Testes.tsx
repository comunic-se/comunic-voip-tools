import { useState } from "react";
import { Activity, AudioWaveform, Gauge, History, ShieldAlert, Waypoints } from "lucide-react";
import { Tabs } from "../components/ui";
import { PingMtr } from "./testes/PingMtr";
import { Estabilidade } from "./testes/Estabilidade";
import { Velocidade } from "./testes/Velocidade";
import { SipAlg } from "./testes/SipAlg";
import { Voz } from "./testes/Voz";
import { Historico } from "./testes/Historico";
import { t } from "../i18n";

type Tab = "ping" | "estabilidade" | "velocidade" | "voz" | "sipalg" | "historico";
const tabs: Tab[] = ["ping", "estabilidade", "velocidade", "voz", "sipalg", "historico"];
const KEY = "testes.aba";

function saved(): Tab {
  try {
    const v = localStorage.getItem(KEY) as Tab | null;
    return v && tabs.includes(v) ? v : "ping";
  } catch {
    return "ping";
  }
}

export function Testes() {
  const [tab, setTab] = useState<Tab>(saved);
  const change = (t: Tab) => {
    setTab(t);
    try {
      localStorage.setItem(KEY, t);
    } catch {
      /* sem armazenamento: só nesta sessão */
    }
  };
  return (
    <div className="page">
      <header className="page__head">
        <h1 className="display-37">{t("Testes")}</h1>
        <Tabs
          label={t("Testes")}
          value={tab}
          onChange={change}
          tabs={[
            { id: "ping", label: t("Ping e MTR"), icon: <Waypoints size={16} aria-hidden /> },
            { id: "estabilidade", label: t("Estabilidade"), icon: <Activity size={16} aria-hidden /> },
            { id: "velocidade", label: t("Velocidade"), icon: <Gauge size={16} aria-hidden /> },
            { id: "voz", label: t("Voz (RTP)"), icon: <AudioWaveform size={16} aria-hidden /> },
            { id: "sipalg", label: t("SIP ALG"), icon: <ShieldAlert size={16} aria-hidden /> },
            { id: "historico", label: t("Histórico"), icon: <History size={16} aria-hidden /> },
          ]}
        />
      </header>
      {/* As abas ficam montadas: os testes continuam rodando ao trocar de aba */}
      <div hidden={tab !== "ping"}><PingMtr /></div>
      <div hidden={tab !== "estabilidade"}><Estabilidade /></div>
      <div hidden={tab !== "velocidade"}><Velocidade /></div>
      <div hidden={tab !== "voz"}><Voz /></div>
      <div hidden={tab !== "sipalg"}><SipAlg /></div>
      <div hidden={tab !== "historico"}><Historico active={tab === "historico"} /></div>
    </div>
  );
}
