//! The computer's end.

use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::net::SocketAddr;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
pub use paired_link::duplex::{Ends, Reads, Writes};
use paired_link::{ask, duplex, tls};

use crate::SPEAKS;
use crate::pairing::Kept;
use crate::parts::{self, Id};
use crate::store::block;
use crate::wire::{Answer, Ask, Has, Line, Queue, Set, Start, Status, Want, Wishes, hear, say};

/// A connection to the app on a device.
pub struct Client {
    reads: BufReader<Reads>,
    writes: Writes,
    ends: Ends,
    at: SocketAddr,
    sent: u64,
}

/// This many blocks are read and packed ahead of the one that goes over.
const AHEAD: usize = 6;

/// A block as it goes over.
struct Ready {
    n: u32,
    /// How long the block itself is.
    len: u64,
    packed: bool,
    bytes: Vec<u8>,
}

impl Ready {
    fn read(from: &mut (impl Read + Seek), file: &Want, blocks: &[Id], n: u32) -> Result<Self> {
        let bytes = block(from, file.size, n).with_context(|| format!("reading {}", file.path))?;
        ensure!(
            Some(&Id::of(&bytes)) == blocks.get(n as usize),
            "{} changed while it was sent",
            file.path
        );
        let len = bytes.len() as u64;
        let packed = parts::pack(&bytes);
        Ok(Self {
            n,
            len,
            packed: packed.is_some(),
            bytes: packed.unwrap_or(bytes),
        })
    }

    /// Writes it, and says how much that was.
    fn write(&self, to: &mut impl Write) -> io::Result<u64> {
        let packed = if self.packed { parts::PACKED } else { 0 };
        let len = self.bytes.len() as u32 | packed;
        to.write_all(&self.n.to_le_bytes())?;
        to.write_all(&len.to_le_bytes())?;
        to.write_all(&self.bytes)?;
        Ok(8 + self.bytes.len() as u64)
    }
}

/// Why there is no connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLink {
    /// Nothing answers there.
    Silent,
    /// The device answers, and nothing listens there: the app is not open, or
    /// its system has put it to sleep behind another.
    Refused,
    /// Something answers and is not this pairing's device, or the device has
    /// another pairing by now.
    Strange,
    /// The app there is of a version that this one does not speak with.
    Version,
}

impl NoLink {
    /// Whether it is kept over what another address said.
    fn over(self, last: Self) -> bool {
        match last {
            Self::Version => false,
            Self::Silent => true,
            Self::Refused | Self::Strange => matches!(self, Self::Strange | Self::Version),
        }
    }
}

impl Client {
    /// Connects to the first of `at` that is the device of `pairing`.
    pub fn connect(at: &[SocketAddr], pairing: &Kept) -> Result<Self, (NoLink, String)> {
        let mut why = (
            NoLink::Silent,
            "it has not said where it listens".to_owned(),
        );
        for addr in at {
            match Self::connect_to(SPEAKS, *addr, pairing) {
                Ok(client) => return Ok(client),
                // The one that says the most is kept.
                Err(new) if new.0.over(why.0) => why = new,
                Err(_) => {}
            }
        }
        Err(why)
    }

    pub(crate) fn connect_to(
        speaks: tls::Speaks,
        addr: SocketAddr,
        pairing: &Kept,
    ) -> Result<Self, (NoLink, String)> {
        let strange = |e: anyhow::Error| (NoLink::Strange, format!("{e:#}"));
        let pin = pairing.pin().map_err(strange)?;
        let key = pairing.key().map_err(strange)?;
        let (mut stream, _) = tls::connect(speaks, addr, vec![pin]).map_err(|e| {
            if e.is::<tls::OtherVersion>() {
                return (NoLink::Version, format!("{e:#}"));
            }
            // Below the handshake is a socket nothing answered on.
            let why = match e.downcast_ref::<io::Error>().map(io::Error::kind) {
                Some(io::ErrorKind::ConnectionRefused) => NoLink::Refused,
                None | Some(io::ErrorKind::InvalidData) => NoLink::Strange,
                Some(_) => NoLink::Silent,
            };
            (why, format!("{e:#}"))
        })?;
        match ask(&mut stream, &key) {
            Ok(true) => {}
            Ok(false) => {
                return Err((NoLink::Strange, "the device has another pairing".to_owned()));
            }
            Err(e) => return Err(strange(e)),
        }
        let open = || -> io::Result<Self> {
            stream.sock.authenticated(None)?;
            let (reads, writes, ends) = duplex::of_client(stream)?;
            Ok(Self {
                reads: BufReader::with_capacity(1 << 16, reads),
                writes,
                ends,
                at: addr,
                sent: 0,
            })
        };
        open().map_err(|e| (NoLink::Silent, e.to_string()))
    }

