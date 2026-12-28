//! The Review pane at the window's foot
//! (docs/apps/studio/agent-api/agent-api-media.md, "Reviews"): the work
//! agents left for the owner's verdict, the items `review.list` answers
//! (`app::review`).
//!
//! A click on a row shows the item and opens its target
//! ([`ReviewAction::Open`]): the bitmap's image in the Textures tool, the
//! screen in the UI Screens tool, the tag in its editor. Beside the list
//! the item's note, then its picture: an image's candidate beside what
//! its slot holds now, a screen as the UI Screens tool draws it (the
//! picture `ui.render` writes). **Accept** and **Discard** stand over both.
//! Under the picture **Send** (the words become the item's comment and it is
//! `changes_asked`) and, for a picture, **Make it again** with its prompt to
//! edit. Every button is a [`ReviewAction`], the commands `review.*` runs.

use std::path::PathBuf;
use std::sync::Arc;

use bitmap_edit::LayerId;
use dear_imgui_rs::{TextureId, Ui};
use map::TagId;

use super::small_picture::{picture, sample};
use super::map_list::MapListUi;
use crate::app::map_pack::Picture;
use crate::app::review::{Item, Kind, ReviewAction, State, Target};
use crate::device_build::android_key::KeyOp;
use crate::app::{Action, App, Pick};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::pane;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, scroll, tight};
use crate::ui::kit::words::paragraph;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// How many frames pass between reads of which project's list this is
/// (`App::sync_reviews` reads the data root).
const SYNC_FRAMES: u32 = 120;

const FILTER_W: f32 = 160.0;

/// The tallest a picture is drawn in the panel.
const PICTURE_HEIGHT: f32 = 220.0;

/// The panel's UI-only state.
#[derive(Default)]
pub struct ReviewUi {
    /// The state the list is narrowed to.
    pub filter: Option<State>,
    /// The ids the last frame listed, for scripts and tests.
    pub shown: Vec<u64>,
    /// What the open item is about could be drawn: Accept waits for it.
    ready: bool,
    age: u32,
    /// The comment and the prompt being typed, and the item and candidate
    /// job they are for.
    comment: String,
    prompt: String,
    drafts_for: Option<(u64, Option<u64>)>,
    pictures: MapListUi,
    /// The candidate's picture, by its file.
    candidate: Option<(PathBuf, Option<Arc<Picture>>)>,
    /// The slot's bitmap, by the item and the map's revision.
    slot: Option<((u64, u64), Result<TagId, String>)>,
    /// What the slot holds now, by the bitmap's generation, tag, image and
    /// revision.
    current: Option<((u64, TagId, usize, u64), Arc<Picture>)>,
    /// The screen as last drawn, by the item and the shot's revision.
    screen: Option<((u64, u64), Arc<Picture>)>,
    /// A concept set's pictures (`ui::concepts`).
    concepts: super::concepts::ConceptUi,
    /// A look proposal's previews and outlines (`ui::look`).
    look: super::look::LookUi,
}

fn mark(s: State) -> Icon {
    match s {
        State::Pending => Icon::Clock,
        State::Accepted => Icon::Done,
        State::ChangesAsked => Icon::Warning,
        State::Discarded => Icon::Close,
    }
}

fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Image => "Image",
        Kind::Screen => "Screen",
        Kind::Tag => "Tag",
        Kind::Reference => "Card",
        Kind::PlanRead => "Sketch read",
        Kind::ConceptSet => "Concepts",
        Kind::LookProposal => "Look",
        Kind::DeviceKey => "Debug key",
        Kind::ChangeSet => "Changes",
    }
}

