//! The Review panel in the bottom dock of every scope
//! (docs/apps/studio/guide/editor-guide-content.md, "Reviewing agent work"): the work
//! agents left for the owner's verdict, the items `review.list` answers
//! (`app::review`).
//!
//! A click on a row shows the item and opens its target
//! ([`ReviewAction::Open`]): the bitmap's image in the Textures tool, the
//! screen in the UI Screens tool, the tag in its editor. Beside the list
//! the item's note, then its picture: an image's candidate beside what
//! its slot holds now, a screen as the UI Screens tool draws it (the
//! picture `ui.render` writes). Under them **Accept**, **Discard**,
//! **Comment** (the words become the item's comment and it is
//! `changes_asked`) and, for a picture, **Regenerate** with its prompt to
//! edit. Every button is a [`ReviewAction`], the commands `review.*` runs.

use std::path::PathBuf;
use std::sync::Arc;

use bitmap_edit::LayerId;
use dear_imgui_rs::{TextureId, Ui, WindowFlags};
use map::TagId;

use super::image_gen::{picture, sample};
use super::map_list::MapListUi;
use crate::app::map_pack::Picture;
use crate::app::review::{Item, Kind, ReviewAction, State, Target};
use crate::device_build::android_key::KeyOp;
use crate::app::frame::Drawer;
use crate::app::{Action, App, Pick};
use crate::ui::controls::drawer;
use crate::theme::{self, icon};
use crate::viewport::Gpu;

/// How many frames pass between reads of which project's list this is
/// (`App::sync_reviews` reads the data root).
const SYNC_FRAMES: u32 = 120;

/// The tallest a picture is drawn in the panel.
const PICTURE_HEIGHT: f32 = 220.0;

/// The panel's UI-only state.
#[derive(Default)]
pub struct ReviewUi {
    /// The state the list is narrowed to.
    pub filter: Option<State>,
    /// Frames left to ask the dock to bring the panel to the front.
    pub focus: u8,
    /// The ids the last frame listed, for scripts and tests.
    pub shown: Vec<u64>,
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

fn tone(s: State) -> ([f32; 4], &'static str) {
    match s {
        State::Pending => (theme::ACCENT, icon::EYE),
        State::Accepted => (theme::OK, icon::CHECK),
        State::ChangesAsked => (theme::WARN, icon::ALERT),
        State::Discarded => (theme::DIM, icon::CLOSE),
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
    }
}

/// Draw the panel: the drawer's head (the mark, what waits, the state
/// filter), the items as rows and the open item beside them
/// (docs/apps/studio/design-standards.md, "Drawer panels").
pub fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut ReviewUi,
    actions: &mut Vec<Action>,
    gpu: &mut Gpu<'_>,
) {
    if st.age == 0 {
        app.sync_reviews();
    } else {
        app.poll_reviews();
    }
    st.age = (st.age + 1) % SYNC_FRAMES;
    st.shown.clear();
    let mark = drawer::mark(app, Drawer::Review);
    let list = &app.reviews;
    let mut head = drawer::head(ui, "Review", Some(&mark));
    let asked = list.count(State::ChangesAsked);
    if asked > 0 {
        head.summary(&[(format!("{asked} with changes asked"), theme::WARN)]);
    }
    let states: Vec<Option<State>> = std::iter::once(None).chain(State::ALL.map(Some)).collect();
    let options: Vec<drawer::Segment<'_>> = states
        .iter()
        .map(|s| match s {
            None => ("All", Some(list.items().len())),
            Some(s) => (s.label(), Some(list.count(*s))),
        })
        .collect();
    let on = states.iter().position(|s| *s == st.filter).unwrap_or(0);
    if let Some(i) = head.filter("State", "review-state", &options, on) {
        st.filter = states[i];
    }
    head.end();
    let rows: Vec<Item> = list
        .items()
        .iter()
        .rev()
        .filter(|i| st.filter.is_none_or(|s| i.state == s))
        .cloned()
        .collect();
    let selected = list.selected.and_then(|id| list.get(id)).cloned();
    // One empty state for the page, across the body: with no rows nothing
    // asks for a pick.
    if rows.is_empty() && selected.is_none() {
        if st.filter.is_some() && drawer::empty(ui, icon::SEARCH, "No items in this state", "Pick another state above, or All.", Some(("Show all", "review-show-all"))) {
            st.filter = None;
        } else if st.filter.is_none() {
            drawer::empty(ui, icon::INBOX, "Nothing to review", "Agents add their work here with review.add.", None);
        }
        return;
    }
    let width = (ui.content_region_avail()[0] * 0.34).clamp(220.0, 420.0);
    theme::panel_pane(ui, "##review-rows", width, WindowFlags::empty(), || {
        for item in &rows {
            st.shown.push(item.id);
            let (color, glyph) = tone(item.state);
            let id = format!("{}##review-{}", item.title, item.id);
            let tip = match &item.target {
                Some(t) => format!("{}: {}\n{}", kind_label(item.kind), item.state.label(), t.label()),
                None => format!("{}: {}", kind_label(item.kind), item.state.label()),
            };
            let hit = drawer::Row::new(&id, &item.title)
                .glyph(glyph, color)
                .meta(kind_label(item.kind), theme::FAINT)
                .selected(selected.as_ref().is_some_and(|s| s.id == item.id))
                .tip(&tip)
                .draw(ui);
            if hit.clicked {
                actions.push(Action::Review(ReviewAction::Open(item.id)));
            }
        }
    });
    drawer::beside(ui);
    theme::panel_pane(ui, "##review-item", 0.0, WindowFlags::empty(), || match &selected {
        Some(item) => detail(ui, app, st, item, actions, gpu),
        None => {
            drawer::empty(ui, icon::INBOX, "No item open", "Pick an item on the left: its target opens beside it.", None);
        }
    });
}

