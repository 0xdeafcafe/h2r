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
            let Watched { reads, asked, allocations } = watch(|| {
                if let Some(open) = open.take() {
                    open(app);
                }
                h.frame(app, 1.0 / 60.0).unwrap();
            });
            let mut reads: Vec<String> =
                reads.iter().zip(asked).map(|(what, at)| format!("{what} (asked for at {}:{})", at.file(), at.line())).collect();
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

/// The tests the pages are shared out over: every page and each of its panes
/// is drawn a few times, too much for the time one test gets.
const PARTS: usize = 8;

macro_rules! no_page_and_no_pane_reads_files_while_it_is_drawn {
    ($($name:ident $part:literal)*) => {
        $(#[test]
        fn $name() {
            draws_part($part);
        })*

        #[test]
        fn every_part_is_drawn() {
            assert!([$($part),*].into_iter().eq(0..PARTS));
        }
    };
}

no_page_and_no_pane_reads_files_while_it_is_drawn! {
    no_page_reads_files_one 0
    no_page_reads_files_two 1
    no_page_reads_files_three 2
    no_page_reads_files_four 3
    no_page_reads_files_five 4
    no_page_reads_files_six 5
    no_page_reads_files_seven 6
    no_page_reads_files_eight 7
}

fn draws_part(part: usize) {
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

    let pages = LinkPage::ALL.into_iter().map(|page| page.key()).chain(["changes", "review", "package:package-3"]);
    for page in pages.skip(part).step_by(PARTS) {
        rig.draw(&format!("page {page}"), |app| app.open_page(page).unwrap());
        rig.panes(&format!("page {page}"));
    }
    if part == 0 {
        for drawer in Drawer::ALL {
            rig.draw(&format!("{drawer:?} at the foot"), |app| app.frame.drawer = Some(drawer));
        }
        // A click that writes nothing reads nothing.
        rig.draw("a click", |app| app.dispatch(crate::app::Action::OpenPage("home".into())));
    }
    assert!(rig.wrong.is_empty(), "{}", rig.wrong.join("\n"));
    drop(turn);
}
