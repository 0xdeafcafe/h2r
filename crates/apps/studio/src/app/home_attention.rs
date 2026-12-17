//! Home's Needs attention rows (docs/apps/studio/home.md). Each row
//! points to an existing repair route. Nothing here starts a scan, runs
//! content checks or persists a second list of problems.
use std::collections::{BTreeMap, BTreeSet};

use h1_store::key::Game;

use super::assets::AssetId;
use super::content_sources::{opens, source_id};
use super::game_setup::game_type::Lens;
use super::shell::LinkPage;
use super::{App, rules_edit};
use crate::api::checks::Severity;

#[derive(Clone, Debug)]
pub struct Row {
    pub message: String,
    pub action: Repair,
}

#[derive(Clone, Debug)]
pub enum Repair {
    Imports { game: Game, map: String },
    Retry(String),
    Recheck(String),
    Update(String),
    ChooseFolder,
    Package(String),
    Script(usize),
    /// No tag tree to index: Home opens on its Set up tag library page.
    SetUpLibrary,
}

impl Repair {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Imports { .. } => "Open Imports",
            Self::Retry(_) | Self::Recheck(_) => "Retry",
            Self::Update(_) => "Update",
            Self::ChooseFolder => "Choose folder…",
            Self::Package(_) => "Open package",
            Self::Script(_) => "Open script",
            Self::SetUpLibrary => "Set up tag library",
        }
    }

    pub fn is_stale(&self) -> bool {
        matches!(self, Self::Update(_))
    }

    /// The window handles Choose folder with the same picker as Games.
    pub fn run(self, app: &mut App) {
        match self {
            Self::ChooseFolder => app.error("Choose the disc folder in the Studio window"),
            Self::SetUpLibrary => app.frame.home_extract = true,
            Self::Imports { game, map } => {
                app.imports_show(true, Some(game));
                app.imports.query.clear();
                app.imports.only_problems = true;
                app.imports.filter_seen.clear();
                app.imports.log = None;
                app.imports.note = None;
                app.imports.picked = Some(map);
            }
            Self::Recheck(id) => {
                app.content.reveal = Some(id);
                app.open_link_page(LinkPage::Games);
                app.content_rescan();
            }
            Self::Retry(id) | Self::Update(id) => {
                app.content.reveal = Some(id.clone());
                app.open_link_page(LinkPage::Games);
                // A failed forced reconversion can still have an older
                // installed version. A retry in that case must force it too.
                let installed = app.content_source(&id).is_ok_and(|s| app.content_state(&s) == "installed");
                if let Err(why) = app.content_install_with(&id, installed) {
                    app.error(why);
                }
            }
            Self::Package(asset) => {
                // The broken item may not build a tag at all. Show it
                // in the package, which can open without a loaded map.
                let (page, item) = match AssetId::parse(&asset) {
                    Ok(AssetId::Item(id, _)) => (format!("package:{id}"), Some(asset)),
                    _ => (asset, None),
                };
                if let Err(why) = app.open_page(&page) {
                    return app.error(why);
                }
                app.package_document.reveal_item = item.is_some();
                app.package_document.picked_item = item;
            }
            Self::Script(at) => {
                if let Err(why) = app.open_page("rules") {
                    return app.error(why);
                }
                app.game_type_lens(Lens::Rules);
                app.rules.cursor = at;
                app.rules.want_cursor = Some(at);
            }
        }
    }
}

impl App {
    /// Read the same conversions, installer state and current findings as
    /// the pages that can repair them. Ignore waiting maps and expected losses.
    pub fn home_attention(&mut self) -> Vec<Row> {
        let mut rows = match self.cached_home_rows() {
            Some(rows) => rows.to_vec(),
            None => {
                let rows = self.source_issues();
                self.imports.home_rows = Some(rows.clone());
                rows
            }
        };
        // One checked package or item may have several findings. Its
        // document is the repair target for all of them.
        let mut seen = BTreeSet::new();
        for p in &self.problems.rows {
            if p.source == "package" && p.severity == Severity::Error
                && let Some(asset) = &p.asset
                && seen.insert(asset)
            {
                rows.push(Row {
                    message: one_line(&format!("{}: {}", p.target, p.message)),
                    action: Repair::Package(asset.clone()),
                });
            }
        }
        // Rules keeps the current script's analysis, even when its editor
        // is behind Home. Jump straight to the first error in the text.
        if self.rules.opened
            && let Some(d) = self.rules.current_diagnostics().iter()
                .filter(|d| rules_edit::severity_name(d.severity) == "error")
                .min_by_key(|d| (d.range.start.line, d.range.start.character))
        {
            rows.push(Row {
                message: one_line(&format!("{} line {}: {}", self.rules.display_name(), d.range.start.line + 1, d.message)),
                action: Repair::Script(rules_edit::byte_at(&self.rules.text, d.range.start)),
            });
        }
        rows
    }

