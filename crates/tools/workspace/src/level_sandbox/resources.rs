//! Serve the fresh tag layout to package builders by offset, then publish
//! its structural bytes and individual resources. No contiguous map is needed.
use std::io;
use std::path::Path;

use content::patch::Overlay;
use content_hash::Hasher;
use map::build::{ResourceBuild, ResourcePart};
use tags::repo::skeleton::{Extent, Extents, Skeleton};

use crate::base::{Base, ReadShared};
use crate::level::put_raw;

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
/// offline export. The common path transfers the structural allocation.
pub(super) fn image(
    build: ResourceBuild,
    patch: Option<Patch>,
    raw_root: &Path,
) -> Result<(Skeleton, Extents), String> {
    let len = patch
        .as_ref()
        .map_or(u64::from(build.layout.file_size), |p| p.overlay.len());
    let mut skel = Skeleton {
        len,
        ..Default::default()
    };
    let mut ext = Extents {
        len,
        ..Default::default()
    };
    let mut hash = Hasher::default();
    let mut resource = |offset, bytes: &[u8]| -> Result<(), String> {
        ext.extents.push(Extent {
            offset,
            len: bytes.len() as u64,
            hash: put_raw(raw_root, bytes)?,
        });
        Ok(())
    };
    if let Some(patch) = patch {
        // Package builders pin the original prefix, then append their
        // resources and rebuild the index. Read only the structural gaps
        // through the overlay. A resource normally has a single owner.
        let source = Source::new(&build);
        let mut base = Base::Shared(&source);
        let mut at = 0;
        let original = source
            .parts
            .iter()
            .filter(|p| p.raw)
            .map(|p| (p.offset, p.bytes.len() as u64, Some(p.bytes)));
        let added = patch
            .raw
            .into_iter()
            .filter(|&(_, n)| n != 0)
            .map(|(o, n)| (o, n, None));
        let runs = patch.overlay.runs();
        let mut scratch = Vec::new();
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
            if n != 0 {
                let next = runs.get(runs.partition_point(|r| r.end() <= offset));
                let bytes: &[u8] = match next {
                    Some(r) if r.offset <= offset && r.end() >= end => {
                        &r.bytes[(offset - r.offset) as usize..(end - r.offset) as usize]
                    }
                    _ if end <= patch.overlay.base_visible() && next.is_none_or(|r| r.offset >= end) => {
                        original.ok_or("package resource missing from the overlay")?
                    }
                    _ => {
                        // A partial rewrite needs at most this one resource.
                        scratch.resize(n as usize, 0);
                        let got = patch
                            .overlay
                            .read_at(&mut base, offset, &mut scratch)
                            .map_err(|e| e.to_string())?;
                        if got != scratch.len() {
                            return Err("short read of a package resource".into());
                        }
                        &scratch
                    }
                };
                resource(offset, bytes)?;
                hash.update(bytes);
            }
            at = end;
        }
    } else {
        for part in build.parts() {
            if part.raw {
                resource(part.offset, part.bytes)?;
            } else {
                skel.ranges.push((part.offset, part.bytes.len() as u64));
            }
            hash.update(part.bytes);
        }
        skel.bytes = build.into_structural();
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
