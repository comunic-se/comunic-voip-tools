<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-escuro.svg">
    <img src="assets/brand/logo-claro.svg" alt="Comunic.se voip tools" width="420">
  </picture>
</p>

# Comunic - Voip Tools

Ferramenta única de diagnóstico de rede e VoIP da [Comunic.se](https://comunic.se), para Windows e Linux.
Em poucos minutos mostra **em qual camada está o problema** — PC/rede local, roteador/NAT, link/operadora
ou servidor SIP — e gera o relatório para anexar no chamado.

> **Status:** versão 3.0 em desenvolvimento (Fase 0 — Fundação: base do código pronta). Veja o [roadmap](docs/ROADMAP.md).

---

## ⚠️ Aviso: o Windows vai mostrar um alerta ao abrir o instalador

O executável do Comunic - Voip Tools **ainda não tem assinatura digital de código**. Por isso, ao abrir o
instalador, o Windows SmartScreen exibe a mensagem **"O Windows protegeu o computador"**. Isso é esperado
e não indica vírus.

**Para instalar:**

1. Baixe o instalador **somente** pela página de [Releases](../../releases) deste repositório.
2. Na tela azul do SmartScreen, clique em **Mais informações**.
3. Confira se o arquivo é o que você baixou daqui e clique em **Executar assim mesmo**.

Se o arquivo veio de qualquer outro lugar (e-mail, WhatsApp, pendrive), **não execute** — baixe de novo pelo
GitHub. A assinatura de código está prevista para uma versão futura; até lá este aviso continua valendo.

---

## O que ele faz (v1)

- **Diagnóstico guiado:** um clique testa as quatro camadas em paralelo e entrega o veredito com a ação recomendada.
- **Monitor:** acompanha seus servidores SIP/PABX 24/7 (ping, portas UDP/TCP/TLS, FQDN), com alertas, histórico e e-mail.
- **Rede local e scanner:** adaptadores, Wi-Fi, CGNAT, MTU, jitter, buffer recomendado e varredura de telefones IP.
- **Ping e MTR**, **SIP** (OPTIONS, REGISTER), **SIP ALG**, **NAT/STUN**, **portas**, **velocidade**, **captura SIP/RTP**.
- **Sessões e relatórios** HTML/PDF por atendimento.

Substitui: Advanced IP Scanner, WinMTR, SIP ALG Detector, ping, ipconfig, netstat, nc/nmap, Wireshark/tcpdump e speedtest.

## Estrutura do repositório

```
crates/
  core/         motor de diagnóstico (Rust) — todos os testes e regras
  service/      serviço em segundo plano (Windows Service / systemd)
  cli/          linha de comando
  probe/        servidor de testes da Comunic (VPS Magalu Cloud)
app/            interface desktop (Tauri 2 + React + TypeScript)
integrations/   integrações em Python (n8n, chamados, e-mail)
docs/           roadmap, decisões e documentação técnica
scripts/        configuração do ambiente e utilitários
```

## Para desenvolvedores

1. Configure o ambiente (Windows): `powershell -ExecutionPolicy Bypass -File .\scripts\setup-ambiente.ps1`
2. Leia o [guia de contribuição](CONTRIBUTING.md).

```
# app desktop (abre a janela com recarga automática)
cd app
pnpm install
pnpm tauri dev

# linha de comando
cargo run -p comunic-cli -- mos --rtt 40 --jitter 5 --perda 0.5

# testes e verificações (o CI roda os mesmos no Windows e no Linux)
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Requisitos: Rust estável (MSVC no Windows), Node.js LTS + pnpm, Python 3.12+, Git e GitHub CLI.
No Linux, as dependências do Tauri: `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`.
Para captura de pacotes no Windows: [Npcap](https://npcap.com) gratuito (o pktmon nativo é usado quando o Npcap não está instalado).

## Equipe

Pedro Lucena, Guilherme, Rafael e Poliana — Comunic.se.

## Suporte

suporte@comunic.se

© Comunic.se — todos os direitos reservados. Uso interno e por parceiros autorizados. Veja [LICENSE](LICENSE).