    /// Ends it from another thread: a call under way fails.
    pub fn ends(&self) -> Ends {
        self.ends.clone()
    }

    /// How long an answer may take; nothing for as long as it does.
    pub fn set_timeout(&self, after: Option<Duration>) -> io::Result<()> {
        self.reads.get_ref().set_timeout(after)
    }

    /// How long the device may take none of what is sent.
    pub fn set_send_timeout(&self, after: Option<Duration>) -> io::Result<()> {
        self.reads.get_ref().set_send_timeout(after)
    }

    fn call(&mut self, ask: &Ask) -> Result<Answer> {
        say(&mut self.writes, ask).context(Lost)?;
        self.answer()
    }

    fn answer(&mut self) -> Result<Answer> {
        let heard = hear(&mut self.reads).context(Lost)?;
        match heard.context("the device ended it").context(Lost)? {
            Answer::No { why } => bail!("{why}"),
            Answer::Full { held } => bail!(Full { held }),
            answer => Ok(answer),
        }
    }

    fn done(&mut self, ask: &Ask) -> Result<()> {
        match self.call(ask)? {
            Answer::Done => Ok(()),
            other => bail!("an answer that does not fit: {other:?}"),
        }
    }

    pub fn status(&mut self) -> Result<Status> {
        match self.call(&Ask::Status)? {
            Answer::Status(status) => Ok(*status),
            other => bail!("an answer that does not fit: {other:?}"),
        }
    }

    pub fn files(&mut self, set: Set) -> Result<Vec<Has>> {
        match self.call(&Ask::Files { set })? {
            Answer::Files { files } => Ok(files),
            other => bail!("an answer that does not fit: {other:?}"),
        }
    }

    /// The paths the device lacks, and the room on its disk.
    pub fn plan(&mut self, set: Set, files: &[Want]) -> Result<(Vec<String>, u64)> {
        match self.call(&Ask::Plan {
            set,
            files: files.to_vec(),
        })? {
            Answer::Lacks { paths, free } => Ok((paths, free)),
            other => bail!("an answer that does not fit: {other:?}"),
        }
    }

    /// Sends one file. `told` hears how many of the bytes that go over went,
    /// and how many go in all, and stops it by answering false. What went
    /// stays there for the next time.
    pub fn put(
        &mut self,
        file: &Want,
        blocks: &[Id],
        from: &mut (impl Read + Seek + Send),
        mut told: impl FnMut(u64, u64) -> bool,
    ) -> Result<u64> {
        let needs = match self.call(&Ask::Put {
            file: file.clone(),
            blocks: blocks.to_vec(),
        })? {
            Answer::Needs { blocks } => blocks,
            other => bail!("an answer that does not fit: {other:?}"),
        };
        let all: u64 = needs
            .iter()
            .map(|n| parts::len(file.size, u64::from(*n)))
            .sum();
        let mut went = 0;
        thread::scope(|scope| -> Result<()> {
            // It ends with this scope: what is ready then has nobody to go to.
            let (to, ready) = sync_channel(AHEAD);
            scope.spawn(move || {
                for n in needs {
                    let made = Ready::read(from, file, blocks, n);
                    let failed = made.is_err();
                    if to.send(made).is_err() || failed {
                        return;
                    }
                }
            });
            for block in ready {
                if !told(went, all) {
                    // The device closes after saving the blocks it has read.
                    // Wait for that close before the caller can try again.
                    if self.writes.finish_sending().is_ok() {
                        let _ = io::copy(&mut self.reads, &mut io::sink());
                    }
                    self.ends.end();
                    bail!(Stopped);
                }
                if self.has_answered().context(Lost)? {
                    // It says why it takes no more, and reads on until this
                    // end is done.
                    let why = self.answer().map(|_| "it stopped in the middle of a file");
                    let _ = self.writes.finish_sending();
                    self.ends.end();
                    bail!(why?);
                }
                let block = block.inspect_err(|_| self.ends.end())?;
                self.sent += block.write(&mut self.writes).context(Lost)?;
                went += block.len;
            }
            Ok(())
        })?;
        self.writes.flush().context(Lost)?;
        told(went, all);
        match self.answer()? {
            Answer::Done => Ok(went),
            other => bail!("an answer that does not fit: {other:?}"),
        }
    }

