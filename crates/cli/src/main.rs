//! comunic-voip-tools — linha de comando. Os mesmos testes do app, em texto ou JSON.

use clap::{Parser, Subcommand, ValueEnum};
use comunic_core::net::{
    adapters, br, cgnat, connections, dns, health, internet, mtr, mtu, ping, ports, resolve_v4, routes,
    scanner, sipalg, speed, status, stun, wifi,
};
use comunic_core::quality::{estimate, Codec, Measurement};
use comunic_core::verdict::{Finding, Level};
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
    /// SIP ALG com o Servidor Comunic
    Alg,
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
        Command::Alg => {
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