/// The selected item: what it is, the agent's note, its picture and the
/// verdict buttons.
fn detail(
    ui: &Ui,
    app: &mut App,
    st: &mut ReviewUi,
    item: &Item,
    actions: &mut Vec<Action>,
    gpu: &mut Gpu<'_>,
) {
    let job = item.image.as_ref().and_then(|c| c.job);
    if st.drafts_for != Some((item.id, job)) {
        st.drafts_for = Some((item.id, job));
        st.comment.clear();
        st.prompt = item
            .image
            .as_ref()
            .map(|c| c.prompt.clone())
            .unwrap_or_default();
    }
    let (color, glyph) = tone(item.state);
    ui.text(&item.title);
    ui.same_line();
    ui.text_colored(color, format!("{glyph} {}", item.state.label()));
    ui.text_disabled(match &item.target {
        Some(t) => format!("{}: {}", kind_label(item.kind), t.label()),
        None => format!("{}: no slot (made to a size)", kind_label(item.kind)),
    });
    if !item.note.is_empty() {
        theme::section(ui, "The agent's note");
        ui.text_wrapped(&item.note);
    }
    if let Some(comment) = &item.comment {
        theme::section(ui, "Your comment");
        ui.text_wrapped(comment);
    }
    // Whether the candidate can be accepted: a picture not yet made
    // cannot.
    let mut ready = true;
    match &item.target {
        Some(Target::Bitmap { bitmap, image }) => {
            theme::section(ui, "Picture");
            ready = pictures(ui, app, st, item, bitmap, *image, gpu);
        }
        Some(Target::Screen(pick)) => {
            theme::section(ui, "Screen");
            screen(ui, app, st, item, pick, actions, gpu);
        }
        Some(Target::ConceptSet(set)) => {
            ready = super::concepts::draw(ui, app, &mut st.concepts, set, actions, gpu);
        }
        Some(Target::LookProposal(id)) => {
            ready = super::look::draw(ui, app, &mut st.look, id, actions, gpu);
        }
        Some(Target::DeviceKey { op, path, .. }) => {
            theme::section(ui, "Debug key");
            ui.text_wrapped(match op {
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
            ui.text_disabled(
                "The file is checked again at Accept: one that changed since is refused.",
            );
        }
        Some(Target::Card(_)) => {
            ui.text_disabled("Its card is open in the frame: the evidence, the numbers and the rules are there.");
        }
        Some(Target::Tag(_)) => {
            ui.text_disabled("Its tag is open in its editor: the fields and the preview are there.");
        }
        Some(Target::PlanRead { draft, digest, .. }) => {
            theme::section(ui, "Read");
            ui.text_wrapped(
                "The sketch and the marks read from it are in the World's Plan layer: compare them, then approve the read or ask for changes.",
            );
            match app.plan.draft(*draft) {
                Some(d) if d.digest() == *digest => {
                    let marks = d.plan.as_ref().map_or(0, |p| p.marks().count());
                    ui.text_disabled(format!("Draft {draft}: {marks} marks, as they were when the review was asked."));
                }
                Some(_) => {
                    ui.text_colored(theme::WARN, "The draft has changed since: the agent asks again.");
                    ready = false;
                }
                None => {
                    ui.text_colored(theme::WARN, "The draft is gone (another session's): the agent asks again.");
                    ready = false;
                }
            }
        }
        None => {
            theme::section(ui, "Picture");
            let made = candidate(ui, app, st, item, gpu);
            if let Some((tex, size)) = made {
                super::controls::media_image(ui, tex, size);
            }
            ready = made.is_some();
        }
    }
    ui.separator();
    if item.state.closed() {
        ui.text_disabled(format!(
            "{}: it takes no other verdict.",
            item.state.label()
        ));
        return;
    }
    let resolve = |verdict, comment| {
        Action::Review(ReviewAction::Resolve {
            id: item.id,
            verdict,
            comment,
        })
    };
    let d = theme::off_if(ui, !ready, "The picture or draft is not ready: see the note above");
    if crate::theme::ButtonKind::Primary.draw(ui, format!("{} Accept##review-accept", icon::CHECK)) {
        actions.push(resolve(State::Accepted, None));
    }
    d.end();
    ui.set_item_tooltip(if item.image.is_some() {
        "Write the candidate into its slot and keep it: it saves with the map"
    } else if item.kind == Kind::PlanRead {
        "Approve the read as it is: the agent may generate the block-out from it"
    } else if let Some(Target::DeviceKey { op, .. }) = &item.target {
        match op {
            KeyOp::Export => "Copy this Mac's debug key to that file",
            KeyOp::Import => "Make that file this Mac's debug key",
        }
    } else {
        "Keep the work as it is"
    });
    ui.same_line();
    if crate::theme::ButtonKind::Danger.draw(ui, format!("{} Discard##review-discard", icon::CLOSE)) {
        actions.push(resolve(State::Discarded, None));
    }
    ui.set_item_tooltip(if item.image.is_some() {
        "Drop the candidate: the slot keeps what it holds"
    } else if matches!(item.target, Some(Target::DeviceKey { .. })) {
        "Nothing moves: the agent reads the verdict"
    } else {
        "Say the work is not wanted: the agent takes its edits out"
    });
    theme::section(ui, "Comment");
    ui.input_text_multiline("##review-comment", &mut st.comment, [-1.0, 48.0])
        .build();
    let d = theme::off_if(ui, st.comment.trim().is_empty(), "Write a comment first");
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Comment##review-comment-send", icon::ALERT)) {
        actions.push(resolve(
            State::ChangesAsked,
            Some(st.comment.trim().to_owned()),
        ));
        st.comment.clear();
    }
    d.end();
    ui.set_item_tooltip("Ask for changes: the agent reads the comment and sends its work again");
    if matches!(item.target, Some(Target::Bitmap { .. })) {
        theme::section(ui, "Regenerate");
        ui.input_text_multiline("##review-prompt", &mut st.prompt, [-1.0, 64.0])
            .build();
        let busy = app.imagegen.busy();
        let d = theme::off(
            ui,
            if busy {
                Some("Wait for the image being generated")
            } else if st.prompt.trim().is_empty() {
                Some("Write a prompt first")
            } else {
                None
            },
        );
        if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Regenerate##review-regenerate", icon::ZAP)) {
            actions.push(Action::Review(ReviewAction::Regenerate {
                id: item.id,
                prompt: st.prompt.trim().to_owned(),
            }));
        }
        d.end();
        ui.same_line();
        ui.text_disabled(if busy {
            "an image is being generated".to_owned()
        } else {
            format!("with {}, from this candidate", app.imagegen.source_name())
        });
    }
}

