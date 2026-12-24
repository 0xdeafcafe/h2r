//! Conservative raw reference checks for speculative function starts.
//! Only the diagnostics and image audits use these counts. The keep
//! walk depends on its declared image-specific audit and graph.
use std::collections::{BTreeMap, HashSet};
use xbe::Xbe;

#[derive(Debug, Default)]
pub struct Hits {
    pub words: usize,
    pub branches: usize,
}

/// Count unaligned words anywhere in the file and relative transfers in
/// executable sections. An entry can start in padding before the actual
/// dispatch target. For interior instruction starts only count transfers
/// from outside the body. Fall-through and computed targets still need review.
pub fn scan(
    x: &Xbe<'_>,
    analysis: &crate::Analysis,
    entries: impl IntoIterator<Item = u32>,
) -> xbe::Result<BTreeMap<u32, Hits>> {
    let gaps: HashSet<_> = entries.into_iter().collect();
    let mut hits = BTreeMap::<u32, Hits>::new();
    let claim = |pc| analysis.claim(pc);
    for w in x.data().windows(4) {
        let target = u32::from_le_bytes(w.try_into().unwrap());
        if let Some(entry) = referenced(&gaps, target, None, claim) {
            hits.entry(entry).or_default().words += 1;
        }
    }
    for section in x.sections.iter().filter(|s| s.flags.executable()) {
        branches(x.section_bytes(section)?, section.va, |from, target| {
            if let Some(entry) = referenced(&gaps, target, Some(from), claim) {
                hits.entry(entry).or_default().branches += 1;
            }
        });
    }
    Ok(hits)
}

fn referenced(
    gaps: &HashSet<u32>,
    target: u32,
    from: Option<u32>,
    claim: impl Fn(u32) -> Option<(char, Option<u32>)>,
) -> Option<u32> {
    if gaps.contains(&target) {
        return Some(target);
    }
    let ('I', Some(entry)) = claim(target)? else { return None };
    // Scanning every byte also sees apparent short branches in operands.
    // Bytes in this same body cannot be evidence of an outside caller.
    if let Some((_, Some(source))) = from.and_then(claim)
        && source == entry
    {
        return None;
    }
    gaps.contains(&entry).then_some(entry)
}

// Deliberately include unaligned instructions and embedded data. A hit
// outside the known CFG is a reason to inspect the site.
fn branches(code: &[u8], base: u32, mut hit: impl FnMut(u32, u32)) {
    for (i, w) in code.windows(2).enumerate() {
        if matches!(w[0], 0xeb | 0x70..=0x7f | 0xe0..=0xe3) {
            let next = base.wrapping_add(i as u32).wrapping_add(2);
            hit(next.wrapping_sub(2), next.wrapping_add_signed(i32::from(w[1] as i8)));
        }
    }
    for (i, w) in code.windows(5).enumerate() {
        let conditional = i > 0 && code[i - 1] == 0x0f && (0x80..=0x8f).contains(&w[0]);
        if conditional || matches!(w[0], 0xe8 | 0xe9) {
            let next = base.wrapping_add(i as u32).wrapping_add(5);
            let len = if conditional { 6 } else { 5 };
            hit(next.wrapping_sub(len), next.wrapping_add(u32::from_le_bytes(w[1..].try_into().unwrap())));
        }
    }
}

#[test]
fn branches_include_negative_offsets_and_conditionals() {
    let mut hits = vec![];
    branches(
        &[0x90, 0xe8, 0xfa, 0xff, 0xff, 0xff, 0x0f, 0x84, 1, 0, 0, 0],
        100,
        |from, to| hits.push((from, to)),
    );
    assert_eq!(hits, [(101, 100), (106, 113)]);
    hits.clear();
    branches(&[0x75, 0x7f, 0xe2, 0xfc, 0xeb, 0x80], 200, |from, to| hits.push((from, to)));
    // The 0x7f displacement can itself be a conditional jump.
    assert_eq!(hits, [(200, 329), (201, 173), (202, 200), (204, 78)]);
}

#[test]
fn a_table_or_external_branch_can_enter_after_padding() {
    let gaps = HashSet::from([100]);
    let owner = |pc| match pc {
        100 | 102 | 104 => Some(('I', Some(100))),
        103 => Some(('i', Some(100))),
        200 => Some(('I', Some(200))),
        _ => None,
    };
    assert_eq!(referenced(&gaps, 102, None, owner), Some(100));
    assert_eq!(referenced(&gaps, 102, Some(200), owner), Some(100));
    assert_eq!(referenced(&gaps, 102, Some(104), owner), None);
    assert_eq!(referenced(&gaps, 102, Some(103), owner), None);
    assert_eq!(referenced(&gaps, 103, None, owner), None);
    assert_eq!(referenced(&gaps, 100, None, owner), Some(100));
}
