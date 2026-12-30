//! The ports this computer gives, or does not.

use presenter_kit::Refusal;

/// A setting names a port that cannot be taken, mostly because another program
/// has it. Who asked is told its number; the reason is in the log.
pub(crate) fn refused(port: u16, err: &std::io::Error) -> Refusal {
    tracing::warn!(port, %err, "a port cannot be used");
    Refusal::unfit(format!("Port {port} sa nedá použiť, zadaj iný"))
}

/// A port for a setting of a test. It is below the range the system gives out
/// by itself, so nobody takes it before the server does.
#[cfg(test)]
pub(crate) fn free() -> u16 {
    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicU16, Ordering};

    static NEXT: AtomicU16 = AtomicU16::new(21_000);
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        let here = (Ipv4Addr::UNSPECIFIED, port);
        if std::net::TcpListener::bind(here).is_ok() && std::net::UdpSocket::bind(here).is_ok() {
            return port;
        }
    }
}
