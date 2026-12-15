//! A tag's own serialization: the framing of a tag's `.ubulk` payload.
//!
//! A tag asset's bulk chunk is the game's tag data, framed by its registry:
//!
//! ```text
//! 0x00  32 bytes of lead
//! 0x20  u32 1, u32 2, u32 -1
//! 0x2C  the tag group code, byte-reversed ("rncs" is scnr, "psbs" is sbsp)
//! 0x30  the tag definition's version (scenario 2, structure bsp 5)
//! 0x34  magics and metadata: a checksum, BLAM-family words, block counts
//! 0xA0  section records: [4-byte magic, u32, u32]; "str*" names the string
//!       table, "x+zs" ends it
//! then  the string table: NUL-terminated names of enums, fields, flags
//! then  the offset directory and the tag's records, keyed by the string
//!       table's names
//! ```
//!
//! The framing names the tag and its vocabulary; the records' walk per the
//! registry's block layouts is the conversion lane's next step.

use crate::Error;

/// A tag's framing: its group, version and string table.
#[derive(Debug)]
pub struct TagFraming {
    /// The tag group code, corrected to readable order (`scnr`, `sbsp`).
    pub group: [u8; 4],
    /// The tag definition's version.
    pub version: u32,
    /// The string table's names, in order.
    pub strings: Vec<String>,
    /// The metadata words between the version and the string table, raw.
    pub meta: Vec<u32>,
}

fn u32at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

const STR_MAGIC: &[u8; 4] = b"*rts";
const END_MAGIC: &[u8; 4] = b"x+zs";

fn find(b: &[u8], magic: &[u8; 4], from: usize, to: usize) -> Option<usize> {
    b[from..to]
        .windows(4)
        .position(|w| w == magic)
        .map(|p| p + from)
}

impl TagFraming {
    /// Reads a tag payload's framing. `payload` is the `.ubulk` chunk's
    /// bytes.
    pub fn read(payload: &[u8]) -> Result<TagFraming, Error> {
        if payload.len() < 0x44 {
            return Err(Error::Truncated("tag payload shorter than its header"));
        }
        if u32at(payload, 0x24) != 1
            || u32at(payload, 0x28) != 2
            || u32at(payload, 0x2C) != u32::MAX
        {
            return Err(Error::Format("not a tag payload: bad lead words"));
        }
        let mut group = [0u8; 4];
        group.copy_from_slice(&payload[0x30..0x34]);
        group.reverse(); // stored byte-reversed
        let version = u32at(payload, 0x34);

        // The string table sits between the "str*" record and the "x+zs"
        // magic. Both live in the metadata head.
        let head_end = payload.len().min(0x1000);
        let Some(str_at) = find(payload, STR_MAGIC, 0x30, head_end) else {
            return Err(Error::Format("tag payload with no string table"));
        };
        let strings_start = str_at + 12; // magic, then two words
        if strings_start > payload.len() {
            return Err(Error::Truncated("string table past the payload"));
        }
        let Some(end_at) = find(payload, END_MAGIC, strings_start, payload.len()) else {
            return Err(Error::Format("tag string table does not end"));
        };
        let mut strings = Vec::new();
        let mut p = strings_start;
        while p < end_at {
            let end = payload[p..end_at]
                .iter()
                .position(|&b| b == 0)
                .map(|n| p + n)
                .unwrap_or(end_at);
            strings.push(String::from_utf8_lossy(&payload[p..end]).into_owned());
            p = end + 1;
        }

        // The metadata words, from after the version to the string table.
        let mut meta = Vec::new();
        let mut q = 0x34;
        while q + 4 <= str_at {
            meta.push(u32at(payload, q));
            q += 4;
        }

        Ok(TagFraming { group, version, strings, meta })
    }

    /// The framing's group code as text, if it is printable.
    pub fn group_name(&self) -> String {
        String::from_utf8_lossy(&self.group)
            .chars()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .collect()
    }
}
