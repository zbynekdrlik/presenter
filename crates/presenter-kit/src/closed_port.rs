//! A port of this machine that nobody listens on, for as long as the test keeps
//! it. A port that was only borrowed and given back is the next free one of
//! every other test: a server of theirs answered there (run 52413328131).

use tokio::net::TcpSocket;

pub struct ClosedPort {
    /// Taken but not listening, so the system refuses who calls it and gives
    /// the port to nobody else.
    taken: TcpSocket,
}

impl ClosedPort {
    pub fn take() -> std::io::Result<Self> {
        let taken = TcpSocket::new_v4()?;
        taken.bind(([127, 0, 0, 1], 0).into())?;
        Ok(Self { taken })
    }

    pub fn number(&self) -> std::io::Result<u16> {
        Ok(self.taken.local_addr()?.port())
    }
}

#[cfg(test)]
mod tests {
    use super::ClosedPort;
    use std::io::ErrorKind;
    use tokio::net::{TcpListener, TcpStream};

    #[tokio::test]
    async fn who_calls_it_is_refused_and_nobody_else_gets_it() {
        let closed = ClosedPort::take().unwrap();
        let place = ("127.0.0.1", closed.number().unwrap());
        let refused = TcpStream::connect(place).await.err().unwrap();
        assert_eq!(refused.kind(), ErrorKind::ConnectionRefused);
        let taken = TcpListener::bind(place).await.err().unwrap();
        assert_eq!(taken.kind(), ErrorKind::AddrInUse);
    }
}
