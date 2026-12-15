//! Where a disc is read from: a file the native import opens by path, or
//! the browser's own file the page gave (`web-runtime`'s `extra` discs), read
//! in place through a shared block cache. Both open as an XDVDFS reader
//! with its own cursor, so each worker reads on its own.

use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use xiso::Xiso;

/// A byte stream that can be read and seeked from another thread.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// The reader of every disc, whatever it came from.
pub type Stream = BufReader<Box<dyn ReadSeek>>;

/// A disc to read.
#[derive(Clone)]
pub enum DiscRef {
    /// A file, opened through `hostfs`.
    Path(PathBuf),
    /// The bytes of a file the host reads in place: a name for messages and
    /// the reader.
    Reader {
        /// What messages call the disc.
        label: String,
        /// Positioned reads.
        reader: Arc<dyn vfs::ReadAt + Send + Sync>,
    },
}

impl DiscRef {
    /// The disc as named in a message.
    pub fn label(&self) -> String {
        match self {
            DiscRef::Path(p) => p.display().to_string(),
            DiscRef::Reader { label, .. } => label.clone(),
        }
    }

    /// The file's path, when the disc is one.
    pub fn path(&self) -> Option<&Path> {
        match self {
            DiscRef::Path(p) => Some(p),
            DiscRef::Reader { .. } => None,
        }
    }

    /// A new byte stream over the whole disc, its cursor at the start.
    pub fn stream(&self) -> io::Result<Stream> {
        let inner: Box<dyn ReadSeek> = match self {
            DiscRef::Path(p) => Box::new(hostfs::File::open(p)?),
            DiscRef::Reader { reader, .. } => {
                Box::new(vfs::StreamFile::whole(Arc::clone(reader)).reader())
            }
        };
        Ok(BufReader::new(inner))
    }

    /// A new XDVDFS reader over the disc.
    pub fn open(&self) -> Result<Xiso<Stream>, DiscError> {
        let stream = self.stream().map_err(|e| DiscError::Open(self.label(), e))?;
        Xiso::open(stream).map_err(|e| DiscError::Xiso(self.label(), e.to_string()))
    }
}

/// A disc that did not open.
#[derive(Debug, thiserror::Error)]
pub enum DiscError {
    /// The file or reader could not be opened.
    #[error("opening {0}: {1}")]
    Open(String, io::Error),
    /// The bytes are not an XDVDFS disc.
    #[error("{0}: {1}")]
    Xiso(String, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bytes(Vec<u8>);
    impl vfs::ReadAt for Bytes {
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let at = (offset as usize).min(self.0.len());
            let n = buf.len().min(self.0.len() - at);
            buf[..n].copy_from_slice(&self.0[at..at + n]);
            Ok(n)
        }
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
    }

    #[test]
    fn a_reader_disc_streams_its_bytes_from_the_start_each_time() {
        let disc = DiscRef::Reader {
            label: "Halo 1 disc".into(),
            reader: Arc::new(Bytes((0..=255).collect())),
        };
        for _ in 0..2 {
            let mut s = disc.stream().unwrap();
            let mut four = [0u8; 4];
            s.seek(io::SeekFrom::Start(10)).unwrap();
            s.read_exact(&mut four).unwrap();
            assert_eq!(four, [10, 11, 12, 13]);
        }
        assert_eq!(disc.label(), "Halo 1 disc");
        assert!(disc.path().is_none());
    }

    #[test]
    fn bytes_that_are_not_a_disc_are_a_named_error() {
        let disc = DiscRef::Reader {
            label: "Halo 1 disc".into(),
            reader: Arc::new(Bytes(vec![0; 64])),
        };
        let e = disc.open().err().expect("not a disc").to_string();
        assert!(e.starts_with("Halo 1 disc: "), "{e}");
    }
}
