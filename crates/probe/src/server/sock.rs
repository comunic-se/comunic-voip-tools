//! Socket UDP que informa o TOS (DSCP) de cada pacote recebido e permite marcar o que envia.
//!
//! No Linux usa `IP_RECVTOS` + `recvmsg`; nos outros sistemas o TOS fica desconhecido (`None`),
//! o resto funciona igual (útil para os testes no Windows).

use std::io;
use std::net::{SocketAddr, UdpSocket};

pub struct TosSocket {
    pub sock: UdpSocket,
    sent_tos: std::cell::Cell<u8>,
}

impl TosSocket {
    pub fn bind(addr: SocketAddr) -> io::Result<Self> {
        let sock = UdpSocket::bind(addr)?;
        #[cfg(target_os = "linux")]
        set_int(&sock, libc::IPPROTO_IP, libc::IP_RECVTOS, 1)?;
        Ok(Self { sock, sent_tos: std::cell::Cell::new(0) })
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { sock: self.sock.try_clone()?, sent_tos: std::cell::Cell::new(self.sent_tos.get()) })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.sock.local_addr()
    }

    /// Recebe um datagrama: (bytes, origem, TOS).
    #[cfg(target_os = "linux")]
    pub fn recv(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr, Option<u8>)> {
        use std::os::fd::AsRawFd;
        // SAFETY: estruturas zeradas e ponteiros válidos durante a chamada; o kernel preenche
        // no máximo os tamanhos informados.
        unsafe {
            let mut name: libc::sockaddr_storage = std::mem::zeroed();
            let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
            let mut ctrl = [0u64; 8]; // 64 bytes, alinhado para cmsghdr
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_name = (&mut name as *mut libc::sockaddr_storage).cast();
            msg.msg_namelen = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = ctrl.as_mut_ptr().cast();
            msg.msg_controllen = std::mem::size_of_val(&ctrl) as _;
            let n = libc::recvmsg(self.sock.as_raw_fd(), &mut msg, 0);
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            let mut tos = None;
            let mut c = libc::CMSG_FIRSTHDR(&msg);
            while !c.is_null() {
                if (*c).cmsg_level == libc::IPPROTO_IP && (*c).cmsg_type == libc::IP_TOS {
                    tos = Some(*libc::CMSG_DATA(c));
                }
                c = libc::CMSG_NXTHDR(&msg, c);
            }
            let from =
                sockaddr_to_std(&name).ok_or_else(|| io::Error::other("endereço de origem desconhecido"))?;
            Ok((n as usize, from, tos))
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn recv(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr, Option<u8>)> {
        let (n, from) = self.sock.recv_from(buf)?;
        Ok((n, from, None))
    }

    /// Envia com o TOS pedido (só troca a opção do socket quando muda).
    pub fn send_to(&self, buf: &[u8], to: SocketAddr, tos: u8) -> io::Result<usize> {
        if tos != self.sent_tos.get() {
            #[cfg(target_os = "linux")]
            set_int(&self.sock, libc::IPPROTO_IP, libc::IP_TOS, tos as libc::c_int)?;
            self.sent_tos.set(tos);
        }
        self.sock.send_to(buf, to)
    }
}

#[cfg(target_os = "linux")]
fn set_int(s: &UdpSocket, level: libc::c_int, name: libc::c_int, v: libc::c_int) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: ponteiro para um c_int válido, tamanho correto.
    let r = unsafe {
        libc::setsockopt(
            s.as_raw_fd(),
            level,
            name,
            (&v as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "linux")]
fn sockaddr_to_std(s: &libc::sockaddr_storage) -> Option<SocketAddr> {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4, SocketAddrV6};
    match s.ss_family as libc::c_int {
        libc::AF_INET => {
            // SAFETY: a família diz que é um sockaddr_in.
            let a: &libc::sockaddr_in = unsafe { &*(s as *const libc::sockaddr_storage).cast() };
            Some(SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr)),
                u16::from_be(a.sin_port),
            )))
        }
        libc::AF_INET6 => {
            // SAFETY: a família diz que é um sockaddr_in6.
            let a: &libc::sockaddr_in6 = unsafe { &*(s as *const libc::sockaddr_storage).cast() };
            Some(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::from(a.sin6_addr.s6_addr),
                u16::from_be(a.sin6_port),
                a.sin6_flowinfo,
                a.sin6_scope_id,
            )))
        }
        _ => None,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn reads_tos_on_loopback() {
        let rx = TosSocket::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let tx = TosSocket::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        tx.send_to(b"oi", rx.local_addr().unwrap(), 0xb8).unwrap();
        let mut b = [0u8; 16];
        let (n, from, tos) = rx.recv(&mut b).unwrap();
        assert_eq!(&b[..n], b"oi");
        assert_eq!(from, tx.local_addr().unwrap());
        assert_eq!(tos, Some(0xb8));
    }
}
