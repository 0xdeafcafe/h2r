//! Dear ImGui's recoverable errors across the window
//! (docs/apps/studio/ui-quality-gate.md, "Dear ImGui errors"): every
//! workspace, level tab (the Cinematics document among them), document,
//! link page (Pose, the tools) and Home, a tag on each of its tabs, and
//! every menu of the bar with its submenus, at a wide and a narrow window.
//! On each page every menu and picker it draws is opened in turn. A frame
//! with an error fails (`Headless::build`), and the test names the page,
//! the control opened and the window ImGui was in. Each page's parts, and
//! those of what it opens, also have a name for their tooltip
//! (docs/apps/studio/component-kit.md, "Tooltips"), and each control of
//! the old panels says what it does ([`told`]).
//!
//! `every_page_menu_and_popup_draws_with_no_imgui_error` runs on the
//! invented map; `disc_every_tag_kind_and_tab_draws_with_no_imgui_error`
//! on a real one (lockout from `disc/halo2.iso` or `$H2_DISC`), and passes
//! without a look when there is no disc.
use super::*;
use crate::app::level_tab::LevelTab;
use crate::app::shell::LinkPage;
use crate::app::{Action, App, Doc, ToolKind};
use crate::script::{Button, Step};
use crate::ui::kit::audit::Kind;

/// The windows each page is drawn at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [900.0, 640.0]];

/// The most menus and pickers opened on one page.
const MAX_OPENED: usize = 48;

/// The menus and pickers opened so far at this size (`window>label`): one
/// in the chrome every page draws is opened once, not on every page.
type Opened = std::collections::BTreeSet<String>;

/// The tabs of a tag's page, as its link's lens.
const LENSES: [&str; 6] = ["primary", "data", "model", "bytes", "live", "changes"];

/// The documents of the strip besides the map and its tags.
const DOCS: [Doc; 10] = [
    Doc::Playlists,
    Doc::Ui,
    Doc::Hud,
    Doc::Rules,
    Doc::Voice,
    Doc::Forge,
    Doc::Skulls,
    Doc::Campaigns,
    Doc::GameContent,
    Doc::Package,
];

/// The pages, by a word of their name here, that `ui/kit/untold_counts.txt`
/// still lets draw a control with no tooltip.
const UNTOLD: [&str; 3] = ["Home", "Text", "Cinematics"];

