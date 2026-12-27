//! Files only this user may read: the pairing keys, and what a transfer
//! stages. Unix asks for the modes. Windows has none: the folders these go
//! in are inside the user's profile, whose access list is the user's alone,
//! and a new file takes its folder's.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

/// Makes a folder for this user alone. It must not be there yet.
pub fn new_dir(path: &Path) -> io::Result<()> {
    dir_builder().create(path)
}

/// Makes a folder for this user alone, and the ones above it.
pub fn dir(path: &Path) -> Result<()> {
    dir_builder()
        .recursive(true)
        .create(path)
        .with_context(|| format!("creating {}", path.display()))
}

#[cfg_attr(not(unix), allow(unused_mut))]
fn dir_builder() -> DirBuilder {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// Makes a file for this user alone, to read and write. It must not be
/// there yet, not even as a link.
pub fn new_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// How many names the file at `path` has. A link is not followed.
pub fn links(path: &Path) -> io::Result<u64> {
    #[cfg(unix)]
    {
        Ok(std::os::unix::fs::MetadataExt::nlink(&fs::symlink_metadata(path)?))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, GetFileInformationByHandle,
        };

        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        // SAFETY: a zeroed record is a valid one, which the call fills in.
        let mut about: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is the open file's, and `about` outlives the call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut about) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(about.nNumberOfLinks.into())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Reads a private file, `None` when it isn't there. Anything but a regular
/// file, and on Unix one others may read, is refused.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(
        &mut options,
        windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
    );
    let mut input = match options.open(path) {
        Ok(input) => input,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("opening {}", path.display())),
    };
    let meta = input.metadata()?;
    #[cfg(unix)]
    ensure!(
        meta.is_file() && std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777 == 0o600,
        "{} must be a regular file with mode 0600",
        path.display()
    );
    #[cfg(not(unix))]
    ensure!(meta.is_file(), "{} must be a regular file", path.display());
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// Writes a private file whole, in place of the one there.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    PendingWrite::new(path, bytes)?.publish()
}

/// A private file written beside its place, which [`Self::publish`] puts
/// there. Dropped before that, it leaves nothing.
pub struct PendingWrite {
    dest: PathBuf,
    temp: PathBuf,
}

impl PendingWrite {
    pub fn new(dest: &Path, bytes: &[u8]) -> Result<Self> {
        let suffix = crate::proto::to_hex(&crate::lan::random::<16>()?);
        let temp = dest.with_extension(format!("tmp-{suffix}"));
        let mut output = new_file(&temp).with_context(|| format!("creating {}", temp.display()))?;
        let pending = Self {
            dest: dest.into(),
            temp,
        };
        // The mode asked for is less the umask.
        #[cfg(unix)]
        output.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        output.write_all(bytes)?;
        output.sync_all()?;
        Ok(pending)
    }

    pub fn publish(self) -> Result<()> {
        fs::rename(&self.temp, &self.dest).with_context(|| format!("writing {}", self.dest.display()))
    }
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
    }
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    read(path)?
        .map(|bytes| serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display())))
        .transpose()
}

pub fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    write(path, &serde_json::to_vec(value)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_file_is_written_whole_and_a_link_to_one_is_not_read() {
        let root = std::env::temp_dir().join(live_proto::sign::random_id());
        new_dir(&root).unwrap();
        assert!(new_dir(&root).is_err());
        dir(&root).unwrap();
        let path = root.join("key.json");
        assert_eq!(read_json::<u32>(&path).unwrap(), None);
        write_json(&path, &7).unwrap();
        write_json(&path, &8).unwrap();
        assert_eq!(read_json::<u32>(&path).unwrap(), Some(8));
        // One dropped before it is published leaves the last one there.
        drop(PendingWrite::new(&path, b"9").unwrap());
        assert_eq!(read(&path).unwrap().unwrap(), b"8");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(new_file(&path).is_err());

        assert_eq!(links(&path).unwrap(), 1);
        fs::hard_link(&path, root.join("again")).unwrap();
        assert_eq!(links(&path).unwrap(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::os::unix::fs::symlink(&path, root.join("link")).unwrap();
            assert!(read(&root.join("link")).is_err());
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(read(&path).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
