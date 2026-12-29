//! Serve the fresh tag layout to package builders by offset, then publish
//! its structural bytes and individual resources. No contiguous map is needed.
use std::borrow::Cow;
use std::io;
use std::path::Path;

use content::patch::Overlay;
use content_hash::Hasher;
use map::build::{ResourceBuild, ResourcePart};
use tags::repo::skeleton::{Extent, Extents, Skeleton};
use vfs::raw_store::keep_all;

use crate::base::{Base, ReadShared};

/// Package readers seek independently across the same borrowed buffers.
pub(super) struct Source<'a> {
    len: u64,
    parts: Vec<ResourcePart<'a>>,
}

impl<'a> Source<'a> {
    pub(super) fn new(build: &'a ResourceBuild) -> Self {
        Self {
            len: build.layout.file_size.into(),
            parts: build.parts().collect(),
        }
    }
}

impl ReadShared for Source<'_> {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.len.saturating_sub(offset).min(buf.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        let first = self.parts.partition_point(|p| p.offset <= offset) - 1;
        let mut copied = 0;
        for part in &self.parts[first..] {
            let at = (offset + copied as u64 - part.offset) as usize;
            let take = (part.bytes.len() - at).min(n - copied);
            buf[copied..copied + take].copy_from_slice(&part.bytes[at..at + take]);
            copied += take;
            if copied == n {
                break;
            }
        }
        Ok(copied)
    }

    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if self.read_at(offset, buf)? != buf.len() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }
}

pub(super) struct Patch {
    pub overlay: Overlay,
    pub raw: Vec<(u64, u64)>,
}

/// Hash the logical file in order, with the same extent boundaries as an
/// offline export. The common path transfers the structural allocation. The
/// resources are written beside it ([`keep_all`]).
pub(super) fn image(
    build: ResourceBuild,
    patch: Option<Patch>,
    raw_root: &Path,
) -> Result<(Skeleton, Extents), String> {
    if let Some(patch) = patch {
        return keep_all(raw_root, |put| patched(&build, &patch, put));
    }
    let (mut skel, ext) = keep_all(raw_root, |put| {
        let (mut skel, mut ext) = empty(build.layout.file_size.into());
        let mut hash = Hasher::default();
        for part in build.parts() {
            hash.update(part.bytes);
            if part.raw {
                ext.extents.push(extent(part.offset, part.bytes.into(), put)?);
            } else {
                skel.ranges.push((part.offset, part.bytes.len() as u64));
            }
        }
        ext.file = hash.finish().to_string();
        Ok((skel, ext))
    })?;
    skel.bytes = build.into_structural();
    Ok((skel, ext))
}

/// Takes a resource to be kept, and gives its hash.
type Put<'p, 'a> = &'p mut dyn FnMut(Cow<'a, [u8]>) -> Result<String, String>;

fn extent<'a>(offset: u64, bytes: Cow<'a, [u8]>, put: Put<'_, 'a>) -> Result<Extent, String> {
    let len = bytes.len() as u64;
    Ok(Extent { offset, len, hash: put(bytes)? })
}

fn empty(len: u64) -> (Skeleton, Extents) {
    (Skeleton { len, ..Default::default() }, Extents { len, ..Default::default() })
}

