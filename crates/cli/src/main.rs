//! comunic-voip-tools — linha de comando. Os mesmos testes do app, em texto ou JSON.

use clap::{Parser, Subcommand, ValueEnum};
use comunic_core::net::{
    adapters, br, cgnat, connections, dns, health, internet, mtr, mtu, ping, ports, probe, resolve_v4,
    routes, scanner, sipalg, speed, stability, status, stun, wifi,
};
use comunic_core::quality::{estimate, Codec, Measurement};
use comunic_core::verdict::{Finding, Level};
use comunic_core::voip::{self, qualify, register, Transport};
use comunic_core::Cancel;
use serde::Serialize;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "comunic-voip-tools", version, about = "Diagnóstico de rede e VoIP da Comunic.se")]
struct Cli {
    /// Saída em JSON (para scripts e integrações)
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Status da rede: IPs, gateway, roteador, link, internet, CGNAT e SIP ALG
    Status,
    /// Placas de rede instaladas e alertas
    Adapters,
    /// Ping contínuo com perda, jitter e MOS
    Ping {
        host: String,
        /// Quantidade de pacotes
        #[arg(short, default_value_t = 20)]
        c: u64,
    },
    /// MTR (traceroute contínuo)
    Mtr {
        host: String,
        /// Rodadas
        #[arg(short, default_value_t = 10)]
        c: u64,
    },
    /// Varre a rede: dispositivos, fabricante, portas (padrão: a rede da placa principal)
    Scan { range: Option<String> },
    /// SIP ALG com o Servidor Comunic, ou heurístico contra um PABX (--pabx)
    Alg {
        /// PABX/servidor SIP (host ou host:porta) para o teste heurístico
        #[arg(long)]
        pabx: Option<String>,
    },
    /// Teste de registro SIP (REGISTER com senha); cancela o registro no fim
    Register {
        /// PABX: host[:porta]
        server: String,
        /// Ramal
        user: String,
        /// Senha (ou variável COMUNIC_SIP_PASSWORD)
        #[arg(long, env = "COMUNIC_SIP_PASSWORD", default_value = "")]
        password: String,
        #[arg(long, default_value = "udp")]
        transport: String,
        /// Domínio SIP (padrão: o do servidor)
        #[arg(long, default_value = "")]
        domain: String,
        /// Usuário de autenticação (padrão: o ramal)
        #[arg(long, default_value = "")]
        auth_user: String,
        /// Mantém registrado (não manda Expires: 0 no fim)
        #[arg(long)]
        keep: bool,
    },
    /// SIP OPTIONS contínuo (qualify) para um ou mais servidores "host[:porta][/tcp|/tls]"
    Qualify {
        servers: Vec<String>,
        /// Rodadas
        #[arg(short, default_value_t = 10)]
        c: u64,
    },
    /// Por quanto tempo o roteador mantém uma sessão UDP aberta sem tráfego
    UdpSession {
        /// Espera máxima em segundos (15 a 300)
        #[arg(long, default_value_t = 120)]
        max: u64,
    },
    /// Voz simulada até o Servidor Comunic e de volta: perda, jitter e MOS por sentido, e DSCP
    Rtp {
        /// Duração em segundos (3 a 300)
        #[arg(short, long, default_value_t = 15)]
        segundos: u64,
        /// Não marca os pacotes com DSCP EF (46)
        #[arg(long)]
        sem_dscp: bool,
        /// Outro servidor de testes: host[:porta] (ou variável COMUNIC_PROBE_SERVER)
        #[arg(long)]
        servidor: Option<String>,
    },
    /// NAT com o Servidor Comunic: tipo, porta preservada e expiração real da sessão UDP
    NatServidor {
        /// Maior silêncio testado, em segundos (15 a 900)
        #[arg(long, default_value_t = 300)]
        max: u16,
        /// Outro servidor de testes: host[:porta] (ou variável COMUNIC_PROBE_SERVER)
        #[arg(long)]
        servidor: Option<String>,
    },
    /// Estabilidade: gateway, DNS e internet (e o PABX) pingados em paralelo
    Stability {
        /// Duração em minutos
        #[arg(short, long, default_value_t = 5)]
        minutes: u64,
        /// PABX a incluir
        #[arg(long)]
        pabx: Option<String>,
    },
    /// CGNAT da operadora
    Cgnat,
    /// Tipo de NAT (STUN)
    Nat,
    /// Velocidade (download/upload/latência)
    Speed,
    /// Saúde da rede: latência, jitter, velocidade, MOS, buffer e chamadas por codec
    Health,
    /// Testa portas TCP/UDP/TLS (ex.: "5060/udp, 5061/tls, 443")
    Ports {
        host: String,
        #[arg(default_value = "5060/udp, 5060/tcp, 5061/tls, 3478/udp, 443/tls")]
        ports: String,
    },
    /// Conexões ativas por programa
    Conns {
        /// Só SIP/RTP
        #[arg(long)]
        voip: bool,
    },
    /// Registros SIP do domínio (NAPTR/SRV/A)
    Dns {
        domain: String,
        /// Servidor DNS (padrão: o do computador)
        #[arg(long)]
        server: Option<std::net::IpAddr>,
        /// Compara o tempo entre servidores DNS
        #[arg(long)]
        compare: bool,
    },
    /// Tabela de rotas, ou a rota até um destino
    Routes { target: Option<String> },
    /// MTU do caminho até um destino
    Mtu { target: String },
    /// Redes Wi-Fi próximas e canais
    Wifi,
    /// Estima a qualidade de voz (MOS) a partir de latência, jitter e perda
    Mos {
        #[arg(long)]
        rtt: f64,
        #[arg(long, default_value_t = 0.0)]
        jitter: f64,
        #[arg(long, default_value_t = 0.0)]
        perda: f64,
        #[arg(long, value_enum, default_value_t = CodecArg::G711)]
        codec: CodecArg,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CodecArg {
    G711,
    G722,
    G729,
    Opus,
}

impl From<CodecArg> for Codec {
    fn from(c: CodecArg) -> Self {
        match c {
            CodecArg::G711 => Codec::G711,
            CodecArg::G722 => Codec::G722,
            CodecArg::G729 => Codec::G729,
            CodecArg::Opus => Codec::Opus,
        }
    }
}

fn print_json<T: Serialize>(v: &T) {
    println!("{}", serde_json::to_string_pretty(v).expect("JSON"));
}

fn finding(f: &Finding) {
    let tag = match f.level {
        Level::Ok => "OK",
        Level::Warning => "ATENÇÃO",
        Level::Critical => "CRÍTICO",
        Level::NoData => "--",
    };
    println!("[{tag}] {}", f.title);
    println!("        {}", f.detail);
    if let Some(a) = &f.action {
        println!("        → {a}");
    }
}

fn opt<T: ToString>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "—".into())
}

