//! The tag's fields, and what stands over and beside them: why it cannot
//! be edited, what the last Save did, a tag from another level, and at the
//! left what the search found.

use dear_imgui_rs::{ChildFlags, PopupQueryFlags, Ui, WindowFlags};

use super::{ground, steer};
use super::{View, copy_to, find, front, jump, show};
use crate::app::disc::DiscAction;
#[cfg(feature = "native")]
use crate::app::panel_state::Panel;
use crate::app::shell::LinkPage;
use crate::app::tag_doc::{Access, TagEntry};
use crate::app::tag_view::PaneRects;
#[cfg(feature = "native")]
use crate::app::tags_side::{self, lost_query};
use crate::app::{Action, App, tag_api};
use crate::fields;
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick, across};
use crate::ui::kit::pane::window;
use crate::ui::shell::Cx;
use crate::ui::tags::{self, SheetDrawn, TagsUi, keys, layout, receipt};
use crate::ui::interact;
#[cfg(feature = "native")]
use crate::ui::{bring, states};

/// Under this the results of a search take the form's place.
const BESIDE_FROM: f32 = size::RIGHT.1[1];

/// The tag's fields over the whole of the document.
pub(super) fn draw(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let ui = cx.ui;
    let page = Area::here(ui, cx.room);
    let ([_, y], _) = page.corners();
    let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    interact::panel(ui, interact::Panel::TagData);
    if let Access::None(why) = &t.access {
        return elsewhere(cx, t, why);
    }
    if tags::coverage(cx.app.shown_tags(), t.id).is_none() {
        let act = Some(("Open Bytes", "Shows the tag as the bytes the game reads"));
        if feedback::empty(ui, "tag-open-bytes", Icon::Text, "ick has no field names for this tag", "Its bytes can still be read and changed", act, cx.room) {
            show(cx.app, View::Bytes.id());
        }
        return;
    }
    // Its dialog is the tag's in front.
    #[cfg(feature = "native")]
    if !cx.app.rests() {
        steer::draw(cx, t);
    }
    #[cfg(not(feature = "native"))]
    steer::draw(cx, t);
    #[cfg(feature = "native")]
    let dialogs = cx.studio.dialogs;
    #[cfg(not(feature = "native"))]
    let dialogs = false;
    let (app, st, actions) = (&mut *cx.app, &mut cx.studio.tags, &mut *cx.actions);
    st.data_active = true;
    st.drawn = SheetDrawn { top: y, bottom: y, ..SheetDrawn::default() };
    // A curve opens in the pane beside the form, never over it.
    st.panel.curve_docked = true;
    st.panel.block_keys |= fields::curve::is_open(&st.panel);
    pressed(ui, app, st);
    jump::draw(ui, app, st, t.id, actions);
    copy_to::draw(ui, app, st, actions);
    if let Some(query) = st.panel.find_others.take() {
        find::others(app, st, query, actions);
    }

    // The notices grow with their content. Search runs right up to the
    // document bar when there are none. The form keeps its own top inset.
    let mut dock = Dock::new(ui, page);
    dock.top_column(|column| {
        column.inset(Pad::sides(space::EDGE, 0.0), |notices| {
            notices.put(|_| {
                #[cfg(feature = "native")]
                from_elsewhere(ui, app, t);
                #[cfg(not(feature = "native"))]
                super::browser::no_editor(ui, t);
                tags::access_band(ui, app, t);
                receipt::bands(ui, app, st, t, actions);
                problem(ui, st);
            });
        });
    });
    let body = dock.rest();
    st.panel.follow_level(app, t.id);
    let restore = st.restoring();
    let mut drawn = PaneRects { path_bar: app.tag_views.live.drawn.path_bar, ..PaneRects::default() };
    st.found.alone = body.width() < BESIDE_FROM;
    let found = find::open(app, st);
    let alone = found && st.found.alone;
    if found {
        let (usual, ends) = (size::RIGHT.0, size::LEFT.1);
        let mut width = app.tag_views.live.widths.found.unwrap_or(usual).clamp(ends[0], ends[1]);
        dock.left(Len::Is(if alone { body.width() } else { width }), |hits| {
            drawn.found = Some(bounds(hits));
            window::fixed(ui, "##tag-found", hits.size(), || find::draw(ui, app, st, t.id, actions));
        });
        if !alone {
            dock.left(Len::Is(size::PANE_GAP), |grip| {
                let splitter = Splitter { id: "tag-found-width", upright: true, length: grip.height(), after: false, usual: &[usual], ends };
                if splitter.show(ui, &mut width) {
                    app.tag_views.live.widths.found = (width != usual).then_some(width);
                }
            });
        }
    }
    st.panel.beside_hits = found && !alone;
    dock.fill(|rest| {
        let form = rest.pad(Pad { left: space::ICON, top: space::GROUP, ..Pad::default() });
        form.draw(ui, |form| {
            fields_in(ui, app, st, t, form, restore, dialogs, actions);
            drawn.form = Some(bounds(form));
            let top = form.corners().0[1];
            let first = st.panel.drawn_y.iter().position(|row| *row >= top - 1.0).and_then(|i| st.panel.drawn.get(i));
            if first.is_some() || st.panel.drawn.is_empty() {
                app.tag_views.live.top_row = first.map(|d| d.path.clone());
            }
        });
    });
    let selected = st.selected(app);
    let view = &mut app.tag_views.live;
    view.drawn = drawn;
    view.class = layout::Class::of(page.width()).id();
    view.selected = selected;
    ground::follow(cx);
}

