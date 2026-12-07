# Servidor de testes da Comunic (comunic-probe).
# Construir na raiz do repositório:  docker build -f crates/probe/Dockerfile -t comunic-probe .
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p comunic-probe --bin comunic-probe \
 && cp target/release/comunic-probe /comunic-probe

# Só a glibc: imagem pequena, sem shell nem gerenciador de pacotes.
FROM gcr.io/distroless/cc-debian12
COPY --from=build /comunic-probe /comunic-probe
# 5060 udp+tcp (SIP ALG), 7000-7001 udp (controle/NAT), 16384 udp (eco RTP)
EXPOSE 5060/udp 5060/tcp 7000/udp 7001/udp 16384/udp
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 CMD ["/comunic-probe", "check"]
ENTRYPOINT ["/comunic-probe"]
