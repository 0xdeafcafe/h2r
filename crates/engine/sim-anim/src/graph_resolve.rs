//! Clip dependencies used by the animation graph preload. A graph owns the
//! links and resource indices. Resource residency is sampled by the caller at
//! each candidate, and a walk ends before the first cache request.

/// Size of an animation element in the graph's animation block.
pub const CLIP_BYTES: usize = 0x6c;

struct ClipLink {
    next: i16,
    external: bool,
    resource: u32,
}

/// Only the fields used by the dependency walk, in clip index order.
pub struct Dependencies(Box<[ClipLink]>);

#[derive(Debug, PartialEq, Eq)]
pub enum Preload {
    End { clip: usize },
    Request { from: usize, resource: u32, active: u8 },
}

impl Dependencies {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if !bytes.len().is_multiple_of(CLIP_BYTES) {
            return None;
        }
        Some(Self(bytes.chunks_exact(CLIP_BYTES).map(|record| ClipLink {
            next: i16::from_le_bytes([record[0x32], record[0x33]]),
            external: record[0x16] & 0x10 != 0,
            resource: u32::from_le_bytes(record[0x24..0x28].try_into().unwrap()),
        }).collect()))
    }

    /// The first request has already run. After a chain request the caller
    /// reloads the link at `start` before testing any further dependencies.
    /// An out-of-block link or an unproductive cycle uses the guest path.
    pub fn preload(
        &self,
        start: usize,
        after_chain_request: bool,
        mut active: impl FnMut(u32) -> Option<u8>,
    ) -> Option<Preload> {
        let mut clip = start;
        if after_chain_request {
            clip = usize::try_from(self.0.get(clip)?.next).ok()?;
        }
        for _ in 0..self.0.len() {
            let next = self.0.get(clip)?.next;
            if next == -1 {
                return Some(Preload::End { clip });
            }
            let target = usize::try_from(next).ok()?;
            let link = self.0.get(target)?;
            if link.external {
                let active = active(link.resource)?;
                if active != 0 {
                    return Some(Preload::Request { from: clip, resource: link.resource, active });
                }
            }
            clip = target;
        }
        None
    }
}

/// The tag table's global (`4e3b44`): entries of 16 bytes, the tag's
/// address at `+8`.
const TAG_ENTRIES: u32 = 0x004e_3b44;
/// A graph definition's clip block (`+30`), its parent count (`+4c`) and
/// parent records (`+50`, 32 bytes each, the parent graph's tag at `+4`).
const CLIPS: u32 = 0x30;
const PARENT_COUNT: u32 = 0x4c;
const PARENTS: u32 = 0x50;
const NONE: u16 = u16::MAX;

/// What the clip lookup `1daea0` reads and calls: guest words and the
/// resource preload `1dd9d0`, the graph preload (`edx` the definition,
/// the key on the stack).
pub trait ElementHost {
    fn u32(&self, at: u32) -> u32;
    fn preload(&mut self, definition: u32, key: u32) -> impl std::future::Future<Output = ()> + Send;
}

