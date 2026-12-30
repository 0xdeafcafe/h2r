//! One connection read and written at the same time, for what is said both
//! ways at once: the agent API with its events, a log beside a copy.
//!
//! The two directions share the TLS state and nothing else. A write that
//! waits for the network holds only the order of what is sent, so what comes
//! in is still read: two ends that both write a lot never wait for each other.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use rustls::Connection;

use crate::tls::{ClientStream, ServerStream};

struct Shared {
    tls: Mutex<Connection>,
    /// Held while records go out, so that they do in the order they were made.
    out: Mutex<TcpStream>,
}

impl Shared {
    fn tls(&self) -> MutexGuard<'_, Connection> {
        self.tls.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sends the records that are made. `out` is this connection's own.
    fn send(&self, out: &mut TcpStream) -> io::Result<()> {
        let mut records = Vec::new();
        {
            let mut tls = self.tls();
            while tls.wants_write() {
                tls.write_tls(&mut records)?;
            }
        }
        out.write_all(&records)
    }
}

/// What the other end says.
pub struct Reads {
    shared: Arc<Shared>,
    tcp: TcpStream,
    /// Records that came and are not taken in yet, from `at` on.
    came: Vec<u8>,
    at: usize,
}

/// What this end says. Dropping it leaves the connection open for reading.
pub struct Writes {
    shared: Arc<Shared>,
}

/// Ends the connection from another thread, both ways.
#[derive(Clone)]
pub struct Ends(Arc<TcpStream>);

impl Ends {
    pub fn end(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

pub fn of_server(stream: ServerStream) -> io::Result<(Reads, Writes, Ends)> {
    let (tls, socket) = stream.into_parts();
    split(tls.into(), socket.into_tcp())
}

pub fn of_client(stream: ClientStream) -> io::Result<(Reads, Writes, Ends)> {
    let (tls, socket) = stream.into_parts();
    split(tls.into(), socket.into_tcp())
}

fn split(tls: Connection, tcp: TcpStream) -> io::Result<(Reads, Writes, Ends)> {
    let ends = Ends(Arc::new(tcp.try_clone()?));
    let shared = Arc::new(Shared {
        tls: Mutex::new(tls),
        out: Mutex::new(tcp.try_clone()?),
    });
    let reads = Reads {
        shared: Arc::clone(&shared),
        tcp,
        came: Vec::new(),
        at: 0,
    };
    Ok((reads, Writes { shared }, ends))
}

impl Reads {
    /// A read that has waited this long fails with `WouldBlock` or
    /// `TimedOut`, and nothing is lost.
    pub fn set_timeout(&self, after: Option<std::time::Duration>) -> io::Result<()> {
        self.tcp.set_read_timeout(after)
    }

    pub fn timeout(&self) -> io::Result<Option<std::time::Duration>> {
        self.tcp.read_timeout()
    }

    /// A write of which nothing went for this long fails, and the connection
    /// with it.
    pub fn set_send_timeout(&self, after: Option<std::time::Duration>) -> io::Result<()> {
        self.tcp.set_write_timeout(after)
    }
}

impl Read for Reads {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        loop {
            // What is taken in is read first: the TLS state takes no more
            // records while it holds a lot of it.
            match self.shared.tls().reader().read(into) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                // The other end is gone without saying so: to a reader that
                // is the end all the same.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                read => return read,
            }
            if self.at == self.came.len() {
                self.came.resize(1 << 16, 0);
                let read = self.tcp.read(&mut self.came);
                self.came.truncate(read.as_ref().map_or(0, |n| *n));
                self.at = 0;
                if read? == 0 {
                    return Ok(0);
                }
            }
            let answers = {
                let mut tls = self.shared.tls();
                let mut rest = &self.came[self.at..];
                self.at += tls.read_tls(&mut rest)?;
                tls.process_new_packets()
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                tls.wants_write()
            };
            // A writer that is under way sends them with its own.
            if answers {
                match self.shared.out.try_lock() {
                    Ok(mut out) => self.shared.send(&mut out)?,
                    Err(TryLockError::Poisoned(e)) => self.shared.send(&mut e.into_inner())?,
                    Err(TryLockError::WouldBlock) => {}
                }
            }
        }
    }
}

impl Write for Writes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut out = self.shared.out.lock().unwrap_or_else(|e| e.into_inner());
        let taken = self.shared.tls().writer().write(bytes)?;
        self.shared.send(&mut out)?;
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut out = self.shared.out.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.send(&mut out)?;
        out.flush()
    }
}

impl Writes {
    /// Ends the sending side after its queued data. The reader can still
    /// receive the peer's reply or EOF.
    pub fn finish_sending(&mut self) -> io::Result<()> {
        self.shared.tls().send_close_notify();
        self.flush()?;
        let out = self.shared.out.lock().unwrap_or_else(|e| e.into_inner());
        out.shutdown(Shutdown::Write)
    }

    /// Says that nothing more comes, and ends the connection.
    pub fn close(&mut self) {
        self.shared.tls().send_close_notify();
        let _ = self.flush();
        let out = self.shared.out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = out.shutdown(Shutdown::Both);
    }
}
