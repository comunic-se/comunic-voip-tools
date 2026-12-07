// Ponte com o motor em Rust (comandos Tauri). Fora do app (navegador em `pnpm dev`)
// as chamadas falham com uma mensagem clara, e a interface continua navegável.
import { Channel, invoke } from "@tauri-apps/api/core";
import { invokeLogged } from "./log";
import { t, N_, locale } from "../i18n";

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
  tests: {
    transport: string;
    port: number;
    ok: boolean;
    rtt_ms: number | null;
    modified: boolean;
    sdp_modified: boolean;
    diff: string[];
    error: string | null;
    seen_from: string | null;
  }[];
  local: string | null;
  public: string | null;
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
  /** Latência medida com o link cheio (bufferbloat). */
  loaded_ms?: number | null;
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
  if (!inApp()) return Promise.reject(new Error(t("Abra pelo aplicativo para rodar os testes.")));
  return invokeLogged<T>(cmd, args);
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
  /** Idioma gravado no app (escolhido no instalador ou na barra superior); null = ainda não escolhido. */
  appLanguage: () => (inApp() ? invoke<string | null>("app_language") : Promise.resolve(null)),
  /** Troca o idioma do motor, da bandeja e das notificações (e grava a escolha). */
  setAppLanguage: (lang: string) => (inApp() ? invoke<string>("app_set_language", { lang }) : Promise.resolve(lang)),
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
  no_data: N_("Sem dados"),
  ok: N_("OK"),
  warning: N_("Atenção"),
  critical: N_("Crítico"),
};
/** Nome do nível no idioma atual. */
export const levelText = (l: Level) => t(levelLabel[l]);

export const levelRank: Record<Level, number> = { no_data: 0, ok: 1, warning: 2, critical: 3 };

/** Número no formato do idioma: 3,9 (pt-BR) · 3.9 (en, zh) */
export const br = (n: number | null | undefined, digits = 1) =>
  n == null || Number.isNaN(n)
    ? "—"
    : n.toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits });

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

// ───────────────────────────────────────── menu Rede

export type Proto = "tcp" | "udp" | "tls";
export interface CertInfo {
  subject: string | null;
  issuer: string | null;
  expires: string | null;
  days_left: number | null;
  trusted: boolean;
}
export interface PortResult {
  port: number;
  proto: Proto;
  state: "open" | "closed" | "filtered";
  level: Level;
  state_label: string;
  detail: string | null;
  rtt_ms: number | null;
  cert: CertInfo | null;
}
export type PortEvent =
  | { event: "started"; host: string; ip: string; total: number }
  | ({ event: "result" } & PortResult)
  | { event: "finished"; open: number; total: number; seconds: number }
  | { event: "failed"; message: string };

export interface Connection {
  proto: "TCP" | "UDP";
  local: string;
  local_port: number;
  remote: string | null;
  remote_port: number | null;
  state: string | null;
  pid: number | null;
  process: string | null;
  voip: boolean;
}

export type DnsRecord =
  | { type: "a"; name: string; ttl: number; ip: string }
  | { type: "aaaa"; name: string; ttl: number; ip: string }
  | { type: "cname"; name: string; ttl: number; target: string }
  | { type: "srv"; name: string; ttl: number; priority: number; weight: number; port: number; target: string }
  | { type: "naptr"; name: string; ttl: number; order: number; preference: number; flags: string; service: string; replacement: string };

export interface SipDns {
  domain: string;
  server: string;
  a: string[];
  cname: string | null;
  naptr: DnsRecord[];
  srv: { service: string; transport: string; records: DnsRecord[]; targets: [string, string[]][] }[];
  findings: Finding[];
}

export interface DnsCompare {
  name: string;
  servers: { server: string; label: string; system: boolean; rtt_ms: number | null; status: string; answer: string[] }[];
  findings: Finding[];
}

export interface Route {
  destination: string;
  prefix: number;
  gateway: string | null;
  interface: string;
  metric: number;
  is_default: boolean;
}

export interface PathInfo {
  target: string;
  ip: string;
  local_ip: string | null;
  adapter: string | null;
  gateway: string | null;
  route: Route | null;
  on_link: boolean;
}

export interface MtuResult {
  target: string;
  ip: string;
  adapter: string | null;
  interface_mtu: number | null;
  path_mtu: number | null;
  finding: Finding;
}

