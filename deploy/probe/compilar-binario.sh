#!/usr/bin/env sh
# Gera o binário estático do comunic-probe (Linux x86_64, sem dependências) nesta pasta.
# Rode numa máquina de desenvolvimento Linux/WSL — não na VPS (falta disco e memória para compilar).
set -eu
cd "$(dirname "$0")/../.."
RUSTFLAGS="-C target-feature=+crt-static" \
  cargo build --release --locked -p comunic-probe --target x86_64-unknown-linux-gnu
cp target/x86_64-unknown-linux-gnu/release/comunic-probe deploy/probe/comunic-probe
sha256sum deploy/probe/comunic-probe