/// Draw the pane: the state its list is narrowed to and the verdict on the
/// open item over the items and that item.
pub(super) fn draw(cx: &mut Cx<'_, '_>, st: &mut ReviewUi) {
    let ui = cx.ui;
    let [w, h] = cx.room;
    if st.age == 0 {
        cx.app.sync_reviews();
    } else {
        cx.app.poll_reviews();
    }
    st.age = (st.age + 1) % SYNC_FRAMES;
    st.shown.clear();
    let list = &cx.app.reviews;
    if list.items().is_empty() {
        feedback::empty(ui, "review-none", Icon::Done, "Nothing to review", "What an agent makes for you to look at is listed here", None, [w, h]);
        return;
    }
    let rows: Vec<Item> = list.items().iter().rev().filter(|i| st.filter.is_none_or(|s| i.state == s)).cloned().collect();
    let open = list.selected.and_then(|id| list.get(id)).cloned();
    tools(cx, st, open.as_ref(), w);
    let h = (h - size::PANE_TOOLS).max(1.0);
    if rows.is_empty() && open.is_none() {
        if feedback::empty(ui, "review-show-all", Icon::Filter, "None of them is in this state", "", Some(("Show all", "Lists every item")), [w, h]) {
            st.filter = None;
        }
        return;
    }
    let [x, y] = ui.cursor_screen_pos();
    let side = (w * 0.34).clamp(200.0, 360.0).min(w * 0.5).floor();
    scroll(ui, "##review-rows", [side, h], || {
        tight(ui, || {
            for item in &rows {
                st.shown.push(item.id);
                let about = item.target.as_ref().map_or_else(String::new, Target::label);
                let does = format!("{}\n{about}", item.state.label());
                let on = open.as_ref().is_some_and(|o| o.id == item.id);
                let id = format!("review-{}", item.id);
                let row = Row::new(&id, &item.title).list().icon(mark(item.state)).note(kind_label(item.kind)).does(&does).selected(on, cx.focused);
                if row.show(ui).clicked {
                    cx.actions.push(Action::Review(ReviewAction::Open(item.id)));
                }
            }
        });
    });
    fill(&theme::paint(), [x + side, y], [x + side + 1.0, y + h], t::LINE);
    ui.set_cursor_screen_pos([x + side + 1.0, y]);
    let room = [(w - side - 1.0).max(1.0), h];
    let Some(item) = open else {
        feedback::empty(ui, "review-pick", Icon::Done, "Pick one of them", "What it is about opens beside it", None, room);
        return;
    };
    scroll(ui, "##review-item", room, || {
        pane::inset(ui, ui.content_region_avail()[0], |w| detail(ui, cx.app, st, &item, cx.actions, cx.gpu, w));
    });
}

/// Why the open item takes no verdict now.
fn closed(st: &ReviewUi, item: Option<&Item>) -> Option<String> {
    match item {
        None => Some("Pick an item first".to_owned()),
        Some(item) if item.state.closed() => Some(format!("{}: it takes no other verdict", item.state.label())),
        Some(_) if !st.ready => Some("Its picture or its draft is not ready".to_owned()),
        Some(_) => None,
    }
}

fn resolve(id: u64, verdict: State, comment: Option<String>) -> Action {
    Action::Review(ReviewAction::Resolve { id, verdict, comment })
}

fn tools(cx: &mut Cx<'_, '_>, st: &mut ReviewUi, open: Option<&Item>, w: f32) {
    let ui = cx.ui;
    let list = &cx.app.reviews;
    let off = closed(st, open);
    // A picture that is not ready can still be thrown away.
    let shut = off.as_deref().filter(|_| open.is_none_or(|item| item.state.closed()));
    let [keeps, drops] = open.map_or(["", ""], verdicts);
    let accept = Button::new("review-accept", "Accept", keeps).icon(Icon::Done).off(off.as_deref());
    let discard = Button::new("review-discard", "Discard", drops).tone(Tone::Danger).off(shut);
    bar::pane_tools(ui, w, accept.natural(ui) + space::icon() + discard.natural(ui), |end| match end {
        End::Left => {
            let states: Vec<Option<State>> = std::iter::once(None).chain(State::ALL.map(Some)).collect();
            let words: Vec<String> = states
                .iter()
                .map(|s| match s {
                    None => format!("Every state  {}", list.items().len()),
                    Some(s) => format!("{}  {}", s.label(), list.count(*s)),
                })
                .collect();
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let on = states.iter().position(|s| *s == st.filter).unwrap_or(0);
            let tip = Tip::new("State", "Lists the items in one state, or all of them");
            if let Some(i) = Combo::new("review-state", tip, words[on], FILTER_W).bar().choose(ui, &words, on) {
                st.filter = states[i];
            }
        }
        End::Right => {
            let Some(item) = open else { return };
            bar::action_group_spaced(ui, space::icon(), |row| {
                if row.item(accept.natural(ui), |ui| bar::centred(ui, size::button(), || accept.show(ui))) {
                    cx.actions.push(resolve(item.id, State::Accepted, None));
                }
                if row.item(discard.natural(ui), |ui| bar::centred(ui, size::button(), || discard.show(ui))) {
                    cx.actions.push(resolve(item.id, State::Discarded, None));
                }
            });
        }
    });
}