thread_local! {
    /// The controls that did not say what they do, and the first page each
    /// was drawn on.
    static LEFT: std::cell::RefCell<std::collections::BTreeMap<String, String>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    /// Each page past its edges or with a tooltip that has no name, in words.
    static FAULTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Every page of the walk kept inside its edges, with a name for each tooltip,
/// and every control said what it does; else the test fails with them all, at
/// the end, so one run names every one.
fn told() {
    let faults = FAULTS.with(|f| std::mem::take(&mut *f.borrow_mut()));
    let left = LEFT.with(|l| std::mem::take(&mut *l.borrow_mut()));
    assert!(faults.is_empty() && left.is_empty(), "{}\ncontrols with no tooltip, each with its page: {left:#?}", faults.join("\n"));
}

fn is_imgui(e: &anyhow::Error) -> bool {
    e.to_string().starts_with("Dear ImGui error")
}

/// `n` frames of `page`; an ImGui error fails the test, naming the page.
fn frames(h: &mut Headless, app: &mut App, page: &str, n: usize) {
    if let Err(e) = h.frames(app, n) {
        panic!("{page}: {e}");
    }
}

/// One step on `page` while `what` is open; an ImGui error fails the test,
/// a target not drawn (the page changed under it) is skipped.
fn step(h: &mut Headless, app: &mut App, page: &str, what: &str, s: Step) -> bool {
    match h.step(app, &s) {
        Ok(()) => true,
        Err(e) if is_imgui(&e) => panic!("{page}, with {what} open: {e}"),
        Err(_) => false,
    }
}

/// Every popup closed: Escape a few times, then frames.
fn close_all(h: &mut Headless, app: &mut App, page: &str, what: &str) {
    step(h, app, page, what, Step::Key(dear_imgui_rs::Key::Escape, 3));
    frames(h, app, page, 2);
}

/// Every part of the kit drawn on `page` has a name for its tooltip. The
/// controls of the old panels with none are kept for [`told`].
fn named(h: &mut Headless, app: &mut App, page: &str) {
    crate::ui::kit::tips::nameless();
    crate::ui::kit::tips::untold();
    crate::ui::kit::layout::checks::outside();
    frames(h, app, page, 1);
    let outside = crate::ui::kit::layout::checks::outside();
    if !outside.is_empty() {
        FAULTS.with(|f| f.borrow_mut().push(format!("{page}: drawn past the edge of its container: {outside:#?}")));
    }
    let untold = crate::ui::kit::tips::untold();
    if !UNTOLD.iter().any(|word| page.contains(word)) {
        LEFT.with(|l| {
            for control in untold {
                l.borrow_mut().entry(control).or_insert_with(|| page.to_owned());
            }
        });
    }
    let nameless = crate::ui::kit::tips::nameless();
    if !nameless.is_empty() {
        FAULTS.with(|f| f.borrow_mut().push(format!("{page}: parts whose tooltip has no name, at {nameless:?}")));
    }
}

/// `page` drawn, then each menu and picker it draws opened and closed.
fn visit(h: &mut Headless, app: &mut App, opened: &mut Opened, page: &str) {
    frames(h, app, page, 6);
    named(h, app, page);
    let targets: Vec<String> = h
        .controls
        .iter()
        .filter(|c| matches!(c.kind, Kind::Menu | Kind::Picker))
        .map(|c| format!("{}>{}", c.window, c.label))
        .collect();
    let fresh: Vec<String> = targets.into_iter().filter(|t| opened.insert(t.clone())).take(MAX_OPENED).collect();
    for target in fresh {
        if step(h, app, page, &target, Step::Click(target.clone(), Button::Left)) {
            let open = format!("{page}, {target} open");
            frames(h, app, &open, 3);
            named(h, app, &open);
        }
        close_all(h, app, page, &target);
    }
}

/// Every menu of the bar, and each submenu shown under the pointer.
fn menus(h: &mut Headless, app: &mut App, page: &str) {
    for (n, (title, subs)) in crate::ui::native_menu::titles(app).into_iter().skip(1).enumerate() {
        let what = format!("the {title} menu");
        close_all(h, app, page, &what);
        if !step(h, app, page, &what, Step::Click(format!("##menu-row>###menus-head-{n}"), Button::Left)) {
            eprintln!("{page}: no {title} menu drawn in the window's bar");
            continue;
        }
        frames(h, app, &format!("{page}, {what}"), 3);
        for sub in subs {
            let what = format!("{title} > {sub}");
            step(h, app, page, &what, Step::Move(format!("###menu-group-{}", sub.to_lowercase().replace(' ', "-"))));
            frames(h, app, &format!("{page}, {what}"), 3);
        }
        close_all(h, app, page, &what);
    }
}

/// A tag's page in front on each of its tabs.
fn tag_tabs(h: &mut Headless, app: &mut App, opened: &mut Opened, group: &[u8; 4], name: &str, id: map::TagId) {
    let key = ::tags::repo::TagKey::new(map::FourCC(*group), name);
    app.frame.chain.restore(None);
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key),
        lens: "data".into(),
        selection: None,
        scope: crate::app::frame::Scope::Everywhere,
    });
    frames(h, app, name, 2);
    if app.front_doc() != Some(Doc::Tag(id)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    }
    for lens in LENSES {
        let Some(c) = app.frame.chain.cursor else { break };
        app.frame.chain.links[c].lens = lens.into();
        visit(h, app, opened, &format!("{} {name} on {lens}", String::from_utf8_lossy(group)));
    }
}

/// The colours in a window of their own, over a page with no side for them.
fn colours_float(h: &mut Headless, app: &mut App) {
    use crate::ui::kit::colour::many::{self, Item};
    let page = "Home, with the colours over it";
    many::open("Colours", vec![Item { key: "one".into(), name: "One".into(), most: 1.0, ..Item::default() }]);
    frames(h, app, page, 4);
    assert!(many::is_open(), "{page}: the colours were not drawn");
    many::close();
    many::told();
    frames(h, app, page, 2);
}