    /// Whether the device has said something already. Between two blocks it
    /// has nothing to say but that it takes no more.
    fn has_answered(&mut self) -> io::Result<bool> {
        const SOON: Duration = Duration::from_millis(1);
        let after = self.reads.get_ref().timeout()?;
        self.set_timeout(Some(SOON))?;
        let heard = self.reads.fill_buf().map(|_| true);
        self.set_timeout(after)?;
        heard.or_else(|e| match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Ok(false),
            _ => Err(e),
        })
    }

    /// Where the device answered.
    pub fn at(&self) -> SocketAddr {
        self.at
    }

    /// How many bytes of files went over this connection, as they went.
    pub fn sent(&self) -> u64 {
        self.sent
    }

    pub fn commit(&mut self, set: Set, files: &[Want], only: bool) -> Result<()> {
        self.done(&Ask::Commit {
            set,
            files: files.to_vec(),
            only,
        })
    }

    pub fn remove(&mut self, set: Set, paths: Vec<String>) -> Result<()> {
        self.done(&Ask::Remove { set, paths })
    }

    /// Copies one file from there into `to`.
    pub fn get(&mut self, set: Set, path: &str, to: &mut impl Write) -> Result<u64> {
        let size = match self.call(&Ask::Get {
            set,
            path: path.to_owned(),
        })? {
            Answer::Sends { size } => size,
            other => bail!("an answer that does not fit: {other:?}"),
        };
        let came = io::copy(&mut (&mut self.reads).take(size), to)?;
        ensure!(came == size, "{path} came cut short");
        Ok(came)
    }

    /// Names what comes once the game plays.
    pub fn after(&mut self, names: Vec<String>) -> Result<()> {
        self.done(&Ask::After { names })
    }

    /// Says what of the disc is not there yet.
    pub fn queue(&mut self, queue: Queue) -> Result<()> {
        self.done(&Ask::Queue { queue })
    }

    /// How the game stands beside what is sent to it.
    pub fn watch(&mut self) -> Result<Wishes> {
        match self.call(&Ask::Watch)? {
            Answer::Game(wishes) => Ok(wishes),
            other => bail!("an answer that does not fit: {other:?}"),
        }
    }

    pub fn start(&mut self, how: Start) -> Result<()> {
        self.done(&Ask::Start { how })
    }

    pub fn quit(&mut self) -> Result<()> {
        self.done(&Ask::Quit)
    }

    pub fn unpair(&mut self) -> Result<()> {
        self.done(&Ask::Unpair)
    }

    /// The game's agent API over this connection from here on.
    pub fn agent(mut self) -> Result<(BufReader<Reads>, Writes, Ends)> {
        self.done(&Ask::Agent)?;
        Ok((self.reads, self.writes, self.ends))
    }

    /// The log from line `from` on, each line to `each` until it answers
    /// false or the app is gone.
    pub fn log(mut self, from: u64, mut each: impl FnMut(Line) -> bool) -> Result<()> {
        self.done(&Ask::Log { from })?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.reads.read_line(&mut line)? == 0 {
                return Ok(());
            }
            // An empty one only says that the device is still there.
            if !line.trim().is_empty() && !each(serde_json::from_str(&line)?) {
                return Ok(());
            }
        }
    }
}

/// The connection ended in the middle of a call. What went over is kept, and a
/// new connection goes on with it.
#[derive(Debug)]
pub struct Lost;

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the connection was lost")
    }
}

/// The device's disk has no room for more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full {
    /// How many bytes of files are on it.
    pub held: u64,
}

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "not enough storage: it holds {} bytes", self.held)
    }
}

impl std::error::Error for Full {}

/// The person stopped a copy.
#[derive(Debug)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped")
    }
}

impl std::error::Error for Stopped {}
