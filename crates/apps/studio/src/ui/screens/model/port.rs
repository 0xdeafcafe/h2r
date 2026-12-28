//! Clips brought from another thing, in the Bring clips pane: which graph
//! they come from, which of them, and which bone moves which. They are made
//! by `App::anim_port`, as `anim.port` makes them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anim_edit::NodeMapping;
use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;

use super::Facts;
use super::parts::{Names, Picking, find, words_in};
use crate::app::App;
use crate::app::anim::port::PortRequest;
use crate::app::art_reads::is_reading;
use crate::app::frame;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Change, Combo, TextField, search};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::disabled;
use crate::ui::kit::words;
use crate::ui::shell::Cx;

/// A bone of the other thing by its place, its name, and the bone of this
/// one that its name found.
type Pair = (usize, String, Option<usize>);

#[derive(Default)]
struct Form {
    /// The graph they come from, as `jmad:path`.
    from: String,
    /// Its clips, read once.
    clips: Option<Result<Vec<String>, String>>,
    picked: BTreeSet<String>,
    typed: String,
    /// The name the one that is picked gets; empty keeps its own.
    name: String,
    /// The bones that were matched by hand.
    map: BTreeMap<usize, Option<usize>>,
    /// The bones as the last look at the match had them, and the names of
    /// this model's.
    bones: Option<(Vec<Pair>, Vec<String>)>,
    said: Option<Result<String, String>>,
    /// What was asked for while the clips are on their way from the disc.
    waits: Option<Ask>,
}

impl Form {
    /// Another graph: what was picked in the last one goes.
    fn come_from(&mut self, tag: Option<String>) {
        *self = Self { from: tag.unwrap_or_default(), typed: std::mem::take(&mut self.typed), ..Self::default() };
    }

    /// The bone of this model that `pair` moves.
    fn moves(&self, pair: &Pair) -> Option<usize> {
        self.map.get(&pair.0).copied().unwrap_or(pair.2)
    }

    /// Matches a bone by hand, or as its name has it.
    fn pair(&mut self, pair: &Pair, to: Option<usize>) {
        if to == pair.2 {
            self.map.remove(&pair.0);
        } else {
            self.map.insert(pair.0, to);
        }
    }
}

/// What is being brought, for each model and the graph it plays from.
#[derive(Default)]
pub(super) struct Ports {
    level: Option<String>,
    forms: HashMap<(TagId, TagId), Form>,
    picking: Picking,
}

/// What a button of the pane asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Match,
    Bring,
    Keep,
}

impl Ports {
    /// The form of `tag` with the graph `to`, taken out to be drawn. Those
    /// of another level are forgotten.
    fn take(&mut self, level: Option<&str>, tag: TagId, to: TagId) -> Form {
        if self.level.as_deref() != level {
            self.level = level.map(str::to_owned);
            self.forms.clear();
        }
        self.forms.remove(&(tag, to)).unwrap_or_default()
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let Some(to) = f.setup.target.graph else {
            feedback::empty(cx.ui, "model-port-none", Icon::Download, "It has nowhere to keep a clip", "Its model names no graph of clips", None, cx.room);
            return;
        };
        let level = cx.app.shown_map_name().map(str::to_owned);
        let mut form = self.take(level.as_deref(), f.tag, to);
        self.form(cx, to, &mut form);
        self.forms.insert((f.tag, to), form);
    }