/// What Accept and Discard do with `item`.
fn verdicts(item: &Item) -> [&'static str; 2] {
    if item.image.is_some() {
        return ["Puts the new picture in its slot. It is saved with the map", "Drops the new picture. The slot keeps what it holds"];
    }
    match &item.target {
        Some(Target::DeviceKey { op: KeyOp::Export, .. }) => ["Copies this Mac's debug key to that file", "Moves nothing. The agent reads the verdict"],
        Some(Target::DeviceKey { op: KeyOp::Import, .. }) => ["Makes that file this Mac's debug key", "Moves nothing. The agent reads the verdict"],
        Some(Target::ChangeSet(_)) => ["Makes these edits in your level, as one step of Undo. Nothing is saved yet", "Leaves your level as it is"],
        _ if item.kind == Kind::PlanRead => ["Approves the read. The agent may build the block-out from it", "Says it is not wanted. The agent takes its edits out"],
        _ => ["Keeps the work as it is", "Says it is not wanted. The agent takes its edits out"],
    }
}

/// The open item: what it is, the agent's note, its picture, and the words
/// that go back to the agent.
fn detail(ui: &Ui, app: &mut App, st: &mut ReviewUi, item: &Item, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>, w: f32) {
    let job = item.image.as_ref().and_then(|c| c.job);
    if st.drafts_for != Some((item.id, job)) {
        st.drafts_for = Some((item.id, job));
        st.comment.clear();
        st.prompt = item.image.as_ref().map(|c| c.prompt.clone()).unwrap_or_default();
    }
    let head = |words: &str| paragraph(ui, words, t::DIM, w);
    let says = |words: &str| paragraph(ui, words, t::TEXT, w);
    let about = match &item.target {
        Some(target) => format!("{}: {}", kind_label(item.kind), target.label()),
        None => format!("{}: no slot (made to a size)", kind_label(item.kind)),
    };
    let [x, y] = ui.cursor_screen_pos();
    icon::draw(ui, mark(item.state), [x, y]);
    ui.set_cursor_screen_pos([x + size::ICON + space::ICON, y]);
    let title = format!("{}: {}", item.title, item.state.label().to_lowercase());
    paragraph(ui, &title, t::TEXT, w - size::ICON - space::ICON);
    head(&about);
    if !item.note.is_empty() {
        head("The agent's note");
        says(&item.note);
    }
    if let Some(comment) = &item.comment {
        head("Your comment");
        says(comment);
    }
    // A picture that is not made yet cannot be accepted.
    let mut ready = true;
    match &item.target {
        Some(Target::Bitmap { bitmap, image }) => ready = pictures(ui, app, st, item, bitmap, *image, gpu, w),
        Some(Target::Screen(pick)) => screen(ui, app, st, item, pick, actions, gpu, w),
        Some(Target::ConceptSet(set)) => ready = super::concepts::draw(ui, app, &mut st.concepts, set, actions, gpu),
        Some(Target::LookProposal(id)) => ready = super::look::draw(ui, app, &mut st.look, id, actions, gpu),
        Some(Target::ChangeSet(set)) if item.state.closed() => {
            // Compared with what came of it, it would say nothing.
            if let Ok(set) = app.change_set(set) {
                head(&format!("{} edits, made in {}", set.entries.len(), app.name_of_map(&set.level)));
            }
        }
        Some(Target::ChangeSet(set)) => ready = super::change_set::draw(ui, app, set, actions, w),
        Some(Target::DeviceKey { op, path, .. }) => {
            says(&match op {
                KeyOp::Export => format!(
                    "Accept copies this Mac's Android debug key to {path}. Move that file to \
                     the other Mac and import it there."
                ),
                KeyOp::Import => format!(
                    "Accept makes the keystore at {path} this Mac's Android debug key, so \
                     Quest APKs built here update an app it installed. The key this Mac has \
                     is kept beside it as a backup."
                ),
            });
            head("The file is checked again at Accept: one that changed since is refused.");
        }
        Some(Target::Card(_)) => says("Its card is open in the document: the evidence, the numbers and the rules are there."),
        Some(Target::Tag(_)) => says("Its tag is open in the document: the fields and the preview are there."),
        Some(Target::PlanRead { draft, digest, .. }) => {
            says("The sketch and the marks read from it are in the World's Plan layer: compare them, then approve the read or ask for changes.");
            match app.plan.draft(*draft) {
                Some(d) if d.digest() == *digest => {
                    let marks = d.plan.as_ref().map_or(0, |p| p.marks().count());
                    head(&format!("Draft {draft}: {marks} marks, as they were when the review was asked."));
                }
                gone => {
                    ready = false;
                    let why = if gone.is_some() { "The draft has changed since: the agent asks again." } else { "The draft is gone (another session's): the agent asks again." };
                    feedback::explain(ui, Level::Warning, why, w);
                }
            }
        }
        None => {
            let made = candidate(ui, app, st, item, gpu, w);
            if let Some((tex, size)) = made {
                crate::ui::kit::tile::media_image(ui, tex, size);
            }
            ready = made.is_some();
        }
    }
    st.ready = ready;
    if item.state.closed() {
        return;
    }
    let area = [w.min(size::FORM_W), 48.0];
    head("Ask for changes");
    field::area(ui, "review-comment", Tip::new("What to change", "The agent reads it and sends its work again"), &mut st.comment, area);
    let none = st.comment.trim().is_empty().then_some("Write what to change first");
    if Button::new("review-comment-send", "Send", "Sends the item back to the agent with your words").off(none).show(ui) {
        actions.push(resolve(item.id, State::ChangesAsked, Some(st.comment.trim().to_owned())));
        st.comment.clear();
    }
    if !matches!(item.target, Some(Target::Bitmap { .. })) {
        return;
    }
    head("Make the picture again");
    field::area(ui, "review-prompt", Tip::new("What to draw", "The words the picture is made from"), &mut st.prompt, area);
    let busy = app.imagegen.busy();
    let off = if busy {
        Some("Another picture is being made")
    } else {
        st.prompt.trim().is_empty().then_some("Write what to draw first")
    };
    if Button::new("review-regenerate", "Make it again", "Makes another picture from this one and these words").off(off).show(ui) {
        actions.push(Action::Review(ReviewAction::Regenerate { id: item.id, prompt: st.prompt.trim().to_owned() }));
    }
    head(&if busy { "A picture is being made".to_owned() } else { format!("With {}, from this picture", app.imagegen.source_name()) });
}

