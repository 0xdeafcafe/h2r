//! Moving around a game type script (docs/apps/studio/guide/editor-guide.md,
//! "Game type scripts"): the outline from the language's document symbols
//! (`rules::ide::symbols`), its search, where the cursor is in it, and the
//! next problem. Plain data; `ui::screens::game_type` draws it.

use rules::ide::{self, Symbol};

use super::{Problem, byte_at};

/// One name of the outline, flattened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub detail: String,
    /// How deep under the script's own items.
    pub depth: usize,
    /// Where a jump puts the cursor.
    pub at: usize,
    /// The bytes it covers.
    pub range: (usize, usize),
}

/// The script's outline in the order of the text, each item's members
/// under it.
pub fn items(text: &str) -> Vec<Item> {
    fn walk(text: &str, symbols: Vec<Symbol>, depth: usize, out: &mut Vec<Item>) {
        for s in symbols {
            out.push(Item {
                name: s.name,
                detail: s.detail,
                depth,
                at: byte_at(text, s.selection_range.start),
                range: (byte_at(text, s.range.start), byte_at(text, s.range.end)),
            });
            walk(text, s.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(text, ide::symbols(text), 0, &mut out);
    out
}

/// The indices of the items whose name or detail holds `query`, any case,
/// with the items each is under; all of them for an empty query.
pub fn matching(items: &[Item], query: &str) -> Vec<usize> {
    let want = query.trim().to_lowercase();
    if want.is_empty() {
        return (0..items.len()).collect();
    }
    let mut keep = vec![false; items.len()];
    for (i, s) in items.iter().enumerate() {
        if s.name.to_lowercase().contains(&want) || s.detail.to_lowercase().contains(&want) {
            keep[i] = true;
            let mut depth = s.depth;
            for j in (0..i).rev() {
                if items[j].depth < depth {
                    depth = items[j].depth;
                    keep[j] = true;
                }
            }
        }
    }
    (0..items.len()).filter(|&i| keep[i]).collect()
}

/// The item that matches `query` best: its name the query, else starting
/// with it, else holding it, else the first whose detail does.
pub fn best(items: &[Item], query: &str) -> Option<usize> {
    let want = query.trim().to_lowercase();
    matching(items, query).into_iter().min_by_key(|&i| {
        let name = items[i].name.to_lowercase();
        let rank = if name == want {
            0
        } else if name.starts_with(&want) {
            1
        } else if name.contains(&want) {
            2
        } else if items[i].detail.to_lowercase().contains(&want) {
            3
        } else {
            4
        };
        (rank, i)
    })
}

/// The names of the items the cursor is inside, outermost first. The
/// script's own header is left out.
pub fn path(items: &[Item], cursor: usize) -> Vec<&str> {
    let mut out: Vec<(usize, &str)> = Vec::new();
    for (i, s) in items.iter().enumerate() {
        let header = i == 0 && s.depth == 0 && s.detail.starts_with("rules, version");
        if !header && s.range.0 <= cursor && cursor <= s.range.1 {
            out.retain(|(d, _)| *d < s.depth);
            out.push((s.depth, &s.name));
        }
    }
    out.into_iter().map(|(_, n)| n).collect()
}

/// The problem after the cursor in the text (or, `back`, before it),
/// going round; `None` without problems.
pub fn next_problem(problems: &[Problem], cursor: usize, back: bool) -> Option<usize> {
    let mut places: Vec<usize> = problems.iter().map(|p| p.at).collect();
    places.sort_unstable();
    places.dedup();
    if back {
        places
            .iter()
            .rev()
            .find(|&&at| at < cursor)
            .or(places.last())
            .copied()
    } else {
        places
            .iter()
            .find(|&&at| at > cursor)
            .or(places.first())
            .copied()
    }
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod tests;