/// `1daea0 (edx: definition, key: stack 0) -> eax; ret 4`: the clip
/// element a key names in a graph definition, or 0. The key's high word is
/// the clip's index (none: 0) and its low word the parent graph's index
/// (none: the definition itself; out of the parent count: no graph, so the
/// clip block is read at the null graph's `+30`, as retail does). A found
/// element is preloaded (`1dd9d0`, which gates itself) before it is
/// answered.
pub async fn element<H: ElementHost>(h: &mut H, definition: u32, key: u32) -> u32 {
    let clip = (key >> 16) as u16;
    if clip == NONE {
        return 0;
    }
    let parent = key as u16;
    let graph = if parent == NONE {
        definition
    } else {
        let index = i32::from(parent as i16);
        let count = h.u32(definition.wrapping_add(PARENT_COUNT)) as i32;
        let mut graph = 0;
        if index < count {
            let records = h.u32(definition.wrapping_add(PARENTS));
            let tag = h.u32(records.wrapping_add((index as u32) << 5).wrapping_add(4));
            if tag != u32::MAX {
                let entries = h.u32(TAG_ENTRIES);
                graph = h.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8));
            }
        }
        graph
    };
    let element = h.u32(graph.wrapping_add(CLIPS)).wrapping_add((i32::from(clip as i16) as u32).wrapping_mul(CLIP_BYTES as u32));
    if element != 0 {
        h.preload(definition, key).await;
    }
    element
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_the_first_active_resource_and_resumes_through_the_live_link() {
        let mut bytes = vec![0; 4 * CLIP_BYTES];
        for (row, (next, resource)) in bytes.chunks_exact_mut(CLIP_BYTES)
            .zip([(1_i16, None), (2, Some(5_u32)), (3, Some(8)), (-1, None)])
        {
            row[0x32..0x34].copy_from_slice(&next.to_le_bytes());
            if let Some(index) = resource {
                row[0x16] = 0x10;
                row[0x24..0x28].copy_from_slice(&index.to_le_bytes());
            }
        }
        let table = Dependencies::decode(&bytes).unwrap();
        let mut calls = Vec::new();
        assert_eq!(table.preload(0, false, |index| {
            calls.push(index);
            Some(if index == 8 { 0x84 } else { 0 })
        }), Some(Preload::Request { from: 1, resource: 8, active: 0x84 }));
        assert_eq!(calls, [5, 8]);
        // A cache callback edits clip 1 to point straight at the last clip.
        bytes[CLIP_BYTES + 0x32..CLIP_BYTES + 0x34].copy_from_slice(&3_i16.to_le_bytes());
        let changed = Dependencies::decode(&bytes).unwrap();
        assert_eq!(changed.preload(1, true, |_| panic!("unexpected request")), Some(Preload::End { clip: 3 }));
    }

    #[test]
    fn declines_cycles_and_invalid_signed_indices() {
        for next in [0_i16, -2, i16::MAX] {
            let mut row = [0; CLIP_BYTES];
            row[0x32..0x34].copy_from_slice(&next.to_le_bytes());
            let table = Dependencies::decode(&row).unwrap();
            assert_eq!(table.preload(0, false, |_| None), None);
        }
    }

    struct Fake {
        words: std::collections::HashMap<u32, u32>,
        preloads: Vec<(u32, u32)>,
    }

    impl ElementHost for Fake {
        fn u32(&self, at: u32) -> u32 {
            *self.words.get(&at).unwrap_or_else(|| panic!("read {at:#x}"))
        }
        async fn preload(&mut self, definition: u32, key: u32) {
            self.preloads.push((definition, key));
        }
    }

    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => v,
            std::task::Poll::Pending => panic!("pending"),
        }
    }

    #[test]
    fn the_element_comes_from_the_definition_or_its_parent_and_is_preloaded() {
        let mut f = Fake { words: Default::default(), preloads: Vec::new() };
        f.words.insert(0x1000 + 0x30, 0x9000);
        f.words.insert(0x1000 + 0x4c, 2);
        f.words.insert(0x1000 + 0x50, 0x2000);
        f.words.insert(0x2000 + 32 + 4, 0xe000_0003);
        f.words.insert(TAG_ENTRIES, 0x3000);
        f.words.insert(0x3000 + 3 * 16 + 8, 0x4000);
        f.words.insert(0x4000 + 0x30, 0x7000);
        // No clip: 0, no preload.
        assert_eq!(block_on(element(&mut f, 0x1000, 0xffff_0000)), 0);
        // Own clip 2.
        assert_eq!(block_on(element(&mut f, 0x1000, 0x0002_ffff)), 0x9000 + 2 * 0x6c);
        // Clip 1 of parent 1.
        assert_eq!(block_on(element(&mut f, 0x1000, 0x0001_0001)), 0x7000 + 0x6c);
        assert_eq!(f.preloads, [(0x1000, 0x0002_ffff), (0x1000, 0x0001_0001)]);
    }
}