    fn form(&mut self, cx: &mut Cx<'_, '_>, to: TagId, form: &mut Form) {
        let ui = cx.ui;
        let mut page = Dock::new(ui, Area::here(ui, cx.room));
        let from = find(cx.app.shown_tags(), &form.from).map(|t| t.id);
        let (ask, other) = page.top(size::PANE_TOOLS, |area| self.tools(cx, form, from.is_some(), area)).unwrap_or_default();
        if other {
            // `from` is still the last one: its clips are read in the next frame.
            crate::perf::keep_drawing("another graph");
            return;
        }
        let Some(from) = from else {
            let hint = "Bones are matched by name, and any pair can be changed before the clips are made";
            page.fill(|area| {
                feedback::empty(ui, "model-port-start", Icon::Download, "Pick the graph the clips are in", hint, None, area.size());
            });
            return;
        };
        if form.clips.is_none() {
            let clips = cx.app.anim_info(from).map(|info| info.animations.into_iter().map(|a| a.name).collect()).map_err(|e| e.to_string());
            if let Err(why) = &clips
                && is_reading(why)
            {
                page.fill(|area| feedback::empty(ui, "model-port-reading", Icon::Film, "Reading its clips", why, None, area.size()));
                return;
            }
            form.clips = Some(clips);
        }
        if let Some(ask) = ask.or(form.waits.take()) {
            let done = run(cx.app, from, to, form, ask);
            form.waits = done.as_ref().is_err_and(|why| is_reading(why)).then_some(ask);
            form.said = Some(done);
        }
        if let Some(said) = &form.said {
            let (Ok(words) | Err(words)) = said;
            page.cut(Edge::Top, Len::Is(size::WAVE_TRACK)).scroll(ui, "##model-port-said", |column| {
                column.put(|_| words_in(ui, words));
            });
        }
        page.fill(|area| {
            for (n, column) in area.columns(&[Len::REST; 2], space::edge()).into_iter().enumerate() {
                column.draw(ui, |column| {
                    if n == 0 {
                        clip_rows(ui, form, column);
                    } else {
                        bone_rows(ui, form, column);
                    }
                });
            }
        });
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, form: &mut Form, has_from: bool, area: Area) -> (Option<Ask>, bool) {
        let ui = cx.ui;
        let label = "From";
        let [label_w, label_h] = ui.calc_text_size(label);
        let mut bar = Dock::new(ui, area.pad(Pad::sides(space::ICON, 0.0)));
        bar.gap(space::ICON);
        let label_area = bar.cut(Edge::Left, Len::Is(label_w));
        label_area.stick(Stick::Left, [label_w, label_h]).draw(ui, |_| words::muted(ui, label));
        let source = bar.cut(Edge::Left, Len::Part { share: 0.4, least: size::FORM_INLINE_MIN, most: size::LEFT.0 });
        let named = source.stick(Stick::Left, [source.width(), size::FIELD]).draw(ui, |field| {
            let names = Names { id: "model-port-from", tip: Tip::new("From", "The graph the clips are in: another character's, or another weapon's"), now: &form.from, takes: &["jmad"], off: None };
            self.picking.field(cx, names, field.width())
        }).flatten();
        let other = named.is_some();
        if let Some(tag) = named {
            form.come_from(tag);
        }
        let mut ask = None;
        bar.fill(|area| {
            bar::pane_bar(ui, "model-port-tools", area.width(), 0.0, |end, _| {
                if end == End::Left {
                    ask = asks(ui, form, has_from).or(ask);
                }
            });
        });
        (ask, other)
    }
}

/// The name of the one clip, and what can be done with those picked.
fn asks(ui: &Ui, form: &mut Form, from: bool) -> Option<Ask> {
    let off = match (from, form.picked.is_empty()) {
        (false, _) => Some("Pick the graph the clips are in"),
        (_, true) => Some("Pick a clip first"),
        _ => None,
    };
    if let (1, Some(own)) = (form.picked.len(), form.picked.first().cloned()) {
        let tip = Tip::new("Its name here", "What the clip is called on this model. Leave it empty to keep its own");
        let field = TextField::new("model-port-name", tip, &own, size::LIST_SIDE_MIN);
        bar::centred(ui, size::FIELD, || field.show(ui, &mut form.name));
        bar::gap(ui);
    }
    let mut ask = None;
    let all = [
        ("model-port-match", Icon::Bone, "See the match", "Shows which bone moves which. Nothing is made", Ask::Match),
        ("model-port-bring", Icon::Download, "Bring them", "Makes the clips on this model and plays the first", Ask::Bring),
        ("model-port-keep", Icon::Crate, "Bring and keep", "Makes them and puts them in the package you work in", Ask::Keep),
    ];
    for (id, icon, words, does, what) in all {
        let button = Button::new(id, words, does).icon(icon).off(off);
        if bar::centred(ui, size::button(), || button.show(ui)) {
            ask = Some(what);
        }
        bar::next(ui);
    }
    if Tool::new("model-port-names", Icon::Refresh, "Match by name again", "Forgets the pairs that were changed by hand").off(form.map.is_empty().then_some("Every pair is by name")).show(ui) {
        form.map.clear();
    }
    ask
}

