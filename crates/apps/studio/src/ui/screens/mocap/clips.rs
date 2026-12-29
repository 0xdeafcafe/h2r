//! His clips as a tree under his name: the way he is, what he holds, and what
//! the game asks for there, with yours among them where it will be played. The
//! seats of vehicles are in a folder of their own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anim_edit::graph::{Graph, Set};
use dear_imgui_rs::{StyleVar, TextureId, Ui};
use map::FourCC;
use tags::repo::TagKey;

use super::super::model::parts::tools;
use super::act;
use crate::app::App;
use crate::app::anim::AnimSummary;
use crate::app::mocap::Act;
use crate::app::mocap::names::{Among, answers, class_words, mode_words};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::pane_search;
use crate::ui::kit::row::{Row, tree};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, feedback};
use crate::ui::pose::short_name;
use crate::ui::shell::Cx;

/// How many clips of a folder are listed until all are asked for.
const FEW: usize = 8;
/// The clips that nothing of the graph plays.
const REST: &str = "Not played by name";
/// The key of the folder all of them are in.
const ROOT: &str = "";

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

/// What a folder is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The character.
    Root,
    /// Ways of being that go together.
    Group(&'static str),
    Mode,
    Class,
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// A folder's key, the disc's code for it and how many clips are in it.
    Folder { key: String, kind: Kind, code: String, count: usize, depth: usize, open: bool },
    Clip { asked: Asked, depth: usize },
    Yours { depth: usize },
    All { key: String, count: usize, depth: usize },
}

/// A mode with the clips in it that are in sight.
struct Found<'a> {
    mode: &'a str,
    classes: Vec<(&'a str, Vec<&'a Asked>)>,
}

impl Found<'_> {
    fn count(&self) -> usize {
        self.classes.iter().map(|(_, all)| all.len()).sum()
    }
}

/// The folder a mode is in, by its key. None: in the character's own.
fn group_of(mode: &str) -> Option<(&'static str, &'static str)> {
    let among = Among::of(mode);
    let key = match among {
        Among::OnFoot => return None,
        Among::Seats => "in-a-seat",
        Among::Cover => "behind-cover",
    };
    Some((key, among.words()?))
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

impl Sight<'_> {
    /// Only the folder yours goes to is open until another is opened.
    fn open(&self, key: &str, own: bool) -> bool {
        !self.find.is_empty() || own != self.folded.contains(key)
    }

    fn here(&self, mode: &str) -> bool {
        self.yours.is_some_and(|(set, _)| set.mode == mode)
    }

    /// The rows of one mode, its own at `depth`.
    fn mode(&self, found: &Found<'_>, depth: usize, out: &mut Vec<Line>) {
        let mode = found.mode;
        let here = self.here(mode);
        let open = self.open(mode, here);
        out.push(Line::Folder { key: mode.to_owned(), kind: Kind::Mode, code: mode.to_owned(), count: found.count(), depth, open });
        if !open {
            return;
        }
        for (class, all) in &found.classes {
            let own = here && self.yours.is_some_and(|(set, _)| set.class == *class);
            let key = format!("{mode}/{class}");
            let mut depth = depth + 1;
            if !class.is_empty() {
                let open = self.open(&key, own);
                out.push(Line::Folder { key: key.clone(), kind: Kind::Class, code: (*class).to_owned(), count: all.len(), depth, open });
                if !open {
                    continue;
                }
                depth += 1;
            }
            // In place of one of his, that one's row is yours.
            if own && self.over.is_none() {
                out.push(Line::Yours { depth });
            }
            let shown = if self.whole.contains(&key) || !self.find.is_empty() { all.len() } else { FEW };
            // The one it takes the place of is always there.
            let kept = all.iter().enumerate().filter(|(n, a)| *n < shown || self.over == Some(a.clip));
            out.extend(kept.map(|(_, a)| Line::Clip { asked: (*a).clone(), depth }));
            if all.len() > shown {
                out.push(Line::All { key, count: all.len(), depth });
            }
        }
    }
}