/// A picture `scale`d to the panel's picture height.
fn sized(pic: &Picture) -> [f32; 2] {
    let scale = PICTURE_HEIGHT / pic.height.max(1) as f32;
    [pic.width as f32 * scale, PICTURE_HEIGHT]
}

/// The candidate's picture on the GPU once its job has made it; else the
/// line that says where the job is. None while there is no picture.
fn candidate(
    ui: &Ui,
    app: &App,
    st: &mut ReviewUi,
    item: &Item,
    gpu: &mut Gpu<'_>,
) -> Option<(TextureId, [f32; 2])> {
    let c = item.image.as_ref()?;
    let Some(path) = &c.picture else {
        match c.job.and_then(|id| app.imagegen.job(id)) {
            Some(job) => match job.error() {
                Some(e) => {
                    crate::ui::message::line(ui, "review-1", icon::ALERT, theme::ERROR);
                    ui.same_line();
                    ui.text_wrapped(format!("The candidate failed: {}", e.message()));
                }
                None => ui.text_disabled("The candidate is being generated..."),
            },
            None => ui.text_disabled("The candidate's job is gone: regenerate it."),
        }
        return None;
    };
    if st.candidate.as_ref().is_none_or(|(p, _)| p != path) {
        st.candidate = Some((path.clone(), picture(path)));
    }
    let Some((_, Some(pic))) = &st.candidate else {
        crate::ui::message::line(ui, "review-2", &format!("{} does not read", path.display()), theme::ERROR);
        return None;
    };
    let size = sized(pic);
    st.pictures
        .picture(gpu, "review/candidate", pic)
        .map(|tex| (tex, size))
}