    /// What Home draws: [`Self::home_attention`], and last the row that
    /// opens Home's Set up tag library page when there is no tag tree. The
    /// tag library stands beside the document's pages, not beside Home, so
    /// Home says this itself: the sidebar's empty state used to.
    pub fn home_needs(&mut self) -> Vec<Row> {
        let mut rows = self.home_attention();
        if self.no_tag_library() {
            rows.push(Row {
                message: "No tag library yet. Set up the library to browse tags across maps.".into(),
                action: Repair::SetUpLibrary,
            });
        }
        rows
    }

    /// Whether there is no tag tree to index. [`App::index`] also starts
    /// the Index's build when a tree exists, as the library's list did on
    /// every draw. A build in flight or a failed one is the library's own
    /// page's to say.
    fn no_tag_library(&mut self) -> bool {
        matches!(self.index(), Err(n) if n.0["state"] == "none")
    }

    fn source_issues(&mut self) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(error) = self.content().and_then(|f| f.folder_error) {
            let message = if error == std::io::ErrorKind::NotFound {
                "The disc folder is missing"
            } else {
                "The disc folder cannot be read"
            };
            rows.push(Row { message: message.into(), action: Repair::ChooseFolder });
        }

        // If a source has both a failed install and a conversion report,
        // take the user to the more specific report only.
        let mut reported = BTreeSet::new();
        for game in Game::all() {
            let mut by_source = BTreeMap::<_, Vec<_>>::new();
            for map in self.imports_rows(game, false) {
                if let Some(rank @ 0..=2) = map.trouble() {
                    by_source.entry(map.source.clone()).or_default().push((rank, map.stem));
                }
            }
            for (id, issues) in by_source {
                let failed = issues.iter().filter(|(rank, _)| *rank == 0).count();
                let name = id.as_deref().and_then(|id| self.content_source(id).ok())
                    .map_or_else(|| game.label().to_owned(), |s| self.source_display_name(&s));
                let why = match failed {
                    0 if issues.len() == 1 => "1 map has conversion errors".into(),
                    0 => format!("{} maps have conversion errors", issues.len()),
                    1 => "1 map could not be converted".into(),
                    n => format!("{n} maps could not be converted"),
                };
                if let Some(id) = id {
                    reported.insert(id);
                }
                if let Some((_, map)) = issues.into_iter().min() {
                    rows.push(Row { message: format!("{name}: {why}"), action: Repair::Imports { game, map } });
                }
            }
        }

        let Some(found) = self.content() else { return rows };
        for s in &found.scan.sources {
            let id = source_id(s);
            let state = self.content_state(s);
            if reported.contains(&id) || matches!(state, "installing" | "unsupported") || opens(s.kind).is_err() {
                continue;
            }
            let failed = self.content_last_install().is_some_and(|(source, outcome)| source == &id && outcome.is_err());
            let (why, action) = if failed {
                ("installation failed", Repair::Retry(id))
            } else if state == "probe_failed" {
                ("the installation could not be checked", Repair::Recheck(id))
            } else if state == "stale" {
                ("the installation is out of date", Repair::Update(id))
            } else {
                continue;
            };
            let name = self.source_display_name(s);
            rows.push(Row { message: format!("{name}: {why}"), action });
        }
        rows
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A source and the actual report format read by Imports. Keep the
/// snapshot fixed as the window changes size and switches pages.
#[cfg(test)]
pub(crate) fn failed_import_fixture(app: &mut App) {
    use super::content_sources::Found;
    use cmd_import::{Kind, Scan, Source};
    let data = app.data_root();
    let folder = data.join("disc");
    let source = Source {
        kind: Kind::Halo3Xbox,
        path: folder.join("halo3.iso"),
        maps: ["010_jungle", "020_base", "030_outskirts"].map(String::from).to_vec(),
        bytes: 42,
        mtime: 1,
    };
    let store = ::content::store::tags_root(&data).join("halo3");
    std::fs::create_dir_all(&store).unwrap();
    let report = source.maps.iter().map(|m| format!("error\t{m}\tscnr\tlevels/{m}\tMissing structure data\n")).collect::<String>();
    std::fs::write(store.join("errors.txt"), report).unwrap();
    app.set_content_for_shot(Found::for_test(folder, Scan { sources: vec![source], unknown: vec![] }, vec![]));
    app.imports_forget();
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::content_sources::Found;
    use crate::app::Doc;
    use crate::app::shell::Page;
    use cmd_import::{Install, Kind, Scan};

    fn scratch() -> (tempfile::TempDir, App) {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().to_owned());
        (root, app)
    }

