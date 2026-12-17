// SPDX-License-Identifier: AGPL-3.0-only
//! `census-core healthcheck`: the container's HEALTHCHECK. The runtime image carries no curl, so
//! the binary asks its own `/healthz` over a plain HTTP/1.0 request and exits 0 on a 200.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(3);

/// Probe `/healthz` on the port the API listens on. Returns the process exit code.
pub(crate) fn run(api_addr: SocketAddr) -> i32 {
    match probe(loopback_of(api_addr)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("healthcheck failed: {e}");
            1
        }
    }
}

/// The API binds a wildcard address in a container; the probe always targets loopback on the
/// same port and family.
fn loopback_of(addr: SocketAddr) -> SocketAddr {
    let ip = match addr {
        SocketAddr::V4(_) => std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        SocketAddr::V6(_) => std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
    };
    SocketAddr::new(ip, addr.port())
}

fn probe(target: SocketAddr) -> std::io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&target, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut head = [0u8; 32];
    let n = stream.read(&mut head)?;
    if is_ok_status(&head[..n]) {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "unexpected response: {}",
            String::from_utf8_lossy(&head[..n])
        )))
    }
}

fn is_ok_status(head: &[u8]) -> bool {
    head.starts_with(b"HTTP/1.1 200") || head.starts_with(b"HTTP/1.0 200")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wildcard_bind_is_probed_on_loopback_with_the_same_port() {
        let v4: SocketAddr = "0.0.0.0:8180".parse().unwrap();
        assert_eq!(loopback_of(v4), "127.0.0.1:8180".parse().unwrap());
        let v6: SocketAddr = "[::]:8180".parse().unwrap();
        assert_eq!(loopback_of(v6), "[::1]:8180".parse().unwrap());
    }

    #[test]
    fn only_a_200_status_line_counts_as_healthy() {
        assert!(is_ok_status(b"HTTP/1.1 200 OK\r\n"));
        assert!(!is_ok_status(b"HTTP/1.1 503 Service Unavailable"));
        assert!(!is_ok_status(b""));
    }
}
