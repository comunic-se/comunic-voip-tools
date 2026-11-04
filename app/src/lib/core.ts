// Ponte com o motor em Rust (comandos Tauri). Fora do app (navegador em `pnpm dev`)
// as chamadas falham com uma mensagem clara, e a interface continua navegável.
import { Channel, invoke } from "@tauri-apps/api/core";

export type Level = "no_data" | "ok" | "warning" | "critical";
export type Codec = "g711" | "g722" | "g729" | "opus";

export interface Finding {
  level: Level;
  title: string;
  detail: string;
  action: string | null;
}

export interface VoiceQuality {
  codec: Codec;
  r_factor: number;
  mos: number;
  label: string;
  finding: Finding;
}

export interface LocalStatus {
  adapter: string | null;
  link_kind: string | null;
  link: string | null;
  internal_ip: string | null;
  prefix: number | null;
  gateway: string | null;
  gateway_ms: number | null;
  router_mac: string | null;
  router_vendor: string | null;
  router_title: string | null;
  dns: string[];
  finding: Finding;
}

export interface InternetStatus {
  online: boolean;
  dns_ok: boolean;
  dns_ms: number | null;
  tcp_ok: boolean;
  http_ok: boolean;
  finding: Finding;
}

export interface CgnatResult {
  cgnat: boolean | null;
  status: string;
  public_ip: string | null;
  evidence: string[];
  finding: Finding;
}

export interface AlgResult {
  server: string;
  alg_detected: boolean | null;
  status: string;
  tests: { transport: string; port: number; ok: boolean; rtt_ms: number | null; modified: boolean; diff: string[]; error: string | null }[];
  finding: Finding;
}

export interface WifiInfo {
  ssid: string | null;
  signal_pct: number | null;
  channel: string | null;
  rate: string | null;
  radio: string | null;
}

export interface Adapter {
  id: string;
  name: string;
  description: string | null;
  kind: "ethernet" | "wifi" | "vpn" | "virtual" | "loopback" | "other";
  kind_label: string;
  up: boolean;
  is_default: boolean;
  mac: string | null;
  vendor: string | null;
  ipv4: string[];
  ipv6: string[];
  gateway: string | null;
  gateway_mac: string | null;
  dns: string[];
  mtu: number | null;
  speed_mbps: number | null;
  rx_bytes: number | null;
  tx_bytes: number | null;
  wifi: WifiInfo | null;
}

export interface SpeedEvent {
  phase: "latency" | "download" | "upload";
  done?: number;
  total?: number;
  mbps?: number;
  progress?: number;
}

export type HealthEvent =
  | { step: "ping"; target: string; done: number; total: number }
  | ({ step: "speed" } & SpeedEvent);

export interface CodecCapacity {
  codec: Codec;
  label: string;
  kbps: number;
  calls: number | null;
  mos: number | null;
  mos_label: string | null;
}

export interface LinkSample {
  target: string;
  latency_ms: number | null;
  jitter_ms: number;
  loss_pct: number;
}

export interface HealthResult {
  internet: LinkSample;
  gateway: LinkSample | null;
  download_mbps: number | null;
  upload_mbps: number | null;
  speed_server: string | null;
  jitter_buffer_ms: number;
  codecs: CodecCapacity[];
  findings: Finding[];
  errors: string[];
}

export interface ScanHost {
  ip: string;
  mac: string | null;
  vendor: string | null;
  hostname: string | null;
  kind: string;
  voip: boolean;
  is_self: boolean;
  is_gateway: boolean;
  sip_agent: string | null;
  web_title: string | null;
  web_url: string | null;
  ports: { port: number; service: string }[];
  rtt_ms: number | null;
}

export type ScanEvent =
  | { event: "started"; range: string; total: number }
  | { event: "progress"; phase: string; done: number; total: number }
  | ({ event: "host" } & ScanHost)
  | { event: "finished"; found: number; seconds: number }
  | { event: "failed"; message: string };

