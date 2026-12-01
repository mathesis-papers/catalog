//! Socket boundary for the existing test-only loopback fixtures.
use std::{io, net::TcpStream, time::Duration};

pub fn blocking_reader(stream: &TcpStream, timeout: Duration) -> io::Result<()> {
    // accept() may inherit O_NONBLOCK from a listener used for bounded polling.
    // SO_RCVTIMEO only bounds blocking reads; it does not clear that flag.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(timeout))
}