pub(super) fn bounds(area: Area) -> [f32; 4] {
    let ([left, top], [right, bottom]) = area.corners();
    [left, top, right, bottom]
}

/// The fields, scrolling on their own.
#[allow(clippy::too_many_arguments)]
fn fields_in(
    ui: &Ui,
    app: &mut App,
    st: &mut TagsUi,
    t: &TagEntry,
    area: Area,
    restore: bool,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    // The rows own Tab, Return and the arrows (`fields::cursor`): the
    // window takes no navigation of its own.
    window::scroll(ui, "##tag-form", area.size(), WindowFlags::NO_NAV_INPUTS, ChildFlags::NONE, "Field cursor owns navigation", || {
        if restore {
            ui.set_scroll_y(app.tag_views.live.scroll.form);
        }
        tags::form(ui, app, st, t.id, dialogs, actions);
        if !restore {
            app.tag_views.live.scroll.form = ui.scroll_y();
        }
    });
    st.play_reference(app);
}

/// The keys of the whole form.
fn pressed(ui: &Ui, app: &mut App, st: &mut TagsUi) {
    let Some(key) = keys::pressed(ui) else { return };
    let filtering = !st.panel.settings.search.is_empty() || st.panel.settings.changed;
    if filtering && matches!(key, "find_next" | "find_previous") {
        app.tag_views.live.find.hidden = false;
    }
    if st.panel.block_keys || ui.io().want_text_input() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) {
        return;
    }
    match key {
        "bytes" => show(app, View::Bytes.id()),
        "help" => app.open_tool_page(LinkPage::Shortcuts),
        "scope" => st.reach.ask(),
        // A jump from the keyboard lands on a row: it wears the outline.
        "jump" => {
            st.jump.open = true;
            st.panel.cursor_from_keys();
        }
        // Space is the outlined row's (a switch, a sound). With no row
        // outlined the pointer drives the page: it peeks what is under it.
        "play" if !st.panel.cursor_by_keys() => {
            let (hovered, current) = (app.frame.hovered_before.clone(), app.drawn_link().map(|l| l.address.clone()));
            crate::app::frame::peek_toggle(&mut app.frame, hovered, current, ui.io().mouse_pos());
        }
        _ => {}
    }
}

/// A line over the form with the one thing to do about it.
fn line(ui: &Ui, id: &str, level: Level, words: &str, act: &str, does: &str) -> bool {
    let button = Button::new(id, act, does).tone(Tone::Link);
    let mut hit = false;
    let row = Area::here(ui, [ui.content_region_avail()[0], size::MESSAGE_ROW]).pad(Pad { right: space::EDGE, ..Pad::default() });
    across(ui, row.size(), &[Len::REST, Len::Is(button.natural(ui))], space::WORD, |n, cell| {
        if n == 0 {
            feedback::message(ui, level, words, cell.width());
        } else {
            hit = cell.stick(Stick::Left, [cell.width(), size::button()]).draw(ui, |_| button.show(ui)).unwrap_or_default();
        }
    });
    hit
}