/// An image item: what the slot holds now, and the candidate beside it.
/// Whether there is a candidate to accept (an item with none is the slot's
/// own picture, which is).
fn pictures(
    ui: &Ui,
    app: &mut App,
    st: &mut ReviewUi,
    item: &Item,
    bitmap: &str,
    image: usize,
    gpu: &mut Gpu<'_>,
) -> bool {
    let now = match current(app, st, item.id, bitmap, image) {
        Ok(pic) => {
            let size = sized(&pic);
            st.pictures
                .picture(gpu, "review/current", &pic)
                .map(|tex| (tex, size))
        }
        Err(e) => {
            ui.text_colored(theme::ERROR, format!("{} {e}", icon::ALERT));
            None
        }
    };
    if item.image.is_none() {
        if let Some((tex, size)) = now {
            super::controls::media_image(ui, tex, size);
            ui.text_disabled("In the slot now: the work is this picture.");
        }
        return true;
    }
    let made = candidate(ui, app, st, item, gpu);
    if let Some((tex, size)) = now {
        super::controls::media_image(ui, tex, size);
        if made.is_some() {
            ui.same_line();
        }
    }
    if let Some((tex, size)) = made {
        super::controls::media_image(ui, tex, size);
        ui.text_disabled(if item.state == State::Accepted {
            "The slot holds the candidate now."
        } else {
            "Left: in the slot now. Right: the candidate, fitted to the slot."
        });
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
fn screen(
    ui: &Ui,
    app: &mut App,
    st: &mut ReviewUi,
    item: &Item,
    pick: &Pick,
    actions: &mut Vec<Action>,
    gpu: &mut Gpu<'_>,
) {
    if app.ui_screens.pick.as_ref() != Some(pick) {
        ui.text_disabled("The UI Screens tool shows another screen.");
        if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Show this screen##review-show", icon::EYE)) {
            actions.push(Action::Review(ReviewAction::Open(item.id)));
        }
        return;
    }
    if app.ui_screens.shot().is_none() {
        let why = app.ui_screens.last.clone();
        ui.text_colored(
            theme::ERROR,
            why.unwrap_or_else(|| "the screen did not draw".to_owned()),
        );
        return;
    }
    let shot = app.ui_screens.shot().expect("drawn above");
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
        super::controls::media_image(ui, tex, sized(pic));
    }
    ui.text_disabled(format!(
        "As ui.render draws it; {findings} finding{} from its checks.",
        if findings == 1 { "" } else { "s" }
    ));
}
