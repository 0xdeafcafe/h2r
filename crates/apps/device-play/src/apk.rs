//! Files added to an APK. It is a zip file, and `aapt2`, which makes it, adds
//! none of its own: `zip` is on no Windows.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use flate2::Compression;
use flate2::write::DeflateEncoder;

const LOCAL: [u8; 4] = *b"PK\x03\x04";
const CENTRAL: [u8; 4] = *b"PK\x01\x02";
const END: [u8; 4] = *b"PK\x05\x06";
/// 1 January 1980: the same files make the same APK.
const DAY: u16 = 0x21;

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the APK {why}"))
}

/// Adds each `(path in the APK, file)` to `apk`.
pub fn add(apk: &Path, files: &[(String, &Path)]) -> io::Result<()> {
    let mut zip = fs::read(apk)?;
    let end = zip
        .windows(4)
        .rposition(|w| w == END)
        .filter(|at| at + 22 <= zip.len())
        .ok_or_else(|| bad("has no end"))?;
    let short = |at: usize| u16::from_le_bytes([zip[at], zip[at + 1]]);
    let long = |at: usize| u32::from_le_bytes([zip[at], zip[at + 1], zip[at + 2], zip[at + 3]]);
    let mut count = short(end + 10);
    let (size, start) = (long(end + 12) as usize, long(end + 16) as usize);
    let mut central = zip
        .get(start..start + size)
        .ok_or_else(|| bad("is cut short"))?
        .to_vec();
    zip.truncate(start);
    for (path, file) in files {
        let bytes = fs::read(file)?;
        let mut crc = flate2::Crc::new();
        crc.update(&bytes);
        let mut packer = DeflateEncoder::new(Vec::new(), Compression::fast());
        packer.write_all(&bytes)?;
        let packed = packer.finish()?;
        let at = u32::try_from(zip.len()).map_err(|_| bad("is over 4 GB"))?;
        let mut head = Vec::new();
        for n in [20u16, 0, 8, 0, DAY] {
            head.extend(n.to_le_bytes());
        }
        let sized = |n: usize| u32::try_from(n).map_err(|_| bad("is over 4 GB"));
        for n in [crc.sum(), sized(packed.len())?, sized(bytes.len())?] {
            head.extend(n.to_le_bytes());
        }
        head.extend((path.len() as u16).to_le_bytes());
        head.extend([0; 2]);
        zip.extend(LOCAL);
        zip.extend(&head);
        zip.extend(path.as_bytes());
        zip.extend(&packed);
        central.extend(CENTRAL);
        central.extend(20u16.to_le_bytes());
        central.extend(&head);
        // No comment, the first disk, no attributes.
        central.extend([0; 10]);
        central.extend(at.to_le_bytes());
        central.extend(path.as_bytes());
        count += 1;
    }
    let start = u32::try_from(zip.len()).map_err(|_| bad("is over 4 GB"))?;
    zip.extend(&central);
    zip.extend(END);
    zip.extend([0; 4]);
    zip.extend(count.to_le_bytes());
    zip.extend(count.to_le_bytes());
    zip.extend((central.len() as u32).to_le_bytes());
    zip.extend(start.to_le_bytes());
    zip.extend([0; 2]);
    fs::write(apk, zip)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use flate2::read::DeflateDecoder;

    use super::*;
    use crate::temp::Temp;

    /// Every file of a zip, by its central directory.
    fn files(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let end = zip.len() - 22;
        assert_eq!(zip[end..end + 4], END);
        let long = |at: usize| u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) as usize;
        let short = |at: usize| u16::from_le_bytes([zip[at], zip[at + 1]]) as usize;
        let mut at = long(end + 16);
        (0..short(end + 10))
            .map(|_| {
                assert_eq!(zip[at..at + 4], CENTRAL);
                let (packed, size, name) = (long(at + 20), long(at + 24), short(at + 28));
                let path = String::from_utf8(zip[at + 46..at + 46 + name].to_vec()).unwrap();
                let local = long(at + 42);
                assert_eq!(zip[local..local + 4], LOCAL);
                assert_eq!(&zip[local + 30..local + 30 + name], path.as_bytes());
                let from = local + 30 + name;
                let mut bytes = Vec::new();
                DeflateDecoder::new(&zip[from..from + packed])
                    .read_to_end(&mut bytes)
                    .unwrap();
                assert_eq!(bytes.len(), size);
                let mut crc = flate2::Crc::new();
                crc.update(&bytes);
                assert_eq!(crc.sum() as usize, long(at + 16));
                at += 46 + name;
                (path, bytes)
            })
            .collect()
    }

    #[test]
    fn files_are_added_after_those_that_are_there() {
        let temp = Temp::new("apk");
        let apk = temp.0.join("a.apk");
        let mut empty = END.to_vec();
        empty.extend([0; 18]);
        fs::write(&apk, empty).unwrap();
        let (one, two) = (temp.0.join("one"), temp.0.join("two"));
        fs::write(&one, b"manifest").unwrap();
        fs::write(&two, vec![7; 100_000]).unwrap();
        add(&apk, &[("AndroidManifest.xml".into(), &one)]).unwrap();
        add(&apk, &[("lib/arm64-v8a/libh2quest.so".into(), &two)]).unwrap();
        let zip = fs::read(&apk).unwrap();
        assert!(zip.len() < 10_000, "it is packed");
        assert_eq!(
            files(&zip),
            [
                ("AndroidManifest.xml".to_owned(), b"manifest".to_vec()),
                ("lib/arm64-v8a/libh2quest.so".to_owned(), vec![7; 100_000]),
            ]
        );
        fs::write(&apk, b"no zip").unwrap();
        assert!(add(&apk, &[]).is_err());
    }
}