/// The edit just asked for was not made: why, until it is put away.
fn problem(ui: &Ui, st: &mut TagsUi) {
    if let Some(why) = &st.panel.problem
        && line(ui, "tag-problem", Level::Error, &format!("The edit was not made: {why}"), "OK", "Puts the message away")
    {
        st.panel.problem = None;
    }
}

/// The tag is read out of a level that is not the one open, which has no
/// such tag.
#[cfg(feature = "native")]
fn from_elsewhere(ui: &Ui, app: &mut App, t: &TagEntry) {
    let Some((from, open)) = app.browsing().zip(app.loaded_map()).filter(|(from, open)| from != open) else { return };
    let Some((_, key)) = front(app) else { return };
    if t.name.starts_with('#') || tag_api::find_key(&app.tags, key).is_some() {
        return;
    }
    let tag = ::workspace::edits::key_text(key);
    let name = |map: &str| app.name_of_map(map);
    let words = format!("From {}. Not in {}.", name(from), name(open));
    if line(ui, "tag-bring-in", Level::Info, &words, "Bring it in", "Copies the tag and what it uses into the open level") {
        bring::open(app, &tag, false);
    }
}

/// The open level names the tag and does not hold it: why, and the level
/// that does.
#[cfg_attr(not(feature = "native"), allow(unused_variables))]
pub(super) fn elsewhere(cx: &mut Cx<'_, '_>, t: &TagEntry, why: &str) {
    #[cfg(feature = "native")]
    let act = t.elsewhere.as_ref().map(|map| format!("Show it in {map}"));
    // The map that holds it is opened from Home.
    #[cfg(not(feature = "native"))]
    let act: Option<String> = None;
    let act = act.as_deref().map(|words| (words, "Opens the tag in the level that holds it"));
    if !feedback::empty(cx.ui, "tag-elsewhere", Icon::Level, "Nothing to show of this tag here", why, act, cx.room) {
        return;
    }
    #[cfg(feature = "native")]
    show_there(cx, t);
}

/// Open `t` in the level that holds it.
#[cfg(feature = "native")]
fn show_there(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let Some(map) = &t.elsewhere else { return };
    let found = cx.app.disc_index.borrow_mut().index(cx.app).data_home(cx.app, map, t);
    match found {
        Ok(tag) => cx.actions.push(Action::Disc(DiscAction::Open { map: map.clone(), tag, field: None })),
        Err(why) => cx.app.error(why),
    }
}

/// The document of a link whose tag is not in the document shown: it is
/// being read, there is nothing to read, or the open level has none.
#[cfg(feature = "native")]
pub(in crate::ui::screens) fn missing(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let level = cx.app.loaded_map().filter(|_| cx.app.browsing().is_none() && cx.app.loaded_halo1().is_none());
    let lost = level.zip(front(cx.app)).filter(|_| cx.app.loading().is_none()).map(|(map, (_, key))| (tags_side::lost_tag(map), key.path.clone()));
    let Some(((title, hint), path)) = lost else {
        states::panel(ui, cx.app, Panel::Inspector);
        return;
    };
    let act = Some(("Find by name", "Searches every tag for its name"));
    if feedback::empty(ui, "tag-lost-find", Icon::Search, &title, &hint, act, cx.room) {
        let query = serde_json::json!({ "query": format!("#{}", lost_query(&path)) });
        if cx.app.dialog_set("command-bar", true, &query, true).is_err() {
            cx.app.error("The search cannot be opened now");
        }
    }
}

#[cfg(not(feature = "native"))]
pub(in crate::ui::screens) fn missing(cx: &mut Cx<'_, '_>) {
    let map = cx.app.loaded_map().unwrap_or("the open map").to_owned();
    feedback::empty(cx.ui, "tag-lost", Icon::Search, &format!("This tag is not in {map}"), "Open the map that has it", None, cx.room);
}
