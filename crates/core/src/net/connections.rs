//! Conexões ativas por programa (equivalente ao `netstat -ano`), com filtro de VoIP.

use crate::{tr, trf};
use netstat2::{get_sockets_info, AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
pub struct Connection {
    pub proto: &'static str,
    pub local: String,
    pub local_port: u16,
    pub remote: Option<String>,
    pub remote_port: Option<u16>,
    /// "Estabelecida", "Escutando"… (só TCP).
    pub state: Option<&'static str>,
    pub pid: Option<u32>,
    pub process: Option<String>,
    /// SIP (5060/5061) ou faixa típica de RTP, ou programa de telefonia conhecido.
    pub voip: bool,
}

const VOIP_APPS: &[&str] = &[
    "linkus",
    "microsip",
    "zoiper",
    "3cx",
    "bria",
    "x-lite",
    "phoner",
    "yealink",
    "teams",
    "ms-teams",
    "webex",
    "jitsi",
    "linphone",
    "softphone",
    "asterisk",
    "freeswitch",
    "kamailio",
    "opensips",
    "comunic",
];

fn state(s: &TcpState) -> &'static str {
    match s {
        TcpState::Established => tr!("Estabelecida", "Established", "已建立"),
        TcpState::Listen => tr!("Escutando", "Listening", "监听中"),
        TcpState::SynSent => tr!("Conectando", "Connecting", "连接中"),
        TcpState::SynReceived => tr!("Recebendo conexão", "Receiving connection", "正在接收连接"),
        TcpState::TimeWait => tr!("Encerrando (TIME_WAIT)", "Closing (TIME_WAIT)", "关闭中（TIME_WAIT）"),
        TcpState::CloseWait => tr!("Aguardando fechar", "Waiting to close", "等待关闭"),
        TcpState::FinWait1 | TcpState::FinWait2 | TcpState::Closing | TcpState::LastAck => {
            tr!("Encerrando", "Closing", "关闭中")
        }
        TcpState::Closed => tr!("Fechada", "Closed", "已关闭"),
        _ => tr!("Outro", "Other", "其他"),
    }
}

fn names() -> HashMap<u32, String> {
    let Ok(mut sys) = sysinfo::System::new() else { return HashMap::new() };
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes().iter().map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().to_string())).collect()
}

fn is_voip_port(p: u16) -> bool {
    p == 5060 || p == 5061 || (10_000..=20_000).contains(&p)
}

/// Todas as conexões TCP e UDP, as de VoIP primeiro.
pub fn list() -> Result<Vec<Connection>, String> {
    let socks = get_sockets_info(
        AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6,
        ProtocolFlags::TCP | ProtocolFlags::UDP,
    )
    .map_err(|e| {
        trf!(
            "Não foi possível ler as conexões: {e}",
            "Could not read the connections: {e}",
            "无法读取连接：{e}"
        )
    })?;
    let names = names();
    let mut out: Vec<Connection> = socks
        .into_iter()
        .map(|s| {
            let pid = s.associated_pids.first().copied();
            let process = pid.and_then(|p| names.get(&p).cloned());
            let app_voip = process.as_deref().is_some_and(|n| {
                let n = n.to_lowercase();
                VOIP_APPS.iter().any(|a| n.contains(a))
            });
            match s.protocol_socket_info {
                ProtocolSocketInfo::Tcp(t) => {
                    let remote = (!t.remote_addr.is_unspecified()).then(|| t.remote_addr.to_string());
                    Connection {
                        proto: "TCP",
                        local: t.local_addr.to_string(),
                        local_port: t.local_port,
                        remote_port: remote.as_ref().map(|_| t.remote_port),
                        remote,
                        state: Some(state(&t.state)),
                        voip: app_voip
                            || t.local_port == 5060
                            || t.local_port == 5061
                            || t.remote_port == 5060
                            || t.remote_port == 5061,
                        pid,
                        process,
                    }
                }
                ProtocolSocketInfo::Udp(u) => Connection {
                    proto: "UDP",
                    local: u.local_addr.to_string(),
                    local_port: u.local_port,
                    remote: None,
                    remote_port: None,
                    state: None,
                    voip: app_voip || is_voip_port(u.local_port),
                    pid,
                    process,
                },
            }
        })
        .collect();
    out.sort_by(|a, b| b.voip.cmp(&a.voip).then(a.proto.cmp(b.proto)).then(a.local_port.cmp(&b.local_port)));
    Ok(out)
}
