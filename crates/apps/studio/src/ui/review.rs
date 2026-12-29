//! The details and owner controls for a review entry in History.

use std::sync::Arc;

use bitmap_edit::LayerId;
use dear_imgui_rs::{Key, StyleVar, TextureId, Ui};
use map::TagId;

use super::small_picture::{picture, sample};
use super::map_list::MapListUi;
use crate::app::file_pictures::{FilePictures, Seen};
use crate::app::map_pack::Picture;
use crate::app::review::{Item, Kind, ReviewAction, State, Target};
use crate::device_build::android_key::KeyOp;
use crate::app::{Action, App, Pick};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Pad, column_wide, flow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// The panel's UI-only state.
#[derive(Default)]
pub struct ReviewUi {
    /// Whether the current proposal can be accepted.
    ready: bool,
    /// The comment and the prompt being typed, and the item and candidate
    /// job they are for.
    comment: String,
    prompt: String,
    drafts_for: Option<(u64, Option<u64>)>,
    pictures: MapListUi,
    /// The candidates' pictures, by their files.
    candidate: Option<FilePictures>,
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

pub(in crate::ui) fn draw(cx: &mut Cx<'_, '_>, st: &mut ReviewUi, item: &Item, room: [f32; 2], verdicts_here: bool) {
    let ui = cx.ui;
    Area::here(ui, room).scroll(ui, "##review-item", |page| {
        page.inset(Pad::all(space::edge()), |body| {
            body.gap(space::icon());
            let ready = st.drafts_for.is_some_and(|(id, job)| id == item.id && job == item.image.as_ref().and_then(|c| c.job)) && st.ready;
            if verdicts_here && !item.state.closed() {
                body.put(|width| draw_verdicts(cx, item, ready, width));
            }
            // One under another from the same edge, each clear of the last.
            body.put(|width| ui.group(|| {
                let _gap = ui.push_style_var(StyleVar::ItemSpacing([space::icon(); 2]));
                detail(ui, cx.app, st, item, cx.actions, cx.gpu, width);
            }));
        });
    });
}

fn draw_verdicts(cx: &mut Cx<'_, '_>, item: &Item, ready: bool, width: f32) {
    let ui = cx.ui;
    let [keeps, drops] = verdicts(item);
    let off = (!ready).then_some("Its picture or its draft is not ready");
    let io = ui.io();
    let keep_key = cx.focused && ready && !io.want_text_input() && !ui.is_any_item_active()
        && !io.key_super() && !io.key_ctrl() && !io.key_alt() && !io.key_shift()
        && ui.is_key_pressed_with_repeat(Key::K, false);
    let buttons = [
        Button::new("review-accept", "Accept", keeps).icon(Icon::Done).tone(Tone::Primary).off(off),
        Button::new("review-discard", "Discard", drops).tone(Tone::Danger),
    ];
    let sizes = buttons.each_ref().map(|button| [button.natural(ui), size::button()]);
    let mut accept = keep_key;
    let mut discard = false;
    flow(ui, width, [space::icon(); 2], &sizes, |n, cell| {
        let clicked = buttons[n].clone().width(cell.width()).show(ui);
        match n {
            0 => accept |= clicked,
            _ => discard |= clicked,
        }
    });
    if accept {
        cx.actions.push(resolve(item.id, State::Accepted, None));
    }
    if discard {
        cx.actions.push(resolve(item.id, State::Discarded, None));
    }
}

fn resolve(id: u64, verdict: State, comment: Option<String>) -> Action {
    Action::Review(ReviewAction::Resolve { id, verdict, comment })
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
    // What a part is, clear of the one over it.
    let head = |words: &str| column_wide(ui, w, |column| {
        column.space(space::word());
        column.put(|width| paragraph(ui, words, t::DIM, width));
        column.space(space::icon());
    });
    let says = |words: &str| paragraph(ui, words, t::TEXT, w);
    let about = match &item.target {
        Some(target) => format!("{}: {}", kind_label(item.kind), target.label()),
        None => format!("{}: no slot (made to a size)", kind_label(item.kind)),
    };
    let title = format!("{}: {}", item.title, item.state.label().to_lowercase());
    column_wide(ui, w, |heading| {
        let marker = Area::here(ui, [size::ICON; 2]);
        icon::draw(ui, mark(item.state), marker.corners().0);
        heading.inset(Pad { left: size::ICON + space::icon(), ..Pad::default() }, |label| {
            label.put(|width| paragraph(ui, &title, t::TEXT, width));
        });
    });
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
        Some(Target::Card(_)) => says("Open it to see the evidence, the numbers and the rules."),
        Some(Target::Tag(_)) => says("Open it to see its fields and preview."),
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
                draw_picture(ui, tex, size);
            }
            ready = made.is_some();
        }
    }
    st.ready = ready;
    if item.state.closed() {
        return;
    }
    let area = [w.min(size::FORM_W), size::DIALOG_FOOT];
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
fn sized(pic: &Picture, width: f32) -> [f32; 2] {
    let pixels = [pic.width.max(1) as f32, pic.height.max(1) as f32];
    let height = size::SCREEN_STRIP[1];
    let scale = (width / pixels[0]).min(height / pixels[1]);
    [(pixels[0] * scale).min(width), (pixels[1] * scale).min(height)]
}

fn draw_picture(ui: &Ui, tex: TextureId, size: [f32; 2]) {
    Area::here(ui, size).draw(ui, |area| crate::ui::kit::tile::media_image(ui, tex, area.size()));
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
    let read = st.candidate.get_or_insert_with(|| FilePictures::at_most(2));
    let pic = match read.get(path, None, app.reads_kept_aside(), picture) {
        Seen::Is(pic) => pic,
        Seen::Reading => {
            paragraph(ui, "The picture is being read", t::DIM, w);
            return None;
        }
        Seen::Unreadable => {
            feedback::explain(ui, Level::Error, &format!("{} does not read", path.display()), w);
            return None;
        }
    };
    let size = sized(&pic, w);
    st.pictures.picture(gpu, "review/candidate", &pic).map(|tex| (tex, size))
}

/// An image item: what the slot holds now, and the candidate beside it.
/// Whether there is a candidate to accept (an item with none is the slot's
/// own picture, which is).
#[allow(clippy::too_many_arguments)]
fn pictures(ui: &Ui, app: &mut App, st: &mut ReviewUi, item: &Item, bitmap: &str, image: usize, gpu: &mut Gpu<'_>, w: f32) -> bool {
    let now = match current(app, st, item.id, bitmap, image) {
        Ok(pic) => {
            let size = sized(&pic, w);
            st.pictures.picture(gpu, "review/current", &pic).map(|tex| (tex, size))
        }
        Err(e) => {
            feedback::explain(ui, Level::Error, &e, w);
            None
        }
    };
    if item.image.is_none() {
        if let Some((tex, size)) = now {
            draw_picture(ui, tex, size);
            paragraph(ui, "In the slot now: the work is this picture", t::DIM, w);
        }
        return true;
    }
    let made = candidate(ui, app, st, item, gpu, w);
    let pictures: Vec<_> = now.into_iter().chain(made).collect();
    let sizes: Vec<_> = pictures.iter().map(|&(_, size)| size).collect();
    flow(ui, w, [space::word(), space::icon()], &sizes, |n, area| {
        crate::ui::kit::tile::media_image(ui, pictures[n].0, area.size());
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
        draw_picture(ui, tex, sized(pic, w));
    }
    let words = format!("{findings} {} from its checks", if findings == 1 { "problem" } else { "problems" });
    paragraph(ui, &words, t::DIM, w);
}
