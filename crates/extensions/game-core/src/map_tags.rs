//! Singletons are selected by index order, before decoding. A broken first
//! tag can be repaired in place. Editing a duplicate cannot replace it.
use guest_layout::tags::{
    TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL, entry_layout as slot, index_layout,
};
pub(crate) use level_light::sky_tag_store::Entry;

pub type Read<'a> = &'a dyn Fn(u32, &mut [u8]) -> bool;

pub(crate) fn word(read: Read<'_>, at: u32) -> Option<u32> {
    let mut b = [0; 4];
    read(at, &mut b).then(|| u32::from_le_bytes(b))
}

pub(crate) fn select<const N: usize>(
    read: Read<'_>,
    groups: [u32; N],
) -> Result<([Option<Entry>; N], Vec<String>), String> {
    let index = word(read, TAG_INDEX_GLOBAL).ok_or("the tag index pointer does not read")?;
    let entries = word(read, TAG_ENTRIES_GLOBAL).ok_or("the tag entry pointer does not read")?;
    entries_of(read, index, entries, groups)
}

fn entries_of<const N: usize>(
    read: Read<'_>,
    index: u32,
    entries: u32,
    groups: [u32; N],
) -> Result<([Option<Entry>; N], Vec<String>), String> {
    if index == 0 || entries == 0 {
        return Err("no tag index: no map is loaded".into());
    }
    let count = word(
        read,
        index
            .checked_add(index_layout::TAG_COUNT)
            .ok_or("tag index address overflow")?,
    )
    .ok_or("the tag index header does not read")?;
    if count > 0x1_0000 {
        return Err(format!("the tag index has {count} slots: not an index"));
    }
    let mut selected: [Option<Entry>; N] = [None; N];
    let mut problems = Vec::new();
    for i in 0..count {
        let mut b = [0; slot::STRIDE as usize];
        let at = entries
            .checked_add(i * slot::STRIDE)
            .ok_or("tag entry address overflow")?;
        if !read(at, &mut b) {
            return Err(format!("tag entry {i} does not read"));
        }
        let w = |at: u32| u32::from_le_bytes(b[at as usize..][..4].try_into().unwrap());
        let group = w(slot::GROUP);
        let Some(k) = groups.iter().position(|&g| g == group) else {
            continue;
        };
        let (datum, address) = (w(slot::DATUM), w(slot::ADDRESS));
        if datum == u32::MAX || address == 0 {
            continue;
        }
        if let Some(first) = selected[k] {
            problems.push(format!(
                "a second {} tag {datum:#010x}: the first, {:#010x}, is the map's",
                map::FourCC(group.to_be_bytes()),
                first.datum
            ));
        } else {
            selected[k] = Some(Entry {
                datum,
                address,
                size: w(slot::SIZE),
            });
        }
    }
    Ok((selected, problems))
}
