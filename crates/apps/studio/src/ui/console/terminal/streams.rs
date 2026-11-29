//! A background job can keep the slave open after the shell has exited.
//! On Unix, wake both master I/O threads when the Studio session closes.
use portable_pty::MasterPty;
use std::io::{Read, Write};

pub(super) struct Streams {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub stop: Stop,
}

#[cfg(not(unix))]
pub(super) type Stop = ();

#[cfg(not(unix))]
pub(super) fn open(master: &dyn MasterPty) -> anyhow::Result<Streams> {
    Ok(Streams {
        reader: master.try_clone_reader()?,
        writer: master.take_writer()?,
        stop: (),
    })
}

#[cfg(unix)]
pub(super) use unix::{Stop, open};

#[cfg(unix)]
mod unix {
    use super::*;
    use anyhow::Context;
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, BorrowedFd};
    use std::os::unix::net::UnixStream;

    pub(in super::super) type Stop = UnixStream;

    pub(in super::super) fn open(master: &dyn MasterPty) -> anyhow::Result<Streams> {
        let raw = master.as_raw_fd().context("native PTY has no master fd")?;
        // SAFETY: master owns this fd through the duplication. Its copies
        // share O_NONBLOCK, so a paste never blocks shutdown inside write(2).
        let fd = unsafe { BorrowedFd::borrow_raw(raw) };
        let file = File::from(fd.try_clone_to_owned()?);
        let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let (stop, wake) = UnixStream::pair()?;
        Ok(Streams {
            reader: Box::new(Port {
                file: file.try_clone()?,
                wake: wake.try_clone()?,
            }),
            writer: Box::new(Port { file, wake }),
            stop,
        })
    }

    struct Port {
        file: File,
        wake: UnixStream,
    }

    impl Port {
        fn ready(&self, event: libc::c_short) -> io::Result<bool> {
            let mut fds = [
                libc::pollfd {
                    fd: self.file.as_raw_fd(),
                    events: event,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.wake.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            loop {
                // SAFETY: both owned descriptors and the two-entry array
                // live until poll returns. Closing Stop wakes every waiter.
                if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } >= 0 {
                    return Ok(fds[1].revents == 0);
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }

    impl Read for Port {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            while self.ready(libc::POLLIN)? {
                match self.file.read(buf) {
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                    Err(e) if e.raw_os_error() == Some(libc::EIO) => break, // slave closed
                    other => return other,
                }
            }
            Ok(0)
        }
    }

    impl Write for Port {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            while self.ready(libc::POLLOUT)? {
                match self.file.write(buf) {
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                    other => return other,
                }
            }
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use portable_pty::{PtySize, native_pty_system};
    use std::{sync::mpsc, thread, time::Duration};

    #[test]
    fn closing_session_wakes_reader_while_slave_is_still_open() {
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let Streams {
            mut reader,
            stop,
            writer,
        } = open(&*pair.master).unwrap();
        let (send, recv) = mpsc::channel();
        let worker = thread::spawn(move || send.send(reader.read(&mut [0; 1])).unwrap());
        drop(stop);
        assert_eq!(
            recv.recv_timeout(Duration::from_secs(2)).unwrap().unwrap(),
            0
        );
        worker.join().unwrap();
        drop((writer, pair));
    }
}