/// Every page of the app, at the current size.
fn every_page(h: &mut Headless, app: &mut App, opened: &mut Opened) {
    visit(h, app, opened, "the opened level");
    menus(h, app, "the opened level");
    for tool in ToolKind::ALL {
        app.dispatch(Action::SetTool(tool));
        visit(h, app, opened, &format!("the {tool:?} workspace"));
    }
    app.dispatch(Action::SetTool(ToolKind::Scenario));
    for tab in LevelTab::ALL {
        if app.choose_level_tab(tab) {
            visit(h, app, opened, &format!("the level's {} tab", tab.label()));
        }
    }
    for doc in DOCS {
        app.dispatch(Action::OpenDoc(doc));
        visit(h, app, opened, &format!("the {doc:?} document"));
    }
    for page in LinkPage::ALL {
        app.open_link_page(page);
        visit(h, app, opened, &format!("the {page:?} page"));
    }
    app.dispatch(Action::ShowHome);
    visit(h, app, opened, "Home");
    // Home has no side for the colours: they float over it.
    colours_float(h, app);
    menus(h, app, "Home");
}

fn every_page_menu_and_popup(size: [f32; 2]) {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(size, 1.0) else {
        return;
    };
    let t = crate::app::shell_tests::Temp::new(&format!("imgui-clean-{}", size[0]));
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) =
        crate::app::tag_tests::opened_with_registry(&t.0, crate::app::tag_tests::map(), crate::app::shell_tests::registry());
    app.frame.world_beside = Some(false);
    let mut opened = Opened::new();
    every_page(&mut h, &mut app, &mut opened);
    let weapon = crate::app::tag_tests::weap_id();
    tag_tabs(&mut h, &mut app, &mut opened, b"weap", "objects\\test\\blaster", weapon);
    drop(turn);
    told();
}

#[test]
fn every_page_menu_and_popup_draws_with_no_imgui_error() {
    every_page_menu_and_popup(SIZES[0]);
}

#[test]
fn every_page_menu_and_popup_draws_small_with_no_imgui_error() {
    every_page_menu_and_popup(SIZES[1]);
}

/// The disc image the disc tests read.
fn disc() -> Option<std::path::PathBuf> {
    let iso = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    iso.exists().then_some(iso)
}

/// `lockout.map` and the shared maps, copied into `dir` from the disc.
fn extract(iso: &std::path::Path, dir: &std::path::Path) -> std::path::PathBuf {
    let mut disc = xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(iso).unwrap())).unwrap();
    for name in ["shared", "single_player_shared", "lockout"] {
        if let Ok(e) = disc.find(&format!("maps/{name}.map")) {
            std::fs::write(dir.join(format!("{name}.map")), disc.read(&e).unwrap()).unwrap();
        }
    }
    dir.join("lockout.map")
}

/// The kinds whose pages differ: each has a tab of its own, or none.
const KINDS: [&[u8; 4]; 21] = [
    b"snd!", b"lsnd", b"udlg", b"bitm", b"hlmt", b"shad", b"jmad", b"scnr", b"sbsp", b"weap", b"vehi", b"bipd", b"effe",
    b"prt3", b"sky ", b"nhdt", b"wgit", b"unic", b"proj", b"coll", b"itmc",
];

#[test]
fn disc_every_tag_kind_and_tab_draws_with_no_imgui_error() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(iso) = disc() else { return };
    let t = crate::app::shell_tests::Temp::new("imgui-clean-disc");
    let map = extract(&iso, &t.0);
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = App::new();
        app.set_data_root(t.0.join(format!("data-{}", size[0])));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map.clone()));
        app.frame.world_beside = Some(false);
        frames(&mut h, &mut app, "lockout opening", 4);
        // A real map reads on a worker: frames until its tags are in.
        for _ in 0..600 {
            if app.tags.tags().iter().any(|t| t.group == map::FourCC(*b"scnr")) {
                break;
            }
            frames(&mut h, &mut app, "lockout reading", 1);
        }
        let mut opened = Opened::new();
        every_page(&mut h, &mut app, &mut opened);
        for group in KINDS {
            let Some((id, name)) = app.tags.tags().iter().find(|t| t.group == map::FourCC(*group)).map(|t| (t.id, t.name.clone())) else {
                eprintln!("lockout has no {} tag", String::from_utf8_lossy(group));
                continue;
            };
            tag_tabs(&mut h, &mut app, &mut opened, group, &name, id);
        }
    }
    drop(turn);
    told();
}