fn clip_rows(ui: &Ui, form: &mut Form, area: Area) {
    let mut pane = Dock::new(ui, area);
    let none = (!matches!(form.clips, Some(Ok(_)))).then_some("There are no clips to search yet");
    pane.search(|bar| {
        let _off = disabled::off(ui, none);
        search(ui, "model-port-find", Tip::new("Search its clips", "Shows only the clips with these words"), "Search its clips", &mut form.typed, bar.width());
    });
    let clips = match &form.clips {
        Some(Ok(clips)) => clips,
        Some(Err(why)) => {
            pane.fill(|rest| feedback::empty(ui, "model-port-bad", Icon::Warning, "Its clips could not be read", why, None, rest.size()));
            return;
        }
        None => return,
    };
    let typed = form.typed.trim().to_lowercase();
    let found: Vec<&String> = clips.iter().filter(|n| n.to_lowercase().contains(&typed)).collect();
    pane.top(size::ROW, |_| row::group(ui, &format!("{} of {} picked", form.picked.len(), frame::plural(clips.len(), "clip", "clips"))));
    pane.rest().scroll(ui, "##model-port-clips", |column| {
        column.put(|_| {
            let rows = ListClipper::new(found.len()).items_height(size::ROW).begin(ui);
            for name in rows.iter().filter_map(|n| found.get(n)) {
                let on = form.picked.contains(*name);
                let id = format!("model-port-clip-{name}");
                if Row::new(&id, name).icon(Icon::Film).list().selected(on, true).does("A press picks it too, and another leaves it out").show(ui).clicked && !form.picked.remove(*name) {
                    form.picked.insert((*name).clone());
                }
            }
        });
    });
}

/// Which bone of theirs moves which of this model's.
fn bone_rows(ui: &Ui, form: &mut Form, area: Area) {
    let Some((pairs, own)) = form.bones.take() else {
        feedback::empty(ui, "model-port-unmatched", Icon::Bone, "No match yet", "Pick a clip, then See the match", None, area.size());
        return;
    };
    let matched = pairs.iter().filter(|p| form.moves(p).is_some()).count();
    let mut pane = Dock::new(ui, area);
    pane.top(size::ROW, |_| row::group(ui, &format!("{matched} of {} matched", frame::plural(pairs.len(), "bone", "bones"))));
    let mut names = vec!["Left out"];
    names.extend(own.iter().map(String::as_str));
    pane.rest().scroll(ui, "##model-port-bones", |column| {
        for pair in &pairs {
            column.put(|_| {
                let on = form.moves(pair).map_or(0, |n| n + 1);
                let id = format!("model-port-bone-{}", pair.0);
                let change = if form.map.contains_key(&pair.0) { Change::Everywhere } else { Change::None };
                let tip = Tip::new(&pair.1, "The bone of this model it moves");
                let mut to = None;
                Property { id: &id, tip, change, ..Property::default() }.show(ui, |w, _| {
                    to = Combo::new(&format!("{id}-to"), tip, names.get(on).copied().unwrap_or("Left out"), w).change(change).choose(ui, &names, on);
                });
                if let Some(n) = to {
                    form.pair(pair, n.checked_sub(1));
                }
            });
        }
    });
    form.bones = Some((pairs, own));
}