    #[test]
    fn one_conversion_report_wins_over_the_install_failure_and_selects_its_map() {
        let (_root, mut app) = scratch();
        failed_import_fixture(&mut app);
        let id = source_id(&app.content().unwrap().scan.sources[0]);
        app.install_for_test(&id, Some(Err("Conversion failed".into())));
        app.poll_content();
        let mut rows = app.home_attention();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].message, "Halo 3 disc: 3 maps could not be converted");
        assert_eq!(rows[0].action.label(), "Open Imports");
        app.imports.query = "something else".into();
        app.imports.note = Some("old refusal".into());
        rows.remove(0).action.run(&mut app);
        assert!(app.imports_visible());
        assert_eq!(Game::all()[app.imports.tab], Game::Halo3);
        assert!(app.imports.query.is_empty() && app.imports.only_problems);
        assert!(app.imports.note.is_none());
        assert_eq!(app.imports.picked.as_deref(), Some("010_jungle"));
        let maps = app.imports_rows(Game::Halo3, false);
        let selected = maps.iter().find(|r| Some(&r.stem) == app.imports.picked.as_ref()).unwrap();
        assert_eq!(selected.source.as_ref(), Some(&id));
        assert_eq!(selected.state, "failed");
    }

    #[test]
    fn retrying_a_failed_check_from_home_only_rescans() {
        let (_root, mut app) = scratch();
        let source = cmd_import::Source {
            kind: Kind::Halo3Xbox,
            path: app.data_root().join("halo3.iso"),
            maps: vec!["010_jungle".into()],
            bytes: 42,
            mtime: 1,
        };
        let id = source_id(&source);
        let scan = Scan { sources: vec![source], unknown: vec![] };
        app.set_content_for_shot(Found::for_test(app.data_root(), scan, vec![]).with_state(Kind::Halo3Xbox, Install::Failed));
        let rescan = app.listen_for_rescan();
        let row = app.home_attention().pop().unwrap();
        assert_eq!(row.action.label(), "Retry");
        row.action.run(&mut app);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Games));
        assert_eq!(app.take_games_source(), Some(id));
        assert!(rescan() && app.content_progress().is_none());
    }

    #[test]
    fn new_maps_are_quiet_and_the_current_install_state_drives_the_action() {
        let (_root, mut app) = scratch();
        failed_import_fixture(&mut app);
        std::fs::write(::content::store::tags_root(&app.data_root()).join("halo3/errors.txt"), "").unwrap();
        let found = app.content().unwrap();
        let id = source_id(&found.scan.sources[0]);
        let stale = Found::for_test(found.folder.clone(), found.scan.clone(), vec![])
            .with_state(Kind::Halo3Xbox, Install::Stale);
        assert!(app.home_attention().is_empty(), "waiting for a first conversion is normal");
        app.install_for_test(&id, Some(Err("Copy failed".into())));
        app.poll_content();
        let rows = app.home_attention();
        assert!(matches!(rows.as_slice(), [Row { action: Repair::Retry(source), .. }] if source == &id));
        app.install_for_test(&id, Some(Ok(vec![])));
        app.poll_content();
        assert!(app.home_attention().is_empty(), "a successful retry cleared the failure");
        app.set_content_for_shot(stale);
        let rows = app.home_attention();
        assert!(matches!(rows.as_slice(), [Row { action: Repair::Update(source), .. }] if source == &id));
        assert!(app.content_progress().is_none(), "reading Home started an install");
    }

    #[test]
    fn updates_name_the_disc_when_two_copies_need_repair() {
        let (_root, mut app) = scratch();
        let folder = app.data_root().join("disc");
        let sources = ["halo3.iso", "other/halo3.iso"].map(|file| cmd_import::Source {
            kind: Kind::Halo3Xbox,
            path: folder.join(file),
            maps: vec!["010_jungle".into()],
            bytes: 42,
            mtime: 1,
        });
        let scan = Scan { sources: sources.to_vec(), unknown: vec![] };
        let stale = Found::for_test(folder, scan, vec![]).with_state(Kind::Halo3Xbox, Install::Stale);
        app.set_content_for_shot(stale);
        let rows = app.home_attention();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].message.contains("(halo3.iso)"));
        assert!(rows[1].message.contains("other") && rows[1].message.contains("halo3.iso"));
        assert!(matches!((&rows[0].action, &rows[1].action), (Repair::Update(a), Repair::Update(b)) if a != b));
    }

    #[test]
    fn missing_and_unreadable_folders_offer_a_picker_but_an_empty_folder_is_fine() {
        use std::io::ErrorKind;
        let (root, mut app) = scratch();
        assert!(app.home_attention().is_empty(), "no folder has been chosen");
        for (error, why) in [(ErrorKind::NotFound, "is missing"), (ErrorKind::PermissionDenied, "cannot be read")] {
            let mut found = Found::for_test(root.path().to_owned(), Scan::default(), vec![]);
            found.folder_error = Some(error);
            app.set_content_for_shot(found);
            let rows = app.home_attention();
            assert!(matches!(rows.as_slice(), [Row { action: Repair::ChooseFolder, message }] if message.ends_with(why)));
        }
        app.set_content_for_shot(Found::for_test(root.path().to_owned(), Scan::default(), vec![]));
        assert!(app.home_attention().is_empty());
    }

    #[test]
    fn script_errors_jump_to_the_diagnostic_and_expire_on_edit() {
        let (_root, mut app) = scratch();
        let script = "rules \"T\" 1\ntype slayer\nlabel barrier: objects\non tick { for each barier b { } }\n";
        app.rules.new_blank();
        app.rules.set_text(script.into());
        app.rules.refresh();
        let mut rows = app.home_attention();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].action.label(), "Open script");
        rows.remove(0).action.run(&mut app);
        assert_eq!(app.front_page(), Page::Doc(Doc::Rules));
        assert_eq!(app.rules.want_cursor, script.find("barier"));
        app.rules.set_text(script.replace("barier", "barrier"));
        assert!(app.home_attention().is_empty(), "a previous analysis cannot describe an edit");
    }

    #[test]
    fn no_tag_library_opens_the_setup_page_from_home() {
        let (_root, mut app) = scratch();
        assert!(app.home_attention().is_empty(), "no tag tree is not a repair route");
        let rows = app.home_needs();
        assert!(matches!(rows.as_slice(), [Row { action: Repair::SetUpLibrary, .. }]), "{rows:?}");
        assert_eq!(rows[0].message, "No tag library yet. Set up the library to browse tags across maps.");
        assert_eq!(rows[0].action.label(), "Set up tag library");
        assert!(!app.frame.home_extract);
        rows.into_iter().next().unwrap().action.run(&mut app);
        assert!(app.frame.home_extract, "Home opens on its Set up tag library page");
    }

    #[test]
    fn failed_package_check_opens_the_affected_item_without_a_map() {
        let (root, mut app) = scratch();
        let bad = root.path().join("packages/bad");
        std::fs::create_dir_all(bad.join("art")).unwrap();
        std::fs::write(
            bad.join("package.toml"),
            "[package]\nformat = 1\nid = \"bad\"\nname = \"Bad\"\n\n[[item]]\nkind = \"bitmap\"\nsource = \"art/bad.png\"\ntag = \"ui\\\\bad\"\n",
        ).unwrap();
        std::fs::write(bad.join("art/bad.png"), "not a picture").unwrap();
        assert!(app.home_attention().is_empty(), "Home must not run a check");
        app.refresh_problems(Some("package"));
        let mut rows = app.home_attention();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].action.label(), "Open package");
        assert!(!rows[0].message.contains('\n'));
        rows.remove(0).action.run(&mut app);
        assert_eq!(app.front_page(), Page::Doc(Doc::Package));
        assert_eq!(app.package_document.id(), Some("bad"));
        assert_eq!(app.package_document.picked_item.as_deref(), Some("item:bad:0"));
        assert!(app.package_document.reveal_item);
    }
}