/// Package builders pin the original prefix, then append their resources and
/// rebuild the index. Read only the structural gaps through the overlay. A
/// resource normally has a single owner.
fn patched<'a>(build: &'a ResourceBuild, patch: &'a Patch, put: Put<'_, 'a>) -> Result<(Skeleton, Extents), String> {
    let len = patch.overlay.len();
    let (mut skel, mut ext) = empty(len);
    let mut hash = Hasher::default();
    let source = Source::new(build);
    let mut base = Base::Shared(&source);
    let mut at = 0;
    let original = source
        .parts
        .iter()
        .filter(|p| p.raw)
        .map(|p| (p.offset, p.bytes.len() as u64, Some(p.bytes)));
    let added = patch
        .raw
        .iter()
        .filter(|&&(_, n)| n != 0)
        .map(|&(o, n)| (o, n, None));
    let runs = patch.overlay.runs();
    for (offset, n, original) in original.chain(added).chain([(len, 0, None)]) {
        let end = offset
            .checked_add(n)
            .filter(|&e| offset >= at && e <= len)
            .ok_or("package resource outside the level or overlapping its predecessor")?;
        if offset > at {
            let start = skel.bytes.len();
            skel.ranges.push((at, offset - at));
            skel.bytes.resize(start + (offset - at) as usize, 0);
            let gap = &mut skel.bytes[start..];
            let got = patch
                .overlay
                .read_at(&mut base, at, gap)
                .map_err(|e| e.to_string())?;
            if got != gap.len() {
                return Err("short read of a level's structural bytes".into());
            }
            hash.update(gap);
        }
        at = end;
        if n == 0 {
            continue;
        }
        let next = runs.get(runs.partition_point(|r| r.end() <= offset));
        let bytes: Cow<'a, [u8]> = match next {
            Some(r) if r.offset <= offset && r.end() >= end => {
                Cow::Borrowed(&r.bytes[(offset - r.offset) as usize..(end - r.offset) as usize])
            }
            _ if end <= patch.overlay.base_visible() && next.is_none_or(|r| r.offset >= end) => {
                Cow::Borrowed(original.ok_or("package resource missing from the overlay")?)
            }
            _ => {
                // A partial rewrite: this one resource, put together.
                let mut whole = vec![0; n as usize];
                let got = patch
                    .overlay
                    .read_at(&mut base, offset, &mut whole)
                    .map_err(|e| e.to_string())?;
                if got != whole.len() {
                    return Err("short read of a package resource".into());
                }
                Cow::Owned(whole)
            }
        };
        hash.update(&bytes);
        ext.extents.push(extent(offset, bytes, put)?);
    }
    ext.file = hash.finish().to_string();
    Ok((skel, ext))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level_tests::temp;
    use content_hash::Sha256;

    #[test]
    fn resources_span_seeks_and_partial_package_writes() {
        let root = temp("resource-overlay");
        let mut set = crate::tests::base();
        let id = set.add_raw(vec![7; 517], 0x200);
        set.add_raw(vec![8; 49], 0x1000);
        let (whole, layout) = set.build().unwrap();
        let start = u64::from(layout.raw[id.0]);
        let build = set.build_resources().unwrap();
        let source = Source::new(&build);
        let mut chunk = [0; 1500];
        source.read_exact_at(start - 1, &mut chunk).unwrap();
        assert_eq!(chunk, whole[start as usize - 1..start as usize - 1 + chunk.len()]);
        assert_eq!(source.read_at(source.len() - 2, &mut chunk).unwrap(), 2);
        assert!(source.read_exact_at(source.len() - 2, &mut chunk).is_err());
        assert_eq!(source.read_at(u64::MAX, &mut chunk).unwrap(), 0);

        let mut overlay = Overlay::new(source.len());
        overlay.write(start + 6, &[1, 2, 3]);
        let added = source.len() + 5;
        overlay.write(added, &[4, 5, 6]);
        let expected = overlay.materialise(whole);
        let mut raw: Vec<_> = build
            .parts()
            .filter(|p| p.raw)
            .map(|p| (p.offset, p.bytes.len() as u64))
            .collect();
        raw.push((added, 3));
        let split = crate::level::split(&expected, &Extents::default(), &raw, &mut |bytes| {
            Ok(Sha256::of(bytes).to_string())
        })
        .unwrap();
        let patch = Patch {
            overlay,
            raw: vec![(added, 3)],
        };
        assert_eq!(image(build, Some(patch), &root).unwrap(), split);
        std::fs::remove_dir_all(root).unwrap();
    }
}