export interface PingUpdate {
  seq: number;
  rtt_ms: number | null;
  sent: number;
  received: number;
  loss_pct: number;
  last_ms: number | null;
  best_ms: number | null;
  avg_ms: number | null;
  worst_ms: number | null;
  jitter_ms: number;
  mos: number | null;
  mos_label: string | null;
}

export interface MtrHop {
  ttl: number;
  addr: string | null;
  host: string | null;
  sent: number;
  received: number;
  loss_pct: number;
  last_ms: number | null;
  best_ms: number | null;
  avg_ms: number | null;
  worst_ms: number | null;
  jitter_ms: number;
}

export interface MtrSnapshot {
  target: string;
  round: number;
  reached: boolean;
  hops: MtrHop[];
  findings: Finding[];
}

export const inApp = () => "__TAURI_INTERNALS__" in window;

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inApp()) return Promise.reject(new Error("Abra pelo aplicativo para rodar os testes."));
  return invoke<T>(cmd, args);
}

function channel<T>(on: (e: T) => void): Channel<T> {
  const ch = new Channel<T>();
  ch.onmessage = on;
  return ch;
}

let jobSeq = 0;
export const newJob = (prefix: string) => `${prefix}-${Date.now()}-${++jobSeq}`;

export const core = {
  engineVersion: () => (inApp() ? invoke<string>("engine_version") : Promise.resolve(null)),
  estimateMos: (rttMs: number, jitterMs: number, lossPct: number, codec: Codec) =>
    call<VoiceQuality>("estimate_mos", { rttMs, jitterMs, lossPct, codec }),
  localStatus: () => call<LocalStatus>("local_status"),
  publicIp: () => call<string | null>("public_ip"),
  internetStatus: () => call<InternetStatus>("internet_status"),
  cgnatStatus: (publicIp: string | null) => call<CgnatResult>("cgnat_status", { publicIp }),
  sipAlgStatus: () => call<AlgResult>("sip_alg_status"),
  listAdapters: () => call<{ adapters: Adapter[]; warnings: Finding[] }>("list_adapters"),
  runHealth: (job: string, on: (e: HealthEvent) => void) =>
    call<HealthResult>("run_health", { job, onEvent: channel(on) }),
  scanDefaultRange: () => call<string | null>("scan_default_range"),
  startScan: (range: string, job: string, on: (e: ScanEvent) => void) =>
    call<void>("start_scan", { range, job, onEvent: channel(on) }),
  startPing: (targetHost: string, job: string, on: (e: PingUpdate) => void) =>
    call<void>("start_ping", { targetHost, job, onEvent: channel(on) }),
  startMtr: (targetHost: string, job: string, on: (e: MtrSnapshot) => void) =>
    call<void>("start_mtr", { targetHost, job, onEvent: channel(on) }),
  cancelJob: (job: string) => (inApp() ? invoke<void>("cancel_job", { job }) : Promise.resolve()),
  openWeb: (url: string) => call<void>("open_web", { url }),
};

export const levelLabel: Record<Level, string> = {
  no_data: "Sem dados",
  ok: "OK",
  warning: "Atenção",
  critical: "Crítico",
};

export const levelRank: Record<Level, number> = { no_data: 0, ok: 1, warning: 2, critical: 3 };

/** Número no formato brasileiro: 3,9 */
export const br = (n: number | null | undefined, digits = 1) =>
  n == null || Number.isNaN(n)
    ? "—"
    : n.toLocaleString("pt-BR", { minimumFractionDigits: digits, maximumFractionDigits: digits });

export const bytes = (n: number | null) => {
  if (n == null) return "—";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${br(v, i ? 1 : 0)} ${u[i]}`;
};

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Ordena IPs v4 numericamente. */
export const ipKey = (ip: string) => ip.split(".").reduce((a, o) => a * 256 + Number(o), 0);