impl Folders {
    /// The modes with a clip that is searched for: by its name, by what it is
    /// asked for by, or by the folder it is in.
    fn found(&self, clips: &BTreeMap<usize, &AnimSummary>, find: &str) -> Vec<Found<'_>> {
        let finds = |a: &Asked| find.is_empty() || a.name.contains(find) || clips.get(&a.clip).is_some_and(|c| c.name.to_lowercase().contains(find));
        let mut out = Vec::new();
        for (mode, classes) in &self.0 {
            let whole = answers(find, mode, &mode_words(mode)) || group_of(mode).is_some_and(|(_, words)| answers(find, words, words));
            let mut found = Vec::new();
            for (class, all) in classes {
                let whole = whole || answers(find, class, &class_words(class));
                let all: Vec<&Asked> = all.iter().filter(|a| whole || finds(a)).collect();
                if !all.is_empty() {
                    found.push((class.as_str(), all));
                }
            }
            if !found.is_empty() {
                out.push(Found { mode, classes: found });
            }
        }
        out
    }

    fn lines(&self, clips: &BTreeMap<usize, &AnimSummary>, sight: &Sight<'_>) -> Vec<Line> {
        let found = self.found(clips, sight.find);
        let mut out = Vec::new();
        if found.is_empty() {
            return out;
        }
        // One that is asked for in two places is one clip of his.
        let all: BTreeSet<usize> = found.iter().flat_map(|f| &f.classes).flat_map(|(_, all)| all).map(|a| a.clip).collect();
        let open = sight.open(ROOT, true);
        out.push(Line::Folder { key: ROOT.to_owned(), kind: Kind::Root, code: String::new(), count: all.len(), depth: 0, open });
        if !open {
            return out;
        }
        let (alone, rest): (Vec<&Found<'_>>, Vec<&Found<'_>>) = found.iter().filter(|f| group_of(f.mode).is_none()).partition(|f| f.mode != REST);
        for mode in alone {
            sight.mode(mode, 1, &mut out);
        }
        for among in [Among::Seats, Among::Cover] {
            let modes: Vec<&Found<'_>> = found.iter().filter(|f| Among::of(f.mode) == among).collect();
            let Some((key, words)) = modes.first().and_then(|f| group_of(f.mode)) else { continue };
            let open = sight.open(key, modes.iter().any(|f| sight.here(f.mode)));
            let count = modes.iter().map(|f| f.count()).sum();
            out.push(Line::Folder { key: key.to_owned(), kind: Kind::Group(words), code: String::new(), count, depth: 1, open });
            if open {
                for mode in modes {
                    sight.mode(mode, 2, &mut out);
                }
            }
        }
        for mode in rest {
            sight.mode(mode, 1, &mut out);
        }
        out
    }

    /// The folders from the character's down to the one with `clip`, and
    /// whether yours goes to each.
    fn way(&self, clip: usize, yours: Option<&Set>) -> Vec<(String, bool)> {
        let has = |own: bool| {
            self.0.iter().find_map(|(mode, classes)| {
                let here = |class: &str| yours.is_some_and(|set| set.mode == *mode && set.class == class);
                let (class, _) = classes.iter().find(|(class, all)| (!own || here(class)) && all.iter().any(|a| a.clip == clip))?;
                Some((mode.as_str(), class.as_str()))
            })
        };
        let Some((mode, class)) = has(true).or_else(|| has(false)) else { return Vec::new() };
        let own = yours.is_some_and(|set| set.mode == mode);
        let mut out = vec![(ROOT.to_owned(), true)];
        if let Some((key, _)) = group_of(mode) {
            // Another seat of the group may be the one yours goes to.
            out.push((key.to_owned(), yours.is_some_and(|set| Among::of(&set.mode) == Among::of(mode))));
        }
        out.push((mode.to_owned(), own));
        out.push((format!("{mode}/{class}"), own && yours.is_some_and(|set| set.class == class)));
        out
    }
}

/// The picture of the weapon `path`. None while it is made: its row has an
/// icon till then.
fn weapon(cx: &mut Cx<'_, '_>, path: &str) -> Option<(TextureId, [f32; 2])> {
    let level = |app: &App| -> Vec<String> { app.loaded_map().map(str::to_owned).into_iter().collect() };
    let picture = cx.app.object_icon(&TagKey::new(FourCC(*b"weap"), path), level)?;
    let texture = cx.studio.map_list.picture(cx.gpu, &format!("mocap:weapon:{path}"), &picture)?;
    Some((texture, [picture.width as f32, picture.height as f32]))
}

#[derive(Default)]
pub(super) struct Clips {
    of: Option<(Arc<Graph>, usize, Folders)>,
    /// The folders that are not as they are at first.
    folded: BTreeSet<String>,
    whole: BTreeSet<String>,
}

impl Clips {
    /// Open the folders down to the clip yours takes the place of. Yours goes
    /// to folders that are open unless they were folded.
    fn unfold(&mut self, over: Option<usize>, yours: Option<&Set>) {
        let Some((.., folders)) = &self.of else { return };
        let way = match (over, yours) {
            (Some(clip), _) => folders.way(clip, yours),
            (None, Some(set)) => {
                let group = group_of(&set.mode).map(|(key, _)| key.to_owned());
                let own = [Some(ROOT.to_owned()), group, Some(set.mode.clone()), Some(format!("{}/{}", set.mode, set.class))];
                own.into_iter().flatten().map(|key| (key, true)).collect()
            }
            (None, None) => Vec::new(),
        };
        for (key, own) in way {
            if own {
                self.folded.remove(&key);
            } else {
                self.folded.insert(key);
            }
        }
    }

