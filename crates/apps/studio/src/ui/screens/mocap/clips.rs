//! His clips as a tree: the way he is, what he holds, and what the game asks
//! for there, with yours among them where it will be played.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anim_edit::graph::{Graph, Set};
use dear_imgui_rs::StyleVar;

use super::act;
use crate::app::anim::AnimSummary;
use crate::app::mocap::Act;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::pane_search;
use crate::ui::kit::row::{Row, tree};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// How many clips of a folder are listed until all are asked for.
const FEW: usize = 8;
/// The clips that nothing of the graph plays.
const REST: &str = "Not played by name";

/// A clip in a folder: what the game asks for there, and its number.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    name: String,
    clip: usize,
}

/// The folders of a graph: its modes, and in each the classes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Folders(Vec<(String, Vec<(String, Vec<Asked>)>)>);

/// The clips `known` of `graph` by where they are played. One that two kinds
/// of weapon play is in its class once.
fn folders(graph: &Graph, known: &BTreeSet<usize>) -> Folders {
    let mut modes: Vec<(String, Vec<(String, Vec<Asked>)>)> = Vec::new();
    let mut placed = BTreeSet::new();
    for (set, _, kind) in graph.sets() {
        let clips: Vec<Asked> = kind.actions.iter().filter_map(|a| Some(Asked { name: a.name.clone(), clip: a.clip.local().filter(|c| known.contains(c))? })).collect();
        if clips.is_empty() {
            continue;
        }
        placed.extend(clips.iter().map(|c| c.clip));
        let at = modes.iter().position(|(name, _)| *name == set.mode).unwrap_or_else(|| {
            modes.push((set.mode.clone(), Vec::new()));
            modes.len() - 1
        });
        let classes = &mut modes[at].1;
        let at = classes.iter().position(|(name, _)| *name == set.class).unwrap_or_else(|| {
            classes.push((set.class.clone(), Vec::new()));
            classes.len() - 1
        });
        for clip in clips {
            if !classes[at].1.contains(&clip) {
                classes[at].1.push(clip);
            }
        }
    }
    for (_, classes) in &mut modes {
        for (_, clips) in classes {
            clips.sort_by(|a, b| (&a.name, a.clip).cmp(&(&b.name, b.clip)));
        }
    }
    let rest: Vec<Asked> = known.difference(&placed).map(|c| Asked { name: String::new(), clip: *c }).collect();
    if !rest.is_empty() {
        modes.push((REST.to_owned(), vec![(String::new(), rest)]));
    }
    Folders(modes)
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// A folder's key, its name and how many clips are in it.
    Folder { key: String, name: String, count: usize, depth: usize, open: bool },
    Clip { asked: Asked, depth: usize },
    Yours { depth: usize },
    All { key: String, count: usize, depth: usize },
}

/// What of the tree is in sight.
struct Sight<'a> {
    folded: &'a BTreeSet<String>,
    whole: &'a BTreeSet<String>,
    find: &'a str,
    /// The folder yours will be in, and what it will be asked for by.
    yours: Option<(&'a Set, &'a str)>,
    /// The number of the clip it takes the place of.
    over: Option<usize>,
}

impl Folders {
    fn lines(&self, clips: &BTreeMap<usize, &AnimSummary>, sight: &Sight<'_>) -> Vec<Line> {
        let finds = |a: &Asked| sight.find.is_empty() || a.name.contains(sight.find) || clips.get(&a.clip).is_some_and(|c| c.name.to_lowercase().contains(sight.find));
        let mut out = Vec::new();
        for (mode, classes) in &self.0 {
            let found: Vec<(&String, Vec<&Asked>)> = classes.iter().map(|(class, all)| (class, all.iter().filter(|a| finds(a)).collect())).collect();
            let count = found.iter().map(|(_, all)| all.len()).sum();
            if count == 0 {
                continue;
            }
            let here = sight.yours.filter(|(set, _)| set.mode == *mode);
            // Only the folder yours goes to is open until another is opened.
            let is_open = |key: &str, own: bool| if sight.find.is_empty() { own != sight.folded.contains(key) } else { true };
            let open = is_open(mode, here.is_some());
            out.push(Line::Folder { key: mode.clone(), name: mode.clone(), count, depth: 0, open });
            if !open {
                continue;
            }
            for (class, all) in found.into_iter().filter(|(_, all)| !all.is_empty()) {
                let own = here.is_some_and(|(set, _)| set.class == *class);
                let key = format!("{mode}/{class}");
                let mut depth = 1;
                if !class.is_empty() {
                    let open = is_open(&key, own);
                    out.push(Line::Folder { key: key.clone(), name: class.clone(), count: all.len(), depth, open });
                    if !open {
                        continue;
                    }
                    depth = 2;
                }
                if own {
                    out.push(Line::Yours { depth });
                }
                let shown = if sight.whole.contains(&key) || !sight.find.is_empty() { all.len() } else { FEW };
                // The one it takes the place of is always there.
                let kept = all.iter().enumerate().filter(|(n, a)| *n < shown || sight.over == Some(a.clip));
                out.extend(kept.map(|(_, a)| Line::Clip { asked: (*a).clone(), depth }));
                if all.len() > shown {
                    out.push(Line::All { key, count: all.len(), depth });
                }
            }
        }
        out
    }
}

