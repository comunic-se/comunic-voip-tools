//! comunic-voip-tools — linha de comando. Os mesmos testes do app, em texto ou JSON.

use clap::{Parser, Subcommand, ValueEnum};
use comunic_core::quality::{estimate, Codec, Measurement};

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
    /// Estima a qualidade de voz (MOS) a partir de latência, jitter e perda
    Mos {
        /// Tempo de ida e volta médio, em ms
        #[arg(long)]
        rtt: f64,
        /// Jitter, em ms
        #[arg(long, default_value_t = 0.0)]
        jitter: f64,
        /// Perda de pacotes, em %
        #[arg(long, default_value_t = 0.0)]
        perda: f64,
        #[arg(long, value_enum, default_value_t = CodecArg::G711)]
        codec: CodecArg,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CodecArg {
    G711,
    G729,
}

impl From<CodecArg> for Codec {
    fn from(c: CodecArg) -> Self {
        match c {
            CodecArg::G711 => Codec::G711,
            CodecArg::G729 => Codec::G729,
        }
    }
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Mos { rtt, jitter, perda, codec } => {
            let q = estimate(Measurement { rtt_ms: rtt, jitter_ms: jitter, loss_pct: perda }, codec.into());
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&q).expect("JSON"));
            } else {
                println!("[{}] {}", q.finding.level.label(), q.finding.title);
                println!("  {}", q.finding.detail);
                println!("  Fator R {} · {} · {}", br(q.r_factor), q.label, q.codec.label());
                if let Some(a) = &q.finding.action {
                    println!("  Ação: {a}");
                }
            }
        }
    }
}

/// Número no formato brasileiro (vírgula decimal).
fn br(x: f64) -> String {
    format!("{x:.1}").replace('.', ",")
}