fn host(h: &str) -> std::net::Ipv4Addr {
    resolve_v4(h).unwrap_or_else(|| {
        eprintln!("Não foi possível resolver \"{h}\".");
        std::process::exit(2)
    })
}

fn probe_target(servidor: Option<&str>) -> probe::Target {
    probe::target(servidor).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    })
}

fn main() {
    let cli = Cli::parse();
    let json = cli.json;
    match cli.command {
        Command::Status => {
            let (local, public, net, alg) = std::thread::scope(|s| {
                let l = s.spawn(status::local);
                let p = s.spawn(status::public_ip);
                let n = s.spawn(internet::check);
                let a = s.spawn(sipalg::detect);
                (l.join().unwrap(), p.join().unwrap(), n.join().unwrap(), a.join().unwrap())
            });
            let cg = cgnat::detect(public);
            if json {
                return print_json(
                    &serde_json::json!({"local": local, "public_ip": public, "internet": net, "cgnat": cg, "sip_alg": alg}),
                );
            }
            println!("IP interno   {}/{}", opt(local.internal_ip), opt(local.prefix));
            println!("IP externo   {}", opt(public));
            println!(
                "Gateway      {} ({} ms)",
                opt(local.gateway),
                local.gateway_ms.map(|m| br(m, 1)).unwrap_or("—".into())
            );
            println!(
                "Roteador     {}",
                local
                    .router_title
                    .clone()
                    .or(local.router_vendor.clone())
                    .unwrap_or("Não identificado".into())
            );
            println!("Link         {}", opt(local.link.clone()));
            println!("Internet     {}", net.finding.title);
            println!("CGNAT        {}", cg.status);
            println!("SIP ALG      {}\n", alg.status);
            for f in [&local.finding, &net.finding, &cg.finding, &alg.finding] {
                finding(f);
            }
        }
        Command::Adapters => {
            let l = adapters::list();
            let w = adapters::warnings(&l);
            if json {
                return print_json(&serde_json::json!({"adapters": l, "warnings": w}));
            }
            for a in l.iter().filter(|a| a.kind != adapters::AdapterKind::Loopback) {
                println!(
                    "{}{} — {} — {}",
                    a.name,
                    if a.is_default { " (rota padrão)" } else { "" },
                    a.kind_label,
                    if a.up { "conectada" } else { "desconectada" }
                );
                println!("  MAC {}  {}", opt(a.mac.clone()), a.vendor.clone().unwrap_or_default());
                if !a.ipv4.is_empty() {
                    println!(
                        "  IPv4 {}  gateway {}  DNS {}",
                        a.ipv4.join(", "),
                        opt(a.gateway),
                        a.dns.join(", ")
                    );
                }
                if let Some(wf) = &a.wifi {
                    println!(
                        "  Wi-Fi {}  sinal {}%  canal {}",
                        opt(wf.ssid.clone()),
                        opt(wf.signal_pct),
                        opt(wf.channel.clone())
                    );
                }
            }
            println!();
            w.iter().for_each(finding);
        }
        Command::Ping { host: h, c } => {
            let ip = host(&h);
            let st = ping::run(ip, Duration::from_millis(500), Some(c), &Cancel::new(), |u| {
                if !json {
                    match u.rtt_ms {
                        Some(r) => println!("{ip}: seq={} tempo={} ms", u.seq, br(r, 1)),
                        None => println!("{ip}: seq={} perdido", u.seq),
                    }
                }
            });
            let q = st.voice_quality(Codec::G711);
            if json {
                return print_json(
                    &serde_json::json!({"target": ip, "stats": st, "loss_pct": st.loss_pct(), "avg_ms": st.avg_ms(), "voice": q}),
                );
            }
            println!("\n{} enviados, {} recebidos, perda {}%", st.sent, st.received, br(st.loss_pct(), 1));
            println!(
                "média {} ms · jitter {} ms · MOS {}",
                st.avg_ms().map(|v| br(v, 1)).unwrap_or("—".into()),
                br(st.jitter_ms, 1),
                q.map(|q| format!("{} ({})", br(q.mos, 1), q.label)).unwrap_or("—".into())
            );
        }
        Command::Mtr { host: h, c } => {
            let ip = host(&h);
            let cancel = Cancel::new();
            let stop = cancel.clone();
            let mut last = None;
            mtr::run(ip, 30, Duration::from_secs(1), &cancel, |s| {
                if !json {
                    eprint!("\rrodada {}/{c}", s.round);
                }
                last = Some(s.clone());
                if s.round >= c {
                    stop.cancel();
                }
            });
            let Some(s) = last else { return };
            if json {
                return print_json(&s);
            }
            println!(
                "\n\n  #  {:<40} {:>6} {:>6} {:>7} {:>7} {:>7}",
                "Salto", "Perda", "Env.", "Méd.", "Pior", "Jitter"
            );
            for h in &s.hops {
                let name = match (&h.addr, &h.host) {
                    (Some(a), Some(n)) => format!("{a} ({n})"),
                    (Some(a), None) => a.to_string(),
                    _ => "???".into(),
                };
                let ms = |v: Option<f64>| v.map(|x| br(x, 1)).unwrap_or("—".into());
                println!(
                    "{:>3}  {:<40} {:>5}% {:>6} {:>7} {:>7} {:>7}",
                    h.ttl,
                    name.chars().take(40).collect::<String>(),
                    br(h.loss_pct, 0),
                    h.sent,
                    ms(h.avg_ms),
                    ms(h.worst_ms),
                    br(h.jitter_ms, 1)
                );
            }
            println!();
            s.findings.iter().for_each(finding);
        }
        Command::Scan { range } => {
            let Some(range) = range.or_else(scanner::default_range) else {
                eprintln!("Informe a faixa, ex.: 192.168.0.0/24");
                std::process::exit(2)
            };
            let mut hosts = Vec::new();
            scanner::scan(&range, &Cancel::new(), |e| match e {
                scanner::ScanEvent::Progress { phase, done, total } if !json => {
                    eprint!("\r{phase}: {done}/{total}      ")
                }
                scanner::ScanEvent::Host(h) => hosts.push(h),
                scanner::ScanEvent::Failed { message } => eprintln!("{message}"),
                _ => {}
            });
            hosts.sort_by_key(|h| u32::from(h.ip));
            if json {
                return print_json(&hosts);
            }
            println!("\n\n{:<16} {:<20} {:<28} {:<19} Portas", "IP", "Tipo", "Fabricante", "MAC");
            for h in &hosts {
                let ports: Vec<String> = h.ports.iter().map(|p| p.port.to_string()).collect();
                println!(
                    "{:<16} {:<20} {:<28} {:<19} {}",
                    h.ip,
                    h.kind,
                    h.vendor.clone().unwrap_or_default().chars().take(27).collect::<String>(),
                    h.mac.clone().unwrap_or_default(),
                    ports.join(",")
                );
                if let Some(m) = h.sip_agent.as_ref().or(h.web_title.as_ref()) {
                    println!("{:<16} {m}", "");
                }
            }
            println!("\n{} dispositivo(s)", hosts.len());
        }
        Command::Alg { pabx: Some(p) } => {
            let (host, port) = match p.rsplit_once(':') {
                Some((h, pt)) if pt.parse::<u16>().is_ok() => (h.to_string(), pt.parse().unwrap()),
                _ => (p.clone(), 5060),
            };
            let r = match sipalg::heuristic(&host, port) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            };
            if json {
                return print_json(&r);
            }
            println!("SIP ALG até {}: {}\n", r.target, r.status);
            finding(&r.finding);
            for t in &r.tests {
                let state = match (&t.status, &t.error) {
                    (Some(s), _) => format!(
                        "{s}{}",
                        if t.via_rewritten || t.call_id_rewritten { " · REESCRITO" } else { "" }
                    ),
                    (_, Some(e)) => e.clone(),
                    _ => "sem resposta".into(),
                };
                println!("\n{}: {state}", t.transport);
                if let Some(a) = &t.agent {
                    println!("   agente {a}");
                }
                if let Some(s) = &t.seen_from {
                    println!("   visto como {s}");
                }
            }
        }
        Command::Stability { minutes, pabx } => {
            let mut targets = stability::default_targets();
            if let Some(p) = pabx {
                targets.push(stability::TargetSpec {
                    label: "PABX".into(),
                    host: p,
                    role: stability::Role::Pabx,
                });
            }
            let cancel = Cancel::new();
            let r = stability::run(targets, Duration::from_secs(minutes * 60), &cancel, |s| {
                if !json {
                    let line: Vec<String> =
                        s.targets.iter().map(|t| format!("{} {}%", t.label, br(t.loss_pct, 1))).collect();
                    eprint!("\r{}s  {}      ", s.elapsed_s, line.join(" · "));
                }
            });
            if json {
                return print_json(&r);
            }
            eprintln!();
            println!(
                "{:<16} {:>16} {:>7} {:>8} {:>8} {:>8} {:>6}",
                "Destino", "Endereço", "Perda", "Média", "Pior", "Jitter", "Quedas"
            );
            for t in &r.targets {
                let m = |v: Option<f64>| v.map(|x| br(x, 0)).unwrap_or("—".into());
                println!(
                    "{:<16} {:>16} {:>6}% {:>8} {:>8} {:>8} {:>6}",
                    t.label,
                    t.host,
                    br(t.loss_pct, 1),
                    m(t.avg_ms),
                    m(t.worst_ms),
                    br(t.jitter_ms, 1),
                    t.outages.len()
                );
            }
            println!();
            r.findings.iter().for_each(finding);
            for e in r.events.iter().rev().take(10) {
                println!("  {:>5}s  {:<12} {} — {}", e.t_s, e.target, e.kind, e.detail);
            }
        }
        Command::Register { server, user, password, transport, domain, auth_user, keep } => {
            let acc = voip::Account {
                server,
                user,
                password,
                domain,
                auth_user,
                transport: parse_transport(&transport),
                ..Default::default()
            };
            let r = register::test(&acc, 120, !keep);
            if json {
                return print_json(&r);
            }
            for l in &r.ladder {
                let arrow = match l.dir {
                    "out" => "→",
                    "in" => "←",
                    _ => "·",
                };
                println!("{:>7} ms  {arrow} {}", br(l.t_ms, 0), l.summary);
            }
            println!();
            r.findings.iter().for_each(finding);
        }
        Command::Qualify { servers, c } => {
            let targets: Vec<qualify::QualifyTarget> = servers
                .iter()
                .map(|s| {
                    let (host, tr) = s.rsplit_once('/').map_or((s.as_str(), "udp"), |(h, t)| (h, t));
                    qualify::QualifyTarget {
                        label: host.to_string(),
                        server: host.to_string(),
                        transport: parse_transport(tr),
                    }
                })
                .collect();
            let cancel = Cancel::new();
            let c2 = cancel.clone();
            let secs = c * 2;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(secs));
                c2.cancel();
            });
            let mut last = Vec::new();
            qualify::run(targets, Duration::from_secs(2), &cancel, |s| {
                last = s.to_vec();
                if !json {
                    let l: Vec<String> = s
                        .iter()
                        .map(|q| {
                            format!(
                                "{} {}",
                                q.label,
                                q.last_ms.map(|m| br(m, 0) + " ms").unwrap_or("—".into())
                            )
                        })
                        .collect();
                    eprint!("\r{}      ", l.join(" · "));
                }
            });
            if json {
                return print_json(&last);
            }
            eprintln!();
            for q in &last {
                println!(
                    "{:<28} {:<4} {:>6}% perda · média {} ms · {} · {}",
                    q.label,
                    q.transport.name(),
                    br(q.loss_pct, 1),
                    q.avg_ms.map(|m| br(m, 0)).unwrap_or("—".into()),
                    q.status.as_deref().or(q.error.as_deref()).unwrap_or("—"),
                    q.agent.as_deref().unwrap_or("")
                );
            }
        }
        Command::UdpSession { max } => {
            let r = stun::udp_session_test(max, &Cancel::new(), |e| {
                if !json {
                    match e {
                        stun::SessionEvent::Waiting { idle_s, left_s, .. } => {
                            eprint!("\rsilêncio de {idle_s} s… faltam {left_s} s   ")
                        }
                        stun::SessionEvent::Probe { idle_s, kept } => {
                            eprintln!("\r{idle_s} s: {}            ", if kept { "mantida" } else { "CAIU" })
                        }
                    }
                }
            });
            if json {
                return print_json(&r);
            }
            println!("Local {} · Público {}", opt(r.local), opt(r.public));
            finding(&r.finding);
        }
        Command::Rtp { segundos, sem_dscp, servidor } => {
            let t = probe_target(servidor.as_deref());
            let r = probe::rtp_echo(&t, segundos, !sem_dscp, &Cancel::new(), |done, total| {
                if !json {
                    eprint!("\renviando voz… {} de {} s   ", done / 50, total / 50)
                }
            });
            if !json {
                eprint!("\r                                   \r");
            }
            if json {
                return print_json(&r);
            }
            println!("Servidor      {}", r.server);
            println!("IP público    {}", opt(r.public.clone()));
            println!(
                "Pacotes       {} enviados · {} chegaram ao servidor · {} voltaram",
                r.sent, r.server_received, r.echoed
            );
            println!(
                "Ida e volta   média {} ms · máx. {} ms",
                r.rtt_avg_ms.map(|v| br(v, 1)).unwrap_or("—".into()),
                r.rtt_max_ms.map(|v| br(v, 1)).unwrap_or("—".into())
            );
            for (name, d) in [("Envio       ", &r.up), ("Recebimento ", &r.down)] {
                if let Some(d) = d {
                    println!(
                        "{name}  perda {}% · jitter {} ms · MOS {} ({})",
                        br(d.loss_pct, 2),
                        br(d.jitter_ms, 1),
                        br(d.quality.mos, 1),
                        d.quality.label
                    );
                }
            }
            println!(
                "DSCP          enviado {} · no servidor {}\n",
                r.dscp_sent.map(|d| d.to_string()).unwrap_or("sem marcação".into()),
                opt(r.dscp_at_server)
            );
            for f in &r.findings {
                finding(f);
            }
        }
        Command::NatServidor { max, servidor } => {
            let t = probe_target(servidor.as_deref());
            let r = probe::nat(&t, max, &Cancel::new(), |e| {
                if !json {
                    match e {
                        probe::NatEvent::Waiting { elapsed_s, total_s } => {
                            eprint!("\raguardando o retorno do servidor… {elapsed_s} de {total_s} s   ")
                        }
                        probe::NatEvent::Probe { wait_s, kept } => {
                            eprintln!(
                                "\r{:60}\r{wait_s} s de silêncio: {}",
                                "",
                                if kept { "mantida" } else { "CAIU" }
                            )
                        }
                    }
                }
            });
            if !json {
                eprint!("\r                                              \r");
            }
            if json {
                return print_json(&r);
            }
            let yn = |v: Option<bool>, y: &str, n: &str| {
                v.map(|b| if b { y } else { n }.to_string()).unwrap_or("—".into())
            };
            println!("Local {} · Público {}", opt(r.local.clone()), opt(r.public.clone()));
            println!("Porta preservada   {}", yn(r.port_preserved, "sim", "não"));
            println!("NAT simétrico      {}", yn(r.symmetric, "sim", "não"));
            println!(
                "Filtragem          {}\n",
                yn(
                    r.open_filtering,
                    "aberta (aceita outra porta do servidor)",
                    "restrita à porta de destino"
                )
            );
            for f in &r.findings {
                finding(f);
            }
        }
        Command::Alg { pabx: None } => {
            let r = sipalg::detect();
            if json {
                return print_json(&r);
            }
            println!("SIP ALG: {} (testado com o {})\n", r.status, r.server);
            finding(&r.finding);
            for t in &r.tests {
                println!(
                    "\n{}/{}: {}",
                    t.transport,
                    t.port,
                    if t.ok {
                        if t.modified {
                            "ALTERADO"
                        } else {
                            "íntegro"
                        }
                    } else {
                        t.error.as_deref().unwrap_or("sem resposta")
                    }
                );
                t.diff.iter().for_each(|d| println!("   {d}"));
            }
        }
        Command::Cgnat => {
            let r = cgnat::detect(status::public_ip());
            if json {
                return print_json(&r);
            }
            println!("CGNAT: {}\n", r.status);
            r.evidence.iter().for_each(|e| println!("• {e}"));
            println!();
            finding(&r.finding);
        }
        Command::Nat => {
            let r = stun::nat_test();
            if json {
                return print_json(&r);
            }
            println!("Local {}  Público {}", opt(r.local), opt(r.public));
            finding(&r.finding);
        }
        Command::Speed => {
            let r = speed::run(&Cancel::new(), Duration::from_secs(8), |e| {
                if !json {
                    match e {
                        speed::SpeedEvent::Download { mbps, .. } => {
                            eprint!("\rdownload {} Mbps   ", br(mbps, 1))
                        }
                        speed::SpeedEvent::Upload { mbps, .. } => {
                            eprint!("\rupload {} Mbps     ", br(mbps, 1))
                        }
                        _ => {}
                    }
                }
            });
            if json {
                return print_json(&r);
            }
            let m = |v: Option<f64>| v.map(|x| br(x, 1)).unwrap_or("—".into());
            println!(
                "\rDownload {} Mbps · Upload {} Mbps · Latência {} ms · Servidor {}",
                m(r.download_mbps),
                m(r.upload_mbps),
                m(r.latency_ms),
                opt(r.server)
            );
            if let Some(b) = &r.bufferbloat {
                println!(
                    "Bufferbloat {} · ociosa {} ms · baixando {} ms · enviando {} ms",
                    b.grade,
                    br(b.idle_ms, 0),
                    m(b.download_ms),
                    m(b.upload_ms)
                );
                finding(&b.finding);
            }
            if let Some(e) = r.errors.first() {
                println!("{e}");
            }
        }
        Command::Health => {
            let r = health::run(&Cancel::new(), |e| {
                if !json {
                    if let health::HealthEvent::Ping { target, done, total } = e {
                        eprint!("\r{target}: {done}/{total}      ");
                    }
                }
            });
            if json {
                return print_json(&r);
            }
            let m = |v: Option<f64>| v.map(|x| br(x, 1)).unwrap_or("—".into());
            println!(
                "\rLatência {} ms · jitter {} ms · perda {}%",
                m(r.internet.latency_ms),
                br(r.internet.jitter_ms, 1),
                br(r.internet.loss_pct, 1)
            );
            println!(
                "Download {} Mbps · Upload {} Mbps · buffer de jitter recomendado {} ms\n",
                m(r.download_mbps),
                m(r.upload_mbps),
                r.jitter_buffer_ms
            );
            for c in &r.codecs {
                println!(
                    "{:<6} MOS {:<5} chamadas simultâneas {}",
                    c.label,
                    c.mos.map(|v| br(v, 1)).unwrap_or("—".into()),
                    opt(c.calls)
                );
            }
            println!();
            r.findings.iter().for_each(finding);
        }
        Command::Ports { host, ports: spec } => {
            let mut res = Vec::new();
            let mut fail = None;
            ports::scan(&host, &spec, &Cancel::new(), |e| match e {
                ports::PortEvent::Result(r) => res.push(r),
                ports::PortEvent::Failed { message } => fail = Some(message),
                _ => {}
            });
            if let Some(m) = fail {
                eprintln!("{m}");
                std::process::exit(2)
            }
            res.sort_by_key(|r| (r.port, r.proto.label()));
            if json {
                return print_json(&res);
            }
            for r in &res {
                println!(
                    "{:>5}/{:<4} {:<20} {}",
                    r.port,
                    r.proto.label(),
                    r.state_label,
                    r.detail.clone().unwrap_or_default()
                );
            }
        }
        Command::Conns { voip } => {
            let l = connections::list().unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2)
            });
            let l: Vec<_> = l.into_iter().filter(|c| !voip || c.voip).collect();
            if json {
                return print_json(&l);
            }
            for c in &l {
                let remote = c
                    .remote
                    .as_ref()
                    .map(|r| format!("{r}:{}", c.remote_port.unwrap_or(0)))
                    .unwrap_or("—".into());
                println!(
                    "{:<4} {:<28} {:<28} {:<22} {}",
                    c.proto,
                    format!("{}:{}", c.local, c.local_port),
                    remote,
                    c.state.unwrap_or(""),
                    c.process.clone().unwrap_or_default()
                );
            }
        }
        Command::Dns { domain, server, compare } => {
            if compare {
                let r = dns::compare(&domain);
                if json {
                    return print_json(&r);
                }
                for s in &r.servers {
                    println!(
                        "{:<18} {:<16} {:>8} ms  {}",
                        s.label,
                        s.server.to_string(),
                        s.rtt_ms.map(|v| br(v, 0)).unwrap_or("—".into()),
                        s.answer.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", ")
                    );
                }
                println!();
                return r.findings.iter().for_each(finding);
            }
            let r = dns::sip_lookup(&domain, server).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2)
            });
            if json {
                return print_json(&r);
            }
            println!(
                "Servidor {}  ·  A: {}",
                r.server,
                if r.a.is_empty() {
                    "—".into()
                } else {
                    r.a.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", ")
                }
            );
            for s in &r.srv {
                for rec in &s.records {
                    if let dns::Record::Srv { priority, weight, port, target, .. } = rec {
                        println!("{:<11} prio {priority} peso {weight} porta {port} → {target}", s.service);
                    }
                }
            }
            println!();
            r.findings.iter().for_each(finding);
        }
        Command::Routes { target } => {
            if let Some(t) = target {
                let p = routes::route_to(&t).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(2)
                });
                if json {
                    return print_json(&p);
                }
                println!(
                    "{} ({}) sai pela placa {} com IP {} via {}",
                    p.target,
                    p.ip,
                    opt(p.adapter),
                    opt(p.local_ip),
                    if p.on_link { "rede local".into() } else { opt(p.gateway) }
                );
                return;
            }
            let t = routes::table();
            if json {
                return print_json(&t);
            }
            for r in &t {
                println!(
                    "{:<20} {:<16} {:<24} {}",
                    r.destination,
                    r.gateway.map(|g| g.to_string()).unwrap_or("rede direta".into()),
                    r.interface,
                    r.metric
                );
            }
        }
        Command::Mtu { target } => {
            let r = mtu::check(&target).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2)
            });
            if json {
                return print_json(&r);
            }
            println!(
                "MTU do caminho até {}: {}  (placa {}: {})\n",
                r.ip,
                opt(r.path_mtu),
                opt(r.adapter.clone()),
                opt(r.interface_mtu)
            );
            finding(&r.finding);
        }
        Command::Wifi => {
            let r = wifi::survey();
            if json {
                return print_json(&r);
            }
            for n in &r.networks {
                println!(
                    "{} {:<28} {:>3}%  canal {:>3}  {:<8} {}",
                    if n.connected { "*" } else { " " },
                    n.ssid,
                    n.signal_pct,
                    n.channel,
                    n.band,
                    n.security.clone().unwrap_or_default()
                );
            }
            println!("\nMelhor canal: 2,4 GHz → {} · 5 GHz → {}\n", opt(r.best_24), opt(r.best_5));
            r.findings.iter().for_each(finding);
        }
        Command::Mos { rtt, jitter, perda, codec } => {
            let q = estimate(Measurement { rtt_ms: rtt, jitter_ms: jitter, loss_pct: perda }, codec.into());
            if json {
                return print_json(&q);
            }
            finding(&q.finding);
            println!("        Fator R {} · {} · {}", br(q.r_factor, 1), q.label, q.codec.label());
        }
    }
}

fn parse_transport(s: &str) -> Transport {
    match s.to_lowercase().as_str() {
        "tcp" => Transport::Tcp,
        "tls" => Transport::Tls,
        _ => Transport::Udp,
    }
}
