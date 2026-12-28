//! A tag's right-click menu in the Library (docs/apps/studio/design/tags.md,
//! "Library"). What needs the tag's own document, such as its file, waits
//! for a level that has it, and says so. What a page has not says so too.

use dear_imgui_rs::Ui;
use map::TagId;

use super::LibraryUi;
#[cfg(feature = "native")]
use crate::app::disc::DiscAction;
use crate::app::graph::Address;
use crate::app::interact::{Payload, Target as DropTarget};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::touch::Touch;
use crate::ui::picture_actions;
#[cfg(feature = "native")]
use crate::app::picture_actions::Subject;
#[cfg(feature = "native")]
use crate::asset_maker::references::Target;
use crate::ui::bring;
#[cfg(feature = "native")]
use crate::ui::frame;

/// What a row was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Do {
    Open,
    Place,
    Beside(TagId),
    Uses,
    Copy,
    Take,
    Put(TagId),
    Export(TagId),
    Favourite(TagId),
    Path,
    MakePicture(bool),
}

/// Why the open level's own document cannot do it.
const ELSEWHERE: &str = "Open a level that has it first";

/// Object actions stay on the owner. Its parts keep the full tag menu.
pub(super) fn object(ui: &Ui, app: &App, at: &Touch, address: &str, id: Option<TagId>) -> Option<Do> {
    let _menu = menu::context(ui, &format!("library-row-{address}"), at)?;
    let Ok(Address::Tag { key, .. }) = Address::parse(address) else { return None };
    let place = app.world_tool_off(WorldTool::Place).or_else(|| {
        if matches!(&key.group.0, b"scnr" | b"sky " | b"wgit" | b"wgtz" | b"wigl" | b"hudg") {
            return Some("This kind of object cannot be placed in a level".to_owned());
        }
        app.drop_check(&Payload::Tag(address.into()), &DropTarget::Viewport { at: [0.0; 3] }).err()
    });
    let away = (id.is_none() && cfg!(not(feature = "native"))).then_some(ELSEWHERE);
    let package = if let Some(id) = id {
        app.browsing().map(|_| "Go back to the open level first").or_else(|| app.put_refusal(id))
    } else {
        away.or_else(|| app.loaded_map().is_none().then_some("Open a level first"))
    };
    let mut asked = None;
    for (key, name, icon, help, why, ask) in [
        ("open", "Open", Icon::Open, "Open its settings in a tab", None, Do::Open),
        ("place", "Place", Icon::Insert, "Click in the level to place this object", place.as_deref(), Do::Place),
        ("copy", "Copy", Icon::Copy, "Copy the object reference", None, Do::Path),
        ("uses", "Find uses", Icon::Link, "Show where this object is used", away, Do::Uses),
        ("add", "Add to package", Icon::Package,
            if id.is_some() { "Save its changes in the current package" } else { "Bring it and its parts into the level's package" },
            package, id.map_or(Do::Take, Do::Put)),
    ] {
        if MenuRow::new(&format!("library-object-{key}"), name).icon(icon).does(help).off(why).show(ui) {
            asked = Some(ask);
        }
    }
    asked
}