/// A picture `scale`d to the panel's picture height.
fn sized(pic: &Picture) -> [f32; 2] {
    let scale = PICTURE_HEIGHT / pic.height.max(1) as f32;
    [pic.width as f32 * scale, PICTURE_HEIGHT]
}

/// The candidate's picture on the GPU once its job has made it; else the
/// line that says where the job is. None while there is no picture.
fn candidate(ui: &Ui, app: &App, st: &mut ReviewUi, item: &Item, gpu: &mut Gpu<'_>, w: f32) -> Option<(TextureId, [f32; 2])> {
    let c = item.image.as_ref()?;
    let Some(path) = &c.picture else {
        match c.job.and_then(|id| app.imagegen.job(id)) {
            Some(job) => match job.error() {
                Some(e) => feedback::explain(ui, Level::Error, &format!("The picture failed: {}", e.message()), w),
                None => paragraph(ui, "The picture is being made", t::DIM, w),
            },
            None => feedback::explain(ui, Level::Warning, "The picture was never made: make it again", w),
        }
        return None;
    };
    if st.candidate.as_ref().is_none_or(|(p, _)| p != path) {
        st.candidate = Some((path.clone(), picture(path)));
    }
    let Some((_, Some(pic))) = &st.candidate else {
        feedback::explain(ui, Level::Error, &format!("{} does not read", path.display()), w);
        return None;
    };
    let size = sized(pic);
    st.pictures.picture(gpu, "review/candidate", pic).map(|tex| (tex, size))
}

