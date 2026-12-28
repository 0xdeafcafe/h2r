//! No page and no pane reads files on the window's thread while it is drawn
//! (docs/apps/studio/loading.md, "What a click may cost"). Not a test of
//! time: a busy machine is slow and reads no more.
//!
//! What counts as a read is what says so ([`crate::perf::reads_files`]):
//! every package, a package's changes, the tag tree, the disc's menus, the
//! check before sharing. A new reader of that kind says so too.

use super::*;
use crate::app::frame::Drawer;
use crate::app::shell::LinkPage;
use crate::app::{App, package_doc};
use crate::app::patch_store::tests::{guarded, names, tree};
use crate::perf::watched::{Watched, watch};

/// Local packages in the data folder, each with changes.
const PACKAGES: usize = 40;
/// Allocations the frame that opens something may make. The dearest page
/// makes 276,000 with no level open; the ones that froze the window made
/// from 2 to 8 million.
const AT_MOST: u64 = 1_000_000;

struct Rig {
    h: Headless,
    app: App,
    wrong: Vec<String>,
}

impl Rig {
    /// Opens something and draws it until it stands. Each is drawn alone, so
    /// that what fails is named.
    fn draw(&mut self, what: &str, open: impl FnOnce(&mut App)) {
        let (h, app) = (&mut self.h, &mut self.app);
        let mut open = Some(open);
        for _ in 0..4 {
            let Watched { mut reads, allocations } = watch(|| {
                if let Some(open) = open.take() {
                    open(app);
                }
                h.frame(app, 1.0 / 60.0).unwrap();
            });
            reads.dedup();
            if !reads.is_empty() {
                self.wrong.push(format!("{what} reads {} on the window's thread", reads.join(", ")));
            }
            if allocations > AT_MOST {
                self.wrong.push(format!("{what} makes {allocations} allocations in a frame"));
            }
        }
    }

    /// Every pane the page in front has, one after the other.
    fn panes(&mut self, page: &str) {
        let screen = self.app.frame.panes.screen;
        for pane in self.app.frame.panes.seen.clone() {
            self.draw(&format!("{page}, pane {}", pane.id), |app| app.frame.panes.show(screen, pane.id, pane.place));
        }
    }
}

#[test]
fn no_page_and_no_pane_reads_files_while_it_is_drawn() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let t = crate::app::graph::tests::Temp::new("never-blocks");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    for n in 0..PACKAGES {
        let id = format!("package-{n}");
        package_doc::new(&app.data_root(), &id, &format!("Package {n}")).unwrap();
        app.patches_write(&id, &[guarded("p-0001", names(&["lockout"])), guarded("p-0002", names(&["05a"]))]).unwrap();
    }
    package_doc::edit_target(&app.data_root(), Some("package-7"), false).unwrap();
    app.packages_changed();

    let mut rig = Rig { h, app, wrong: Vec::new() };
    // What is read once, as the window starts.
    rig.h.frames(&mut rig.app, 3).unwrap();
    rig.app.loads.background = true;
    rig.h.frames(&mut rig.app, 3).unwrap();

    for page in LinkPage::ALL {
        let key = page.key();
        rig.draw(&format!("page {key}"), |app| app.open_page(key).unwrap());
        rig.panes(&format!("page {key}"));
    }
    for page in ["changes", "review", "package:package-3"] {
        rig.draw(page, |app| app.open_page(page).unwrap());
        rig.panes(page);
    }
    for drawer in Drawer::ALL {
        rig.draw(&format!("{drawer:?} at the foot"), |app| app.frame.drawer = Some(drawer));
    }
    // A click that writes nothing reads nothing.
    rig.draw("a click", |app| app.dispatch(crate::app::Action::OpenPage("home".into())));
    assert!(rig.wrong.is_empty(), "{}", rig.wrong.join("\n"));
    drop(turn);
}