export interface WifiNetwork {
  ssid: string;
  bssid: string | null;
  signal_pct: number;
  channel: number;
  band: string;
  security: string | null;
  radio: string | null;
  connected: boolean;
}
export interface ChannelLoad {
  channel: number;
  networks: number;
  load: number;
}
export interface WifiSurvey {
  has_adapter: boolean;
  networks: WifiNetwork[];
  channels_24: ChannelLoad[];
  channels_5: ChannelLoad[];
  best_24: number | null;
  best_5: number | null;
  findings: Finding[];
}

export const rede = {
  portPresets: () => call<{ name: string; ports: string }[]>("port_presets"),
  testPorts: (host: string, spec: string, job: string, on: (e: PortEvent) => void) =>
    call<void>("test_ports", { host, spec, job, onEvent: channel(on) }),
  connections: () => call<Connection[]>("list_connections"),
  dnsSip: (domain: string, server: string | null) => call<SipDns>("dns_sip", { domain, server }),
  dnsCompare: (name: string) => call<DnsCompare>("dns_compare", { name }),
  routes: () => call<Route[]>("list_routes"),
  routeTo: (target: string) => call<PathInfo>("route_to", { target }),
  mtu: (target: string) => call<MtuResult>("mtu_check", { target }),
  wifi: () => call<WifiSurvey>("wifi_survey"),
};

// ───────────────────────────────────────── Testes

export interface PingOptions {
  interval_ms: number;
  payload: number;
  ttl: number;
  dont_fragment: boolean;
  count: number | null;
}

export interface Bufferbloat {
  idle_ms: number;
  download_ms: number | null;
  upload_ms: number | null;
  increase_ms: number;
  grade: string;
  finding: Finding;
}

export interface SpeedResult {
  server: string | null;
  latency_ms: number | null;
  jitter_ms: number | null;
  download_mbps: number | null;
  upload_mbps: number | null;
  bufferbloat: Bufferbloat | null;
  errors: string[];
}

export type Role = "gateway" | "dns" | "internet" | "pabx" | "custom";
export interface TargetSpec {
  label: string;
  host: string;
  role: Role;
}

export interface StabilityBucket {
  t_s: number;
  avg_ms: number | null;
  max_ms: number | null;
  sent: number;
  lost: number;
}

export interface StabilityTarget {
  label: string;
  host: string;
  ip: string | null;
  role: Role;
  sent: number;
  received: number;
  loss_pct: number;
  avg_ms: number | null;
  best_ms: number | null;
  worst_ms: number | null;
  jitter_ms: number;
  mos: number | null;
  spikes: number;
  outages: { start_s: number; duration_s: number }[];
  buckets: StabilityBucket[];
}

export interface StabilityReport {
  started_ms: number;
  elapsed_s: number;
  duration_s: number;
  bucket_s: number;
  targets: StabilityTarget[];
  events: { t_s: number; target: string; kind: "queda" | "pico"; detail: string }[];
  findings: Finding[];
  done: boolean;
}

export interface HeuristicTest {
  transport: string;
  ok: boolean;
  rtt_ms: number | null;
  status: string | null;
  agent: string | null;
  sent_via: string | null;
  recv_via: string | null;
  sent_call_id: string | null;
  recv_call_id: string | null;
  seen_from: string | null;
  via_rewritten: boolean;
  call_id_rewritten: boolean;
  error: string | null;
}

export interface HeuristicResult {
  target: string;
  local: string | null;
  public: string | null;
  nat: boolean | null;
  alg_detected: boolean | null;
  status: string;
  tests: HeuristicTest[];
  finding: Finding;
}

export type HistoryKind = "ping" | "mtr" | "stability" | "speed" | "sipalg" | "rtp" | "register" | "qualify" | "udp_session";
export interface Metric {
  key: string;
  label: string;
  value: number | null;
  unit: string;
  better: "higher" | "lower";
}
export interface HistorySummary {
  id: string;
  kind: HistoryKind;
  title: string;
  label: string;
  created_ms: number;
  metrics: Metric[];
}
export interface HistoryEntry extends HistorySummary {
  data: unknown;
}