/// An image item: what the slot holds now, and the candidate beside it.
/// Whether there is a candidate to accept (an item with none is the slot's
/// own picture, which is).
#[allow(clippy::too_many_arguments)]
fn pictures(ui: &Ui, app: &mut App, st: &mut ReviewUi, item: &Item, bitmap: &str, image: usize, gpu: &mut Gpu<'_>, w: f32) -> bool {
    let now = match current(app, st, item.id, bitmap, image) {
        Ok(pic) => {
            let size = sized(&pic);
            st.pictures.picture(gpu, "review/current", &pic).map(|tex| (tex, size))
        }
        Err(e) => {
            feedback::explain(ui, Level::Error, &e, w);
            None
        }
    };
    if item.image.is_none() {
        if let Some((tex, size)) = now {
            crate::ui::kit::tile::media_image(ui, tex, size);
            paragraph(ui, "In the slot now: the work is this picture", t::DIM, w);
        }
        return true;
    }
    let made = candidate(ui, app, st, item, gpu, w);
    bar::action_group(ui, |row| {
        for (tex, size) in now.into_iter().chain(made) {
            row.item(size[0], |ui| crate::ui::kit::tile::media_image(ui, tex, size));
        }
    });
    if made.is_some() {
        let words = if item.state == State::Accepted { "The slot holds the new picture" } else { "What the slot holds, then the new picture fitted to it" };
        paragraph(ui, words, t::DIM, w);
    }
    made.is_some()
}

/// What image `image` of `bitmap` holds now, as a picture.
fn current(
    app: &mut App,
    st: &mut ReviewUi,
    item: u64,
    bitmap: &str,
    image: usize,
) -> Result<Arc<Picture>, String> {
    // The bitmap is looked up by name once for the item and the map's
    // revision, not every frame.
    let slot = (item, app.session.world_rev());
    if st.slot.as_ref().is_none_or(|(k, _)| *k != slot) {
        let tag = app
            .resolve_bitmap(bitmap)
            .and_then(|tag| app.ensure_bitmap(tag).map(|()| tag));
        st.slot = Some((slot, tag));
    }
    let tag = st.slot.as_ref().expect("set above").1.clone()?;
    if !app.textures.open.contains_key(&tag) {
        app.ensure_bitmap(tag)?;
    }
    let open = &app.textures.open[&tag];
    let info = open
        .images
        .get(image)
        .ok_or_else(|| format!("{} has no image {image}", open.name))?;
    let layer = open
        .bitmap
        .layer(LayerId::new(image as u32, 0, 0))
        .ok_or_else(|| format!("image {image} of {} is not decoded", open.name))?;
    let key = (app.textures.generation, tag, image, open.bitmap.rev());
    if let Some((k, pic)) = &st.current
        && *k == key
    {
        return Ok(Arc::clone(pic));
    }
    let pic = Arc::new(sample(info.width, info.height, |x, y| layer.canvas.pixel(x, y)));
    st.current = Some((key, Arc::clone(&pic)));
    Ok(pic)
}

/// A screen item: the screen as the UI Screens tool draws it, while the
/// tool shows this item's screen.
#[allow(clippy::too_many_arguments)]
fn screen(ui: &Ui, app: &mut App, st: &mut ReviewUi, item: &Item, pick: &Pick, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>, w: f32) {
    if app.ui_screens.pick.as_ref() != Some(pick) {
        paragraph(ui, "The document shows another screen", t::DIM, w);
        if Button::new("review-show", "Show this screen", "Opens it in the document").show(ui) {
            actions.push(Action::Review(ReviewAction::Open(item.id)));
        }
        return;
    }
    let Some(shot) = app.ui_screens.shot() else {
        let why = app.ui_screens.last.clone().unwrap_or_else(|| "The screen did not draw".to_owned());
        feedback::explain(ui, Level::Error, &why, w);
        return;
    };
    let key = (item.id, shot.rev);
    if st.screen.as_ref().is_none_or(|(k, _)| *k != key) {
        let pic = Picture {
            width: shot.canvas.width,
            height: shot.canvas.height,
            rgba: shot.canvas.rgba.clone(),
        };
        st.screen = Some((key, Arc::new(pic)));
    }
    let findings = shot.findings.len();
    if let Some((_, pic)) = &st.screen
        && let Some(tex) = st.pictures.picture(gpu, "review/screen", pic)
    {
        crate::ui::kit::tile::media_image(ui, tex, sized(pic));
    }
    let words = format!("{findings} {} from its checks", if findings == 1 { "problem" } else { "problems" });
    paragraph(ui, &words, t::DIM, w);
}