#[derive(Default)]
pub(super) struct Clips {
    of: Option<(Arc<Graph>, usize, Folders)>,
    /// The folders that are not as they are at first.
    folded: BTreeSet<String>,
    whole: BTreeSet<String>,
}

impl Clips {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        pane_search(ui, room[0], |area| {
            let tip = Tip::new("Search his clips", "Shows only the clips with this in their name, or that are asked for by it").key(Bound::None);
            search(ui, "mocap-find", tip, "Search his clips", &mut cx.app.mocap.put.find, area.width())
        });
        let h = (room[1] - size::PANE_SEARCH - space::ICON).max(size::ROW);
        let room = [room[0], h];
        let read = cx.app.mocap_clips().and_then(|clips| Ok((clips, cx.app.mocap_graph()?)));
        let (clips, graph) = match read {
            Ok(both) => both,
            Err(why) => {
                feedback::empty(ui, "mocap-no-clips", Icon::Film, "No clips to list", &why, None, room);
                return;
            }
        };
        if self.of.as_ref().is_none_or(|(g, n, _)| !Arc::ptr_eq(g, &graph) || *n != clips.len()) {
            let known = clips.iter().map(|c| c.index).collect();
            self.of = Some((graph.clone(), clips.len(), folders(&graph, &known)));
            (self.folded, self.whole) = Default::default();
        }
        let Some((.., folders)) = &self.of else { return };
        let by_number: BTreeMap<usize, &AnimSummary> = clips.iter().map(|c| (c.index, c)).collect();
        let over = cx.app.mocap_replaced().map(|c| c.index);
        let place = cx.app.mocap_place();
        let find = cx.app.mocap.put.find.trim().to_lowercase();
        let sight = Sight { folded: &self.folded, whole: &self.whole, find: &find, yours: place.as_ref().map(|(set, action)| (set, action.as_str())), over };
        let lines = folders.lines(&by_number, &sight);
        let name = cx.app.mocap.name.clone();
        let long = cx.app.mocap_joining().map(|j| j.clip.rotations.len().to_string()).unwrap_or_default();
        let (mut picked, mut turned, mut all) = (None, None, None);
        scroll(ui, "##mocap-clips", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if lines.is_empty() {
                feedback::empty(ui, "mocap-no-clip", Icon::Search, "No clip like that", "Search for part of its name, such as idle", None, room);
                return;
            }
            let branch = |n: usize| match &lines[n] {
                Line::Folder { depth, open, .. } => (*depth, Some(*open), false),
                Line::Clip { asked, depth } => (*depth, None, over == Some(asked.clip)),
                Line::Yours { depth } => (*depth, None, over.is_none()),
                Line::All { depth, .. } => (*depth, None, false),
            };
            tree::clipped(ui, 0..lines.len(), None, branch, |n| match &lines[n] {
                Line::Folder { key, name, count, depth, open } => {
                    let (id, count) = (format!("mocap-folder-{key}"), count.to_string());
                    let name = name.replace('_', " ");
                    let hit = Row::new(&id, &name).tree(*depth, Some(*open)).icon(Icon::List).note(&count).does("The clips he has for this").show(ui);
                    if hit.clicked || hit.fold.is_some() {
                        turned = Some(key.clone());
                    }
                }
                Line::Clip { asked, depth } => {
                    let Some(clip) = by_number.get(&asked.clip) else { return };
                    let id = format!("mocap-clip-{}-{n}", clip.index);
                    let words = if asked.name.is_empty() { clip.name.clone() } else { asked.name.replace('_', " ") };
                    let (on, note) = (over == Some(clip.index), clip.frames.to_string());
                    let does = format!("{}: yours takes its place in your package. The one on the disc is left as it is", clip.name);
                    if Row::new(&id, &words).tree(*depth, None).icon(Icon::Film).note(&note).selected(on, cx.focused).does(&does).off(clip.error.as_deref()).show(ui).clicked {
                        picked = Some(clip.index);
                    }
                }
                Line::Yours { depth } => {
                    let does = if over.is_some() { "Yours, in place of the one that is picked" } else { "Yours, beside his. Nothing plays it until something names it" };
                    Row::new("mocap-clip-yours", &name).tree(*depth, None).icon(Icon::Record).of("yours").note(&long).selected(over.is_none(), cx.focused).does(does).show(ui);
                }
                Line::All { key, count, depth } => {
                    let (id, words) = (format!("mocap-all-{key}"), format!("Show all {count}"));
                    if Row::new(&id, &words).tree(*depth, None).link().does("Lists every clip of this folder").show(ui).clicked {
                        all = Some(key.clone());
                    }
                }
            });
        });
        if let Some(key) = turned
            && !self.folded.remove(&key)
        {
            self.folded.insert(key);
        }
        self.whole.extend(all);
        if let Some(clip) = picked {
            act(cx.app, &Act::Over { clip: Some(clip) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(index: usize, name: &str) -> AnimSummary {
        AnimSummary { index, name: name.to_owned(), kind: "base", frames: 10, codecs: [None, None], aim_grid: false, error: None }
    }

    fn tree() -> Folders {
        let asked = |name: &str, clip| Asked { name: name.to_owned(), clip };
        let rifle = (0..12).map(|n| asked(&format!("move_{n:02}"), n)).collect();
        Folders(vec![
            ("combat".to_owned(), vec![("rifle".to_owned(), rifle), ("sword".to_owned(), vec![asked("idle", 12)])]),
            ("crouch".to_owned(), vec![("any".to_owned(), vec![asked("idle", 13)])]),
        ])
    }

    fn lines(find: &str, over: Option<usize>, folded: &[&str], whole: &[&str]) -> Vec<Line> {
        let all: Vec<AnimSummary> = (0..14).map(|n| clip(n, &format!("clip {n}"))).collect();
        let clips = all.iter().map(|c| (c.index, c)).collect();
        let set = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<BTreeSet<_>>();
        let rifle = Set::new("combat", "rifle", "any");
        tree().lines(&clips, &Sight { folded: &set(folded), whole: &set(whole), find, yours: Some((&rifle, "wave")), over })
    }

    fn count(lines: &[Line]) -> usize {
        lines.iter().filter(|l| matches!(l, Line::Clip { .. })).count()
    }

    #[test]
    fn the_folder_yours_goes_to_is_open_with_a_few_of_its_clips() {
        let seen = lines("", None, &[], &[]);
        assert_eq!(count(&seen), FEW);
        assert!(seen.contains(&Line::Yours { depth: 2 }));
        assert!(seen.contains(&Line::All { key: "combat/rifle".to_owned(), count: 12, depth: 2 }));
        assert_eq!(count(&lines("", Some(11), &[], &[])), FEW + 1, "the one it takes the place of is there too");
        assert_eq!(count(&lines("", None, &[], &["combat/rifle"])), 12);
        assert_eq!(count(&lines("", None, &["combat/sword"], &[])), FEW + 1, "one that is folded at first opens");
        assert_eq!(lines("", None, &["combat"], &[]).len(), 2);
    }

    #[test]
    fn what_is_searched_for_is_found_in_every_folder() {
        assert_eq!(count(&lines("idle", None, &[], &[])), 2);
        assert_eq!(count(&lines("clip 3", None, &[], &[])), 1);
        assert!(lines("dance", None, &[], &[]).is_empty());
    }
}