export const testes = {
  startPing: (targetHost: string, options: PingOptions, job: string, on: (e: PingUpdate) => void) =>
    call<void>("start_ping", { targetHost, options, job, onEvent: channel(on) }),
  startMtr: (targetHost: string, intervalMs: number, job: string, on: (e: MtrSnapshot) => void) =>
    call<void>("start_mtr", { targetHost, intervalMs, job, onEvent: channel(on) }),
  startSpeed: (durationS: number, job: string, on: (e: SpeedEvent) => void) =>
    call<SpeedResult>("start_speed", { durationS, job, onEvent: channel(on) }),
  stabilityDefaults: () => call<TargetSpec[]>("stability_defaults"),
  startStability: (targets: TargetSpec[], durationS: number, job: string, on: (r: StabilityReport) => void) =>
    call<StabilityReport>("start_stability", { targets, durationS, job, onEvent: channel(on) }),
  sipAlgHeuristic: (host: string, port: number) => call<HeuristicResult>("sip_alg_heuristic", { host, port }),
};

export const historico = {
  save: (e: { kind: HistoryKind; title: string; label: string; metrics: Metric[]; data: unknown }) =>
    call<HistoryEntry>("history_save", { entry: { id: "", created_ms: 0, ...e } }),
  list: () => call<HistorySummary[]>("history_list"),
  get: (id: string) => call<HistoryEntry>("history_get", { id }),
  rename: (id: string, label: string) => call<HistoryEntry>("history_rename", { id, label }),
  remove: (id: string) => call<void>("history_delete", { id }),
};

