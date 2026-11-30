//! The hard disk's contents as one blob the page keeps between visits
//! (OPFS or IndexedDB) and hands back at the next start: every directory
//! and file of every partition, parents first.
//!
//! ```text
//! magic    "H2RS"
//! version  u32 (1)
//! count    u32
//! entry    partition u8 (1..=5), kind u8 (0 directory, 1 file),
//!          path u32 length + bytes (UTF-8, backslashes),
//!          file only: data u32 length + bytes
//! ```
//!
//! Little-endian throughout. Timestamps are not kept.

pub const MAGIC: [u8; 4] = *b"H2RS";
pub const VERSION: u32 = 1;

/// One directory (`data: None`) or file on partition `partition`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub partition: u8,
    pub path: String,
    pub data: Option<Vec<u8>>,
}

/// The blob for `entries`, in their order.
pub fn encode<'a>(entries: impl IntoIterator<Item = (u8, &'a str, Option<&'a [u8]>)>) -> Vec<u8> {
    // Sized first: a growing buffer would hold up to twice the blob at once.
    let entries: Vec<_> = entries.into_iter().collect();
    let size = 12 + entries.iter().map(|(_, path, data)| 6 + path.len() + data.map_or(0, |d| 4 + d.len())).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let mut count = 0u32;
    for (partition, path, data) in entries {
        out.push(partition);
        out.push(u8::from(data.is_some()));
        out.extend_from_slice(&(path.len() as u32).to_le_bytes());
        out.extend_from_slice(path.as_bytes());
        if let Some(data) = data {
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(data);
        }
        count += 1;
    }
    out[8..12].copy_from_slice(&count.to_le_bytes());
    out
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("store: truncated".into());
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

/// The entries in `bytes`, refusing anything [`encode`] would not write.
pub fn decode(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut c = Cursor(bytes);
    if c.take(4)? != MAGIC {
        return Err("store: not a saved hard disk".into());
    }
    let version = c.u32()?;
    if version != VERSION {
        return Err(format!("store: version {version}, expected {VERSION}"));
    }
    let count = c.u32()?;
    let mut entries = Vec::new();
    for _ in 0..count {
        let partition = c.u8()?;
        if !(1..=5).contains(&partition) {
            return Err(format!("store: partition {partition}"));
        }
        let kind = c.u8()?;
        let path = std::str::from_utf8(c.bytes()?)
            .map_err(|_| "store: a path is not UTF-8".to_owned())?
            .to_owned();
        let data = match kind {
            0 => None,
            1 => Some(c.bytes()?.to_vec()),
            k => return Err(format!("store: entry kind {k}")),
        };
        entries.push(Entry { partition, path, data });
    }
    if !c.0.is_empty() {
        return Err("store: bytes after the last entry".into());
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hard_disk_round_trips_and_damage_is_refused() {
        let blob = encode([
            (1, "UDATA", None),
            (1, "UDATA\\4d530064", None),
            (1, "UDATA\\4d530064\\save", Some(&b"abc"[..])),
            (5, "cache.bin", Some(&[][..])),
        ]);
        let entries = decode(&blob).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[2], Entry { partition: 1, path: "UDATA\\4d530064\\save".into(), data: Some(b"abc".to_vec()) });
        assert_eq!(entries[3].data.as_deref(), Some(&[][..]));
        assert_eq!(decode(&encode([])).unwrap(), []);
        assert!(decode(&blob[..blob.len() - 1]).is_err());
        let mut longer = blob.clone();
        longer.push(0);
        assert!(decode(&longer).is_err());
        let mut bad = blob;
        bad[12] = 9;
        assert!(decode(&bad).is_err());
        assert!(decode(b"nope").is_err());
    }
}