/// Why the browser cannot, if this is the browser.
const fn page_has_none(why: &'static str) -> Option<&'static str> {
    if cfg!(feature = "native") { None } else { Some(why) }
}

const NO_EXPORT: Option<&str> = page_has_none("Not in the browser: the files a tag is taken out as are written by h2studio");
const NO_FAVOURITES: Option<&str> = page_has_none("Not in the browser: favourites are kept with the tag library, on this computer");

/// The menu of the row just drawn, `at`, of the tag at `address`, `id` in
/// the open level when that has it. Called straight after the row.
pub(super) fn show(ui: &Ui, app: &App, at: &Touch, address: &str, id: Option<TagId>) -> Option<Do> {
    let _menu = menu::context(ui, &format!("library-row-{address}"), at)?;
    let away = id.is_none().then_some(ELSEWHERE);
    let mut asked = None;
    if MenuRow::new("library-row-open", "Open").does("Opens it, and keeps its tab").icon(Icon::Open).show(ui) {
        asked = Some(Do::Open);
    }
    if MenuRow::new("library-row-beside", "Open in a new tab").does("Keeps the tag in front too").icon(Icon::New).off(away).show(ui) {
        asked = id.map(Do::Beside);
    }
    // The page opens and copies the open map's tags, and the native build the
    // tree's.
    let not_here = away.filter(|_| cfg!(not(feature = "native")));
    if MenuRow::new("library-row-uses", "What uses it").does("Opens it with the tags and levels that use it, and frames its placements in the level's picture").icon(Icon::Link).off(not_here).show(ui) {
        asked = Some(Do::Uses);
    }
    menu::rule(ui);
    if MenuRow::new("library-row-copy", "Make a copy\u{2026}").does("Copies the tag to a path of its own").icon(Icon::Duplicate).off(not_here).show(ui) {
        asked = Some(Do::Copy);
    }
    if let Ok(Address::Tag { key, .. }) = Address::parse(address)
        && matches!(&key.group.0, b"bitm" | b"shad")
    {
        if let Some(update) = picture_actions::choices(ui, None) {
            asked = Some(Do::MakePicture(update));
        }
        menu::rule(ui);
    }
    let words = app.loaded_map().map_or_else(|| "Bring into the level\u{2026}".to_owned(), |m| format!("Bring into {m}\u{2026}"));
    let why = match (app.loaded_map(), id) {
        (None, _) => Some("Open a level first"),
        (_, Some(_)) => Some("The open level has it"),
        _ => None,
    };
    if MenuRow::new("library-row-take", &words).does("Copies the tag and what it uses into the open level").icon(Icon::Insert).off(why).show(ui) {
        asked = Some(Do::Take);
    }
    let words = format!("Put in {}", app.package_name(&app.write_target_name()));
    let why = away.or_else(|| app.browsing().map(|_| "Go back to the open level first")).or_else(|| app.put_refusal(id?));
    if MenuRow::new("library-row-put", &words).does("Saves this tag's changes there, and no other tag's").icon(Icon::Package).off(why).show(ui) {
        asked = id.map(Do::Put);
    }
    if MenuRow::new("library-row-export", "Take out as a file\u{2026}").does("Writes the tag to a file of its own").icon(Icon::Upload).off(NO_EXPORT.or(away)).show(ui) {
        asked = id.map(Do::Export);
    }
    menu::rule(ui);
    #[cfg(feature = "native")]
    let marked = id.is_some_and(|id| app.tag_is_favourite(id));
    #[cfg(not(feature = "native"))]
    let marked = false;
    if MenuRow::new("library-row-favourite", "Favourite").does("Lists it under Favourites").icon(Icon::Star).mark(marked).off(NO_FAVOURITES.or(away)).show(ui) {
        asked = id.map(Do::Favourite);
    }
    if MenuRow::new("library-row-path", "Copy path").does("Copies its class and its path").icon(Icon::Copy).show(ui) {
        asked = Some(Do::Path);
    }
    asked
}

/// Run what was asked of the tag at `address`. Whether it opens as well.
pub(super) fn run(_ui: &Ui, app: &mut App, st: &mut LibraryUi, address: &str, ask: Do, actions: &mut Vec<Action>) -> bool {
    let Ok(Address::Tag { key, .. }) = Address::parse(address) else { return false };
    match ask {
        Do::Open => return true,
        Do::Place => match app.open_world().and_then(|()| app.take_world_tool(WorldTool::Place)) {
            Ok(()) => {
                app.world.piece = Some(address.to_owned());
                app.world.pieces_asked = false;
            }
            Err(why) => app.error(why),
        },
        Do::Uses => {
            st.show_uses = true;
            // What is placed of it has a frame in the level's picture too.
            if let Some(&id) = st.level_tags.get(address).filter(|_| app.session.is_open()) {
                app.outline_uses(id);
            }
            return true;
        }
        Do::Beside(id) => actions.push(Action::OpenTagBeside(id)),
        Do::Copy => bring::open(app, &::workspace::edits::key_text(&key), true),
        Do::Take => bring::open(app, &::workspace::edits::key_text(&key), false),
        Do::Put(id) => app.put_in_package(id),
        #[cfg(feature = "native")]
        Do::Export(id) => frame::ask_export(id),
        #[cfg(feature = "native")]
        Do::Favourite(id) => actions.push(Action::Disc(DiscAction::Favourite { tag: id, on: !app.tag_is_favourite(id) })),
        // Their rows are off.
        #[cfg(not(feature = "native"))]
        Do::Export(_) | Do::Favourite(_) => {}
        Do::Path => actions.extend(super::copy_path(address)),
        #[cfg(feature = "native")]
        Do::MakePicture(update) => {
            let target = match &key.group.0 {
                b"bitm" => app.bitmap_maker_target(&key.path, 0),
                b"shad" => Target::Material { material: ::workspace::edits::key_text(&key) },
                _ => return false,
            };
            actions.push(Action::OpenPictureMaker { subject: Subject::Target(target), update });
        }
        #[cfg(not(feature = "native"))]
        Do::MakePicture(_) => {}
    }
    false
}