/// Makes the clips, or only looks at how the bones match. What to say of it.
fn run(app: &mut App, from: TagId, to: TagId, form: &mut Form, ask: Ask) -> Result<String, String> {
    let package = if ask == Ask::Keep { Some(app.save_package(None)?) } else { None };
    let animations: Vec<String> = form.picked.iter().cloned().collect();
    let labels: Vec<(String, String)> = match (animations.as_slice(), form.name.trim()) {
        ([one], name) if !name.is_empty() => vec![(one.clone(), name.to_owned())],
        _ => Vec::new(),
    };
    let mapping: Vec<NodeMapping> = form.map.iter().map(|(&source, &target)| NodeMapping { source, target }).collect();
    let request = PortRequest {
        from,
        to,
        animations: &animations,
        mapping: &mapping,
        labels: &labels,
        from_model: None,
        to_model: None,
        preview: ask == Ask::Match,
        package: package.as_deref(),
    };
    let port = app.anim_port(request).map_err(|e| e.to_string())?;
    let made = &port.transfer;
    let name = |n: usize, own: &Option<String>| own.clone().unwrap_or_else(|| format!("bone {n}"));
    // What the names found, so that taking a hand's pair back shows it.
    let by_name = |source: &str, now: Option<usize>, hand: bool| {
        if hand { made.target.iter().position(|t| t.name.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(source))) } else { now }
    };
    let pairs: Vec<Pair> = made
        .report
        .nodes
        .iter()
        .map(|r| {
            let source = name(r.source, &made.source[r.source].name);
            let found = by_name(&source, r.target, form.map.contains_key(&r.source));
            (r.source, source, found)
        })
        .collect();
    let matched = made.report.nodes.iter().filter(|r| r.target.is_some()).count();
    let own = made.target.iter().enumerate().map(|(n, t)| name(n, &t.name)).collect();
    form.bones = Some((pairs, own));
    if let Some(first) = port.clips.iter().find(|c| c.doc.is_some()) {
        app.model_view.state.animation = Some(first.name.clone());
        app.model_view.state.transport.frame = 0.0;
        app.model_view.state.transport.playing = true;
    }
    let clips = frame::plural(port.clips.len(), "clip", "clips");
    let mut said = match &package {
        _ if ask == Ask::Match => format!("{matched} of {} bones match", made.source.len()),
        Some(package) => format!("{clips} made, and kept in {package}"),
        None if cfg!(feature = "native") => format!("{clips} made. They last until you quit: Bring and keep puts them in a package"),
        None => format!("{clips} made. Save puts them in the package saves go to"),
    };
    for note in &port.notes {
        said.push_str(". ");
        said.push_str(note);
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_being_brought_belongs_to_the_level_the_model_and_its_graph() {
        let mut ports = Ports::default();
        let mut form = ports.take(Some("a"), TagId(1), TagId(5));
        form.name = "red".to_owned();
        form.map.insert(3, Some(7));
        ports.forms.insert((TagId(1), TagId(5)), form);
        assert!(ports.take(Some("a"), TagId(2), TagId(5)).map.is_empty());
        assert!(ports.take(Some("a"), TagId(1), TagId(6)).map.is_empty());
        let form = ports.take(Some("a"), TagId(1), TagId(5));
        assert_eq!((form.name.as_str(), form.map[&3]), ("red", Some(7)));
        ports.forms.insert((TagId(1), TagId(5)), form);
        assert!(ports.take(Some("b"), TagId(1), TagId(5)).name.is_empty());
    }

    #[test]
    fn a_bone_matched_by_hand_goes_back_to_its_name() {
        let mut form = Form::default();
        let pair: Pair = (3, "l_hand".into(), Some(7));
        assert_eq!(form.moves(&pair), Some(7));
        form.pair(&pair, None);
        assert_eq!((form.moves(&pair), form.map.len()), (None, 1));
        form.pair(&pair, Some(7));
        assert_eq!((form.moves(&pair), form.map.len()), (Some(7), 0));
    }

    #[test]
    fn another_graph_starts_over_but_for_the_search() {
        let mut form = Form { typed: "idle".into(), name: "red".into(), ..Form::default() };
        form.picked.insert("combat:idle".into());
        form.come_from(Some("jmad:elite".into()));
        assert_eq!((form.from.as_str(), form.typed.as_str()), ("jmad:elite", "idle"));
        assert!(form.picked.is_empty() && form.name.is_empty());
    }
}