    fn tools(&mut self, ui: &Ui, app: &mut App) {
        tools(ui, || {
            if Tool::new("mocap-clips-home", Icon::Home, "As it was", "Folds the list as it was at first, and clears the search").show(ui) {
                (self.folded, self.whole) = Default::default();
                app.mocap.put.find.clear();
            }
            bar::next(ui);
            if Tool::new("mocap-clips-find", Icon::Target, "Show the one it replaces", "Goes to it in the list, or to yours when it replaces none").show(ui) {
                app.mocap.put.seek = true;
            }
            bar::next(ui);
            let his = app.mocap.put.his;
            let look = Tool::new("mocap-clips-his", Icon::Show, "See the game's", "Plays the one yours takes the place of. Press again for yours").switch(his);
            if look.off(app.mocap_his_off()).show(ui) {
                act(app, &Act::Yours { yours: his });
            }
            bar::gap(ui);
            let new = app.mocap.joined().over.is_none().then_some("Yours is a new clip now. Pick one of his to replace it");
            if Tool::new("mocap-clips-new", Icon::Add, "Add a new one", "Yours goes beside all of his, in place of none").off(new).show(ui) {
                act(app, &Act::Over { clip: None });
            }
        });
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        self.tools(ui, cx.app);
        pane_search(ui, room[0], |area| {
            let tip = Tip::new("Search his clips", "Shows only the clips with this in their name or in their folder's, or that are asked for by it").key(Bound::None);
            search(ui, "mocap-find", tip, "Search clips", &mut cx.app.mocap.put.find, area.width())
        });
        let h = (room[1] - size::PANE_TOOLS - size::PANE_SEARCH - space::ICON).max(size::ROW);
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
        let by_number: BTreeMap<usize, &AnimSummary> = clips.iter().map(|c| (c.index, c)).collect();
        let over = cx.app.mocap_replaced().map(|c| c.index);
        let place = cx.app.mocap_place();
        let seek = std::mem::take(&mut cx.app.mocap.put.seek);
        if seek {
            cx.app.mocap.put.find.clear();
            self.unfold(over, place.as_ref().map(|(set, _)| set));
        }
        let Some((.., folders)) = &self.of else { return };
        let find = cx.app.mocap.put.find.trim().to_lowercase();
        let sight = Sight { folded: &self.folded, whole: &self.whole, find: &find, yours: place.as_ref().map(|(set, action)| (set, action.as_str())), over };
        let lines = folders.lines(&by_number, &sight);
        let name = cx.app.mocap.name.clone();
        let who = cx.app.pose.character.as_ref().map_or_else(|| "His clips".to_owned(), |c| short_name(&c.name).replace('_', " "));
        let long = cx.app.mocap_joining().map(|j| j.clip.rotations.len().to_string()).unwrap_or_default();
        let weapons = cx.app.mocap_weapons().and_then(Result::ok).unwrap_or_default();
        cx.app.begin_object_cutouts();
        let (mut picked, mut turned, mut all) = (None, None, None);
        scroll(ui, "##mocap-clips", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if lines.is_empty() {
                feedback::empty(ui, "mocap-no-clip", Icon::Search, "No clip like that", "Search for part of its name, such as idle", None, room);
                return;
            }
            let is_picked = |line: &Line| match line {
                Line::Clip { asked, .. } => over == Some(asked.clip),
                Line::Yours { .. } => true,
                Line::Folder { .. } | Line::All { .. } => false,
            };
            if seek && let Some(at) = lines.iter().position(is_picked) {
                tree::scroll_to(ui, at);
            }
            let branch = |n: usize| match &lines[n] {
                Line::Folder { depth, open, .. } => (*depth, Some(*open), false),
                Line::Clip { depth, .. } | Line::Yours { depth } | Line::All { depth, .. } => (*depth, None, is_picked(&lines[n])),
            };
            tree::clipped(ui, 0..lines.len(), None, branch, |n| match &lines[n] {
                Line::Folder { key, kind, code, count, depth, open } => {
                    let id = format!("mocap-folder-{key}");
                    let (words, icon) = match kind {
                        Kind::Root => (who.clone(), Icon::Players),
                        Kind::Group("In a seat") => ("In a seat".to_owned(), Icon::Vehicle),
                        Kind::Group(words) => ((*words).to_owned(), Icon::Folder),
                        Kind::Mode => (mode_words(code), Icon::Folder),
                        Kind::Class => (class_words(code), Icon::Weapon),
                    };
                    let count = if *kind == Kind::Root { format!("{count} clips") } else { count.to_string() };
                    let does = if code.is_empty() || code == REST { "The clips he has for this".to_owned() } else { format!("The clips he has for this: {code}") };
                    let mut row = Row::new(&id, &words).tree(*depth, Some(*open)).icon(icon).note(&count).does(&does);
                    if *kind == Kind::Root {
                        row = row.strong();
                    }
                    if *kind == Kind::Class
                        && let Some(held) = weapons.iter().find(|w| w.class == *code)
                    {
                        row = row.cutout(weapon(cx, &held.path));
                    }
                    let hit = row.show(ui);
                    if hit.clicked || hit.fold.is_some() {
                        turned = Some(key.clone());
                    }
                }
                Line::Clip { asked, depth } => {
                    let Some(clip) = by_number.get(&asked.clip) else { return };
                    let id = format!("mocap-clip-{}-{n}", clip.index);
                    let words = if asked.name.is_empty() { clip.name.clone() } else { asked.name.replace('_', " ") };
                    let on = over == Some(clip.index);
                    let note = if on && !long.is_empty() { format!("yours, {long}") } else { clip.frames.to_string() };
                    let does = if on {
                        format!("{}: yours takes its place, which is {} frames long", clip.name, clip.frames)
                    } else {
                        format!("{}: yours takes its place in your package. The one on the disc is left as it is", clip.name)
                    };
                    if Row::new(&id, &words).tree(*depth, None).icon(Icon::Clip).note(&note).selected(on, true).does(&does).off(clip.error.as_deref()).show(ui).clicked {
                        picked = Some(clip.index);
                    }
                }
                Line::Yours { depth } => {
                    let does = "Yours, beside his. Nothing plays it until something names it";
                    Row::new("mocap-clip-yours", &name).tree(*depth, None).icon(Icon::Record).of("yours").note(&long).selected(true, true).does(does).says(ui);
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
        assert!(seen.contains(&Line::Yours { depth: 3 }));
        assert!(seen.contains(&Line::All { key: "combat/rifle".to_owned(), count: 12, depth: 3 }));
        assert_eq!(count(&lines("", Some(11), &[], &[])), FEW + 1, "the one it takes the place of is there too");
        assert_eq!(count(&lines("", None, &[], &["combat/rifle"])), 12);
        assert_eq!(count(&lines("", None, &["combat/sword"], &[])), FEW + 1, "one that is folded at first opens");
        assert_eq!(lines("", None, &["combat"], &[]).len(), 3);
        assert_eq!(lines("", None, &[ROOT], &[]).len(), 1, "all of them fold under his name");
        assert!(!lines("", Some(3), &[], &[]).iter().any(|l| matches!(l, Line::Yours { .. })), "the row of the one it replaces is yours");
    }

    #[test]
    fn what_is_searched_for_is_found_in_every_folder() {
        assert_eq!(count(&lines("idle", None, &[], &[])), 2);
        assert_eq!(count(&lines("clip 3", None, &[], &[])), 1);
        assert!(lines("dance", None, &[], &[]).is_empty());
    }

    #[test]
    fn seats_are_in_a_folder_of_their_own() {
        let asked = |clip| vec![("any".to_owned(), vec![Asked { name: "idle".to_owned(), clip }])];
        let tree = Folders(vec![("ghost_d".to_owned(), asked(0)), ("combat".to_owned(), asked(1)), (REST.to_owned(), asked(2)), ("warthog_g".to_owned(), asked(3))]);
        let all: Vec<AnimSummary> = (0..4).map(|n| clip(n, "clip")).collect();
        let clips = all.iter().map(|c| (c.index, c)).collect();
        let (none, combat) = (BTreeSet::new(), Set::new("combat", "any", "any"));
        let sight = |find, over| Sight { folded: &none, whole: &none, find, yours: Some((&combat, "wave")), over };
        let heads = |lines: Vec<Line>| -> Vec<String> { lines.into_iter().filter_map(|l| if let Line::Folder { key, count, depth, .. } = l { Some(format!("{depth} {key} {count}")) } else { None }).collect() };
        assert_eq!(heads(tree.lines(&clips, &sight("", None))), ["0  4", "1 combat 1", "2 combat/any 1", "1 in-a-seat 2", "1 Not played by name 1"]);
        assert_eq!(heads(tree.lines(&clips, &sight("gunner", None))), ["0  1", "1 in-a-seat 1", "2 warthog_g 1", "3 warthog_g/any 1"]);
        let mut open = tree.way(3, Some(&combat));
        assert_eq!(open.remove(0), (ROOT.to_owned(), true));
        assert_eq!(open, [("in-a-seat".to_owned(), false), ("warthog_g".to_owned(), false), ("warthog_g/any".to_owned(), false)], "each of these is opened to show it");
    }
}