/** Copia para a área de transferência; devolve se deu certo. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** "14/03/2026 09:41". */
export const dateTime = (ms: number) =>
  new Date(ms).toLocaleString(locale(), { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" }).replace(",", "");

/** "1 h 05 min", "4 min 30 s", "12 s". */
export function duration(s: number) {
  if (s >= 3600) return t("{h} h {m} min", { h: Math.floor(s / 3600), m: String(Math.floor((s % 3600) / 60)).padStart(2, "0") });
  if (s >= 60) return s % 60 ? t("{m} min {s} s", { m: Math.floor(s / 60), s: s % 60 }) : t("{m} min", { m: Math.floor(s / 60) });
  return t("{s} s", { s });
}

// ───────────────────────────────────────── VoIP

export type SipTransport = "udp" | "tcp" | "tls";

export interface SipAccount {
  server: string;
  domain: string;
  user: string;
  auth_user: string;
  password: string;
  transport: SipTransport;
  display_name: string;
}

export interface LadderLine {
  t_ms: number;
  dir: "out" | "in" | "note";
  summary: string;
  raw: string;
}

export interface RegisterResult {
  ok: boolean;
  code: number | null;
  status: string | null;
  transport: SipTransport;
  target: string | null;
  srv: boolean;
  agent: string | null;
  expires: number | null;
  total_ms: number | null;
  local: string | null;
  public: string | null;
  nat: boolean | null;
  auth_algorithm: string | null;
  tls: { verified: boolean; error: string | null } | null;
  unregistered: boolean | null;
  ladder: LadderLine[];
  findings: Finding[];
}

export interface QualifyTarget {
  label: string;
  server: string;
  transport: SipTransport;
}

export interface QualifyStat extends QualifyTarget {
  target: string | null;
  sent: number;
  received: number;
  loss_pct: number;
  last_ms: number | null;
  avg_ms: number | null;
  best_ms: number | null;
  worst_ms: number | null;
  jitter_ms: number;
  status: string | null;
  agent: string | null;
  public: string | null;
  error: string | null;
  history: (number | null)[];
  tls_verified: boolean | null;
}

export type SessionEvent =
  | { event: "waiting"; idle_s: number; left_s: number; step: number; steps: number }
  | { event: "probe"; idle_s: number; kept: boolean };

export interface UdpSessionResult {
  local: string | null;
  public: string | null;
  port_preserved: boolean;
  kept_s: number | null;
  expired_s: number | null;
  probes: [number, boolean][];
  cancelled: boolean;
  finding: Finding;
}

export interface NatResult {
  local: string | null;
  public: string | null;
  endpoint_independent: boolean | null;
  port_preserved: boolean | null;
  finding: Finding;
}

// ---- Servidor Comunic (eco RTP, DSCP e NAT)

export interface EchoProgress {
  sent: number;
  total: number;
}
export interface EchoDirection {
  loss_pct: number;
  jitter_ms: number;
  quality: VoiceQuality;
}
export interface EchoResult {
  server: string;
  seconds: number;
  sent: number;
  server_received: number;
  echoed: number;
  rtt_avg_ms: number | null;
  rtt_max_ms: number | null;
  /** Computador → servidor. */
  up: EchoDirection | null;
  /** Servidor → computador. */
  down: EchoDirection | null;
  reordered_up: number;
  dscp_sent: number | null;
  dscp_at_server: number | null;
  public: string | null;
  findings: Finding[];
  finding: Finding;
}

export type NatEvent =
  | { event: "waiting"; elapsed_s: number; total_s: number }
  | { event: "probe"; wait_s: number; kept: boolean };

export interface NatServerResult {
  server: string;
  local: string | null;
  public: string | null;
  port_preserved: boolean | null;
  symmetric: boolean | null;
  open_filtering: boolean | null;
  probes: { wait_s: number; kept: boolean }[];
  kept_up_to_s: number | null;
  dropped_at_s: number | null;
  findings: Finding[];
  finding: Finding;
}

export const servidor = {
  startRtpEcho: (seconds: number, dscp: boolean, job: string, on: (e: EchoProgress) => void) =>
    call<EchoResult>("start_rtp_echo", { seconds, dscp, job, onEvent: channel(on) }),
  startNat: (maxS: number, job: string, on: (e: NatEvent) => void) =>
    call<NatServerResult>("start_nat_server", { maxS, job, onEvent: channel(on) }),
};

export const voip = {
  register: (account: SipAccount, expires: number, unregister: boolean) =>
    call<RegisterResult>("voip_register", { account, expires, unregister }),
  startQualify: (targets: QualifyTarget[], intervalMs: number, job: string, on: (s: QualifyStat[]) => void) =>
    call<void>("start_qualify", { targets, intervalMs, job, onEvent: channel(on) }),
  startUdpSession: (maxS: number, job: string, on: (e: SessionEvent) => void) =>
    call<UdpSessionResult>("start_udp_session", { maxS, job, onEvent: channel(on) }),
  natType: () => call<NatResult>("nat_type"),
};

/** Lê/grava preferências de formulário (nunca senhas). */
export function loadPref<T>(key: string, fallback: T): T {
  try {
    const v = localStorage.getItem(key);
    return v ? { ...fallback, ...JSON.parse(v) } : fallback;
  } catch {
    return fallback;
  }
}
export function savePref(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* sem armazenamento */
  }
}

// ───────────────────────────────────────── Monitor

export type CheckSpec =
  | { kind: "ping"; host: string }
  | { kind: "sip"; server: string; transport: SipTransport }
  | { kind: "register"; server: string; transport: SipTransport; user: string; auth_user: string; domain: string; password: string }
  | { kind: "tcp"; host: string; port: number; tls: boolean }
  | { kind: "http"; url: string; expect: number | null }
  | { kind: "internet"; speed_every_min: number }
  | { kind: "route"; host: string };
export type CheckKind = CheckSpec["kind"];

export interface Thresholds {
  warn_ms: number;
  crit_ms: number;
  warn_loss: number;
  crit_loss: number;
}

export interface MonitorTarget {
  id: string;
  name: string;
  group: string;
  enabled: boolean;
  interval_s: number;
  check: CheckSpec;
  thresholds: Thresholds;
}

export interface MonitorAlerts {
  webhook_url: string;
  desktop: boolean;
  fail_after: number;
  recover_after: number;
  cert_warn_days: number;
  warnings: boolean;
  email: MonitorEmail;
}

export interface MonitorEmail {
  enabled: boolean;
  host: string;
  port: number;
  security: "starttls" | "tls" | "none";
  user: string;
  password: string;
  from: string;
  to: string;
  daily_report: boolean;
  report_hour: number;
  tz_offset_min: number;
}

export interface PbxConfig {
  id: string;
  name: string;
  group: string;
  url: string;
  client_id: string;
  client_secret: string;
  insecure_tls: boolean;
  enabled: boolean;
  watch: string[];
  alert_trunks: boolean;
  checks: PbxChecks;
}

export interface PbxChecks {
  vm_host: string;
  ping: boolean;
  route: boolean;
  web: boolean;
  sip: boolean;
  sip_transport: SipTransport;
  sip_port: number;
  trunks_all: boolean;
  trunks: string[];
  ext_any_device: boolean;
  thresholds: Thresholds;
}

export interface MonitorConfig {
  targets: MonitorTarget[];
  pbx: PbxConfig[];
  alerts: MonitorAlerts;
  retention_days: number;
}

export interface CheckOutcome {
  ok: boolean;
  level: Level;
  ms: number | null;
  loss: number | null;
  jitter: number | null;
  mos: number | null;
  detail: string;
  reason: string;
  extra: Record<string, unknown>;
}

export interface MonitorTargetView {
  id: string;
  name: string;
  group: string;
  kind: CheckKind;
  address: string;
  enabled: boolean;
  interval_s: number;
  status: Level;
  reason: string;
  since: number;
  last: CheckOutcome | null;
  last_ts: number | null;
  spark: (number | null)[];
  day: { uptime: number | null; avg_ms: number | null; loss: number | null; checks: number };
  /** Gerado por um PABX Yeastar (id). */
  owner: string | null;
}

export interface MonitorStatus {
  version: string;
  host: string;
  started: number;
  targets: MonitorTargetView[];
  last_event_id: number;
  webhook: boolean;
  email: boolean;
}

export interface MonitorPoint {
  t: number;
  avg_ms: number | null;
  max_ms: number | null;
  loss: number | null;
  fail: number;
  level: Level;
}

export interface MonitorEvent {
  id: number;
  target: string;
  ts: number;
  level: Level;
  kind: string;
  title: string;
  detail: string;
}

export interface AppPrefs {
  close_to_tray: boolean;
  autostart: boolean;
}

export const monitor = {
  status: () => call<MonitorStatus>("monitor_status"),
  config: () => call<MonitorConfig>("monitor_config"),
  saveConfig: (config: MonitorConfig) => call<MonitorConfig>("monitor_save_config", { config }),
  series: (target: string, range: string) => call<MonitorPoint[]>("monitor_series", { target, range }),
  events: (target: string | null, limit = 100) => call<MonitorEvent[]>("monitor_events", { target, limit }),
  checkNow: (target: string) => call<unknown>("monitor_check_now", { target }),
  webhookTest: () => call<{ ok: boolean; code: number }>("monitor_webhook_test"),
  emailTest: (report = false) => call<{ ok: boolean }>("monitor_email_test", { report }),
  testNotification: () => call<void>("monitor_test_notification"),
  prefs: () => call<AppPrefs>("app_prefs"),
  setPrefs: (closeToTray: boolean, autostart: boolean) => call<AppPrefs>("app_set_prefs", { closeToTray, autostart }),
};

/** "há 5 min", "há 2 h". */
export function since(unixS: number) {
  const s = Math.max(0, Math.round(Date.now() / 1000 - unixS));
  if (s < 60) return t("agora");
  if (s < 3600) return t("há {n} min", { n: Math.floor(s / 60) });
  if (s < 172800) return t("há {n} h", { n: Math.floor(s / 3600) });
  return t("há {n} dias", { n: Math.floor(s / 86400) });
}

// ───────────────────────────────────────── Yeastar

export interface PbxExtension {
  number: string;
  name: string;
  presence: string;
  sip: boolean;
  sip_ip: string | null;
  linkus_desktop: boolean;
  linkus_mobile: boolean;
  linkus_web: boolean;
}

export interface PbxTrunk {
  id: number;
  name: string;
  kind: string;
  host: string;
  status: number;
  label: string;
  bad: boolean;
  monitored: boolean;
}

export interface PbxSystem {
  device_name: string;
  model_name: string;
  sn: string;
  firmware_version: string;
  up_time: number;
}

export interface PbxView {
  id: string;
  name: string;
  group: string;
  url: string;
  enabled: boolean;
  status: Level;
  reason: string;
  error: string | null;
  live: boolean;
  system: PbxSystem | null;
  extensions: PbxExtension[];
  trunks: PbxTrunk[];
  watch: string[];
  ext_total: number;
  ext_online: number;
  sip_online: number;
  trunks_bad: number;
  trunks_monitored: number;
  watched_total: number;
  watched_online: number;
  api_ms: number | null;
  last_poll: number | null;
  since: number;
  infra: MonitorTargetView[];
}

export const yeastar = {
  status: () => call<PbxView[]>("pbx_status"),
  refresh: (id: string) => call<void>("pbx_refresh", { id }),
  test: (p: { id: string | null; url: string; clientId: string; clientSecret: string; insecureTls: boolean }) =>
    call<{ system: PbxSystem; extensions: number; trunks: number; base_url: string }>("pbx_test", p),
};
