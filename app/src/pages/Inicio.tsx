import { useState } from "react";
import { StatusRede } from "./inicio/StatusRede";
import { SaudeRede } from "./inicio/SaudeRede";
import { PlacasRede } from "./inicio/PlacasRede";
import { Scanner } from "./inicio/Scanner";
import { ToolDrawer, type Tool } from "../components/ToolDrawer";

export function Inicio() {
  const [tool, setTool] = useState<Tool | null>(null);
  return (
    <div className="page">
      <StatusRede />
      <SaudeRede />
      <PlacasRede />
      <Scanner onTool={setTool} />
      {tool && <ToolDrawer tool={tool} onClose={() => setTool(null)} />}
    </div>
  );
}
