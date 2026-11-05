# comunic-service

Serviço em segundo plano (Windows Service / systemd) — **planejado**. Vai executar o que exige privilégio
(captura, ICMP bruto, DSCP) e expor uma API local para o app e as integrações.

O monitoramento 24/7 hoje fica em [`crates/monitor`](../monitor) e roda dentro do app, que continua na bandeja do
sistema com a janela fechada (decisão de 05/11/2026, ver `docs/DECISOES.md`).
