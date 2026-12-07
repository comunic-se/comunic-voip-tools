import { useEffect, useState } from "react";
import { Activity, KeyRound, Phone, Timer } from "lucide-react";
import { Tabs } from "../components/ui";
import { Discador } from "./voip/Discador";
import { Registro } from "./voip/Registro";
import { Qualify } from "./voip/Qualify";
import { SessaoUdp } from "./voip/SessaoUdp";
import { t } from "../i18n";

type Tab = "discador" | "registro" | "qualify" | "nat";
const tabs: Tab[] = ["discador", "registro", "qualify", "nat"];
const KEY = "voip.aba";

function saved(): Tab {
  try {
    const v = localStorage.getItem(KEY) as Tab | null;
    return v && tabs.includes(v) ? v : "registro";
  } catch {
    return "registro";
  }
}

export function Voip() {
  const [tab, setTab] = useState<Tab>(saved);
  const change = (t: Tab) => {
    setTab(t);
    try {
      localStorage.setItem(KEY, t);
    } catch {
      /* sem armazenamento: só nesta sessão */
    }
    window.dispatchEvent(new CustomEvent("comunic:voip-aba", { detail: t }));
  };
  // avisa o app qual aba está aberta (para não repetir a chamada recebida em cima do discador)
  useEffect(() => {
    window.dispatchEvent(new CustomEvent("comunic:voip-aba", { detail: tab }));
  }, [tab]);
  useEffect(() => {
    const go = (e: Event) => {
      const t = (e as CustomEvent<Tab>).detail;
      if (tabs.includes(t)) setTab(t);
    };
    window.addEventListener("comunic:voip-aba", go);
    return () => window.removeEventListener("comunic:voip-aba", go);
  }, []);
  return (
    <div className="page">
      <header className="page__head">
        <h1 className="display-37">VoIP</h1>
        <Tabs
          label="VoIP"
          value={tab}
          onChange={change}
          tabs={[
            { id: "discador", label: t("Discador"), icon: <Phone size={16} aria-hidden /> },
            { id: "registro", label: t("Registro"), icon: <KeyRound size={16} aria-hidden /> },
            { id: "qualify", label: t("Qualify"), icon: <Activity size={16} aria-hidden /> },
            { id: "nat", label: t("NAT e sessão UDP"), icon: <Timer size={16} aria-hidden /> },
          ]}
        />
      </header>
      <div hidden={tab !== "discador"}><Discador /></div>
      <div hidden={tab !== "registro"}><Registro /></div>
      <div hidden={tab !== "qualify"}><Qualify /></div>
      <div hidden={tab !== "nat"}><SessaoUdp /></div>
    </div>
  );
}
