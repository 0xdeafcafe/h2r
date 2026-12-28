//! Pictures that go to a program and that come from its tools. The ones that
//! come are kept as files beside the conversation, so that it has them when it
//! is opened again.

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// The largest picture that is sent or kept.
const MAX_BYTES: u64 = 10 * 1024 * 1024;

/// Never put a local texture pack on the wire, even as a file name or
/// through a link outside the pack. Check again when a queued message runs.
pub(super) fn attachment(app: &crate::app::App, path: &Path) -> Result<(), String> {
    use crate::asset_maker::references::{Media, Send, access};
    let pack = app.data_root().join(texture_upscale::DIR);
    if path.starts_with(&pack) || matches!((pack.canonicalize(), path.canonicalize()), (Ok(dir), Ok(file)) if file.starts_with(&dir)) {
        return Err("Upscaled textures stay on this computer".into());
    }
    if !is_picture(path) {
        return Ok(());
    }
    let missing = || "The picture could not be opened. Remove it or pick it again.".to_owned();
    let path = path.canonicalize().map_err(|_| missing())?;
    if path.metadata().map_err(|_| missing())?.len() > MAX_BYTES {
        return Err("Pick a picture under 10 MB".into());
    }
    let bytes = std::fs::read(&path).map_err(|_| missing())?;
    access(app.picture_file_origin(&path), &bytes, Media::Picture, Send::Api)
        .map(|_| ())
        .map_err(|_| "This picture stays on this computer. To use it as a reference, pick it in Studio and press Make.".into())
}

/// The kinds both programs take, by their first bytes.
fn kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => ("image/png", "png"),
        [0xff, 0xd8, 0xff, ..] => ("image/jpeg", "jpg"),
        [b'G', b'I', b'F', b'8', ..] => ("image/gif", "gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ("image/webp", "webp"),
        _ => return None,
    })
}

/// Whether a file dropped on the box goes as a picture, by its name.
pub(super) fn is_picture(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")
}

/// `path` as a message has it: its type, and its bytes in base64.
pub(super) fn read(path: &Path) -> Result<(&'static str, String), String> {
    let name = path.display();
    let size = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?.len();
    if size > MAX_BYTES {
        return Err(format!("{name} is over 10 MB, which is more than a message takes"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    let (kind, _) = kind(&bytes).ok_or_else(|| format!("{name} is not a PNG, JPEG, GIF or WebP picture"))?;
    Ok((kind, STANDARD.encode(bytes)))
}

/// Keeps the pictures tool `id` gave in `dir`. One that is no picture, or
/// cannot be written, is left out.
pub(super) fn keep_all(dir: &Path, id: &str, pictures: Vec<(String, String)>) -> Vec<PathBuf> {
    let name: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(64).collect();
    let mut kept = Vec::new();
    for (n, (_, data)) in pictures.into_iter().enumerate() {
        let Ok(bytes) = STANDARD.decode(data) else { continue };
        let Some((_, ext)) = kind(&bytes).filter(|_| bytes.len() as u64 <= MAX_BYTES) else { continue };
        let path = dir.join(format!("{name}-{n}.{ext}"));
        if std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, bytes)).is_ok() {
            kept.push(path);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tools_picture_is_kept_under_its_name_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let given = vec![("image/png".to_owned(), STANDARD.encode(&png)), ("image/png".to_owned(), STANDARD.encode("text"))];
        let kept = keep_all(dir.path(), "../t1", given);
        assert_eq!(kept, [dir.path().join("t1-0.png")], "what is no picture is left out, and no name leaves the folder");
        assert_eq!(read(&kept[0]).unwrap(), ("image/png", STANDARD.encode(&png)));
        assert!(is_picture(Path::new("A.PNG")) && !is_picture(Path::new("notes.txt")));
    }
}
