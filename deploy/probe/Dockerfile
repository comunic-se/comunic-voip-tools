# Imagem mínima do Servidor de testes: só o binário estático (≈2 MB), sem compilar nada na VPS.
# O binário `comunic-probe` precisa estar nesta pasta (gere com ./compilar-binario.sh).
FROM scratch
COPY comunic-probe /comunic-probe
# 5060 udp+tcp (SIP ALG), 7000-7001 udp (controle/NAT), 16384 udp (eco RTP)
EXPOSE 5060/udp 5060/tcp 7000/udp 7001/udp 16384/udp
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 CMD ["/comunic-probe", "check"]
ENTRYPOINT ["/comunic-probe"]
