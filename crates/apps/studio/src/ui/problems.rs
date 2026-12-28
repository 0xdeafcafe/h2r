//! The Problems pane at the window's foot (docs/apps/studio/frame-content.md,
//! "Problems"): one list over every check and build error, the rows
//! `problems.list` answers (`app::problems`). **Check** reads the list again
//! ([`Action::RefreshProblems`]). Return, a double click or a row's link
//! goes to what it is about ([`Action::OpenProblem`]): the tag with the
//! field shown, the job's log, the script at its line, or the tool that
//! holds the screen or the HUD.

use std::collections::{HashMap, HashSet};

use dear_imgui_rs::{ListClipper, Ui};

use crate::api::checks::Severity;
use crate::app::problems::level::{self as level_checks, Target};
use crate::app::problems::unpackaged;
use crate::app::panel_state::Panel;
use crate::app::problems::{Problem, SOURCES, source_label};
use crate::app::game_says::{self, Goes};
use crate::app::{Action, App, bsp_problems, flag_rules, rebuild, xbox};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Tool, ToolHit, fly_out};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo};
use crate::ui::kit::findings::{self, Finding, FindingHit, Layout};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::touch::{scroll, tight};
use crate::ui::shell::Cx;
use crate::ui::{interact, states};

/// The levels over the list, in its order.
const LEVELS: [Severity; 3] = [Severity::Error, Severity::Warning, Severity::Note];
const SEARCH_W: f32 = size::LEFT.1[0];
const SOURCE_W: f32 = size::PROBLEM_SOURCE;
const MENU: &str = "##problem-menu";

/// The pane's own state.
pub struct ProblemsUi {
    /// The source the list is narrowed to.
    pub source: Option<&'static str>,
    /// Which of [`LEVELS`] are listed.
    levels: [bool; 3],
    find: String,
    sorted: Option<(usize, bool)>,
    selected: Option<usize>,
    /// The one its menu is open for.
    menu: Option<usize>,
    /// The problems the last frame listed, for scripts and tests.
    pub shown: Vec<usize>,
    /// The repeated findings unfolded, by group key.
    open: HashSet<String>,
}

impl Default for ProblemsUi {
    fn default() -> Self {
        Self {
            source: None,
            levels: [true; 3],
            find: String::new(),
            sorted: None,
            selected: None,
            menu: None,
            shown: Vec::new(),
            open: HashSet::new(),
        }
    }
}

impl ProblemsUi {
    /// Lists what `source` found with `words` in it, notes too.
    pub(crate) fn only(&mut self, source: &'static str, words: &str) {
        (self.source, self.levels) = (Some(source), [true; 3]);
        words.clone_into(&mut self.find);
        self.selected = None;
    }

    pub(super) fn status_hint(&self, app: &App) -> Option<&'static str> {
        let selected = self.selected.filter(|i| self.shown.contains(i))?;
        let problem = app.problems.rows.get(selected)?;
        matches!(Target::of(problem), Some(Target::Start(_)))
            .then_some("Return goes to the selected player start.")
    }
}

fn level(s: Severity) -> Level {
    match s {
        Severity::Error => Level::Error,
        Severity::Warning => Level::Warning,
        Severity::Note => Level::Info,
    }
}

/// The findings `keep` keeps, those that say the same together, in the
/// order of the first of each. A shared message alone is not enough: the
/// build and the UI can both report a missing file.
fn grouped(rows: &[Problem], keep: impl Fn(&Problem) -> bool) -> Vec<Vec<usize>> {
    let mut keys = HashMap::new();
    let mut groups = Vec::<Vec<usize>>::new();
    for (i, p) in rows.iter().enumerate().filter(|(_, p)| keep(p)) {
        let single = (p.area == bsp_problems::AREA).then_some(i);
        // A level check's code goes on with what it is about.
        let code = if p.area == level_checks::AREA { p.code.split('.').next().unwrap_or_default() } else { &p.code };
        let key = (p.source, &p.area, code, p.severity.name(), &p.message, single);
        let pos = *keys.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[pos].push(i);
    }
    groups
}

/// Where a finding is: what it is about, else the check that found it.
fn place(p: &Problem) -> &str {
    if p.target.is_empty() { source_label(p.source) } else { &p.target }
}

/// A row's link: its words and what it does. Empty for a finding that
/// names nothing to go to.
fn fix(app: &App, p: &Problem) -> (String, &'static str) {
    let goes = |words: &str, does| (words.to_owned(), does);
    if p.area == bsp_problems::AREA {
        return goes("Fix", "Correct this structure assignment in one undo step");
    }
    if p.area == game_says::AREA {
        return game_link(app, p);
    }
    if p.area == unpackaged::AREA {
        let words = format!("Add to {}", app.package_name(&app.write_target_name()));
        return (words, "Saves this one's changes into the package edits go to, and no other's");
    }
    match Target::of(p) {
        Some(Target::Start(_)) => return goes("Move it out", "Looks for nearby clear floor, moves the start in one undo step and checks it again"),
        Some(Target::Pair(..)) => return goes("Show both", "Selects both pieces of scenery in the level"),
        Some(Target::Lighting) => return goes("Bake level", "Opens Lightmaps for the current level"),
        Some(Target::Gap(_)) => return goes("Show the gap", "Frames the disconnected part of the walkable floor"),
        Some(Target::Trap(_)) => return goes("Show me", "Frames the place players can drop to and not walk back from"),
        Some(Target::Area(_)) => return goes("Bake this area", "Bakes the light of this BSP now, as the level was last saved"),
        None => {}
    }
    if p.area == flag_rules::AREA {
        return goes("Fix all flags", "Gives each netgame flag the game leaves out the settings its type needs, in one undo step");
    }
    if job_log(p).is_some() {
        return goes("Open the log", "Shows the job's output in Output, at this line");
    }
    if p.area == rebuild::AREA {
        return if p.path.is_some() { goes("Open the source", "Opens the file at its line, in your own editor") } else { goes("", "") };
    }
    if let Some((line, _)) = p.at {
        return (format!("Go to line {line}"), "Opens the script with the cursor there");
    }
    if p.area == xbox::AREA && p.asset.is_none() {
        return match p.field.as_deref() {
            Some("placements") => goes("Show the placements", "Opens the level with the list of what is placed in it"),
            Some(_) => goes("Open the scripts", "Opens the level's scripts"),
            None => goes("", ""),
        };
    }
    match p.asset.as_deref().and_then(|a| a.split_once(':')).map(|(kind, _)| kind) {
        Some("tag") if p.field.is_some() => return goes("Show the field", "Opens the tag at the field"),
        Some("tag") => return goes("Open the tag", "Opens the tag"),
        Some("package") => return goes("Open the package", "Opens the package"),
        Some("item") => return goes("Open the package", "Opens the package that lists the item"),
        Some(_) => return goes("Show it", "Shows what it is about"),
        None => {}
    }
    match p.tool {
        Some(tool) => (format!("Open {}", tool.title()), "Opens the page that holds it"),
        None => goes("", ""),
    }
}

/// The link of what the running game said: to the thing, the line of the
/// script or the tag.
fn game_link(app: &App, p: &Problem) -> (String, &'static str) {
    let Some(known) = app.game_says_of(p).and_then(|id| app.game_says.known(id)) else { return Default::default() };
    match (known.goes(), known.placed.len()) {
        (Goes::Script, _) => {
            let line = app.problems.seen(p).and_then(|s| s.line.as_ref()).map(|(_, line)| *line);
            (line.map_or("Open the script".to_owned(), |line| format!("Go to line {line}")), "Opens the script there")
        }
        (Goes::Placed, 1) => ("Show it".to_owned(), "Selects it in the level"),
        (Goes::Placed, n) => (format!("Show all {n}"), "Selects each of them in the level"),
        (Goes::Tag, _) => ("Open the tag".to_owned(), "Opens the tag"),
        (Goes::Nowhere, _) => Default::default(),
    }
}

/// The log file of the job a row came from (`app::jobs`).
fn job_log(p: &Problem) -> Option<&str> {
    p.path.as_deref().filter(|_| p.area == "jobs")
}

/// A line of the list.
enum Line<'a> {
    /// Several that say the same, by their group's key, and whether they
    /// are open.
    Many(&'a [usize], String, bool),
    /// One, and whether it is one of several.
    One(usize, bool),
}

/// Draw the pane: how many of each level, the source, **Check** and the
/// search over the list of findings.
pub(super) fn draw(cx: &mut Cx<'_, '_>, st: &mut ProblemsUi) {
    let ui = cx.ui;
    st.shown.clear();
    cx.app.poll_problem_floor();
    let pick = cx.app.problems.pick_for_view.take()
        .and_then(|pick| cx.app.problems.rows.iter().position(|row| *row == pick));
    let unread = cx.app.problems.unread();
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    dock.top(size::PANE_TOOLS, |area| tools(cx, st, area.paint(t::WINDOW).width()));
    dock.fill(|area| {
        if unread {
            states::pane(ui, &cx.app.panel_state(Panel::Problems), "problems-none", Icon::Warning, area.size());
            return;
        }
        // The rows of the check before stand until this one is over.
        let top = ui.cursor_screen_pos()[1];
        if let Some(words) = cx.app.checking() {
            feedback::message(ui, feedback::Level::Info, &words, area.width());
        }
        let used = ui.cursor_screen_pos()[1] - top;
        list(cx, st, [area.width(), (area.size()[1] - used).max(1.0)], pick);
    });
}

fn tools(cx: &mut Cx<'_, '_>, st: &mut ProblemsUi, w: f32) {
    let ui = cx.ui;
    let problems = &cx.app.problems;
    let (mut check, mut watch) = (false, None);
    let search_w = (w - SOURCE_W - SEARCH_W).clamp(0.0, SEARCH_W);
    let search = search_w >= size::SEARCH * 3.0;
    let right = size::PANE_MENU + if search { search_w + bar::NEXT } else { 0.0 };
    bar::pane_tools(ui, w, right, |end| {
        if end == End::Right {
            if search {
                let tip = Tip::new("Search problems", "Finds a problem by its words, where it is or its code");
                bar::centred(ui, size::SEARCH, || field::search(ui, "problems-find", tip, "Search problems", &mut st.find, search_w));
                bar::next(ui);
            }
            let id = "problems-check";
            let hit = Tool::new(id, Icon::Refresh, "Check again", "Runs every check of the source picked, or all of them")
                .more().answer(ui);
            check = hit == Some(ToolHit::Run);
            fly_out(ui, id, hit == Some(ToolHit::More), || {
                let on = cx.app.xbox_watched();
                let does = "Checks the level for the original Xbox (2004) as you make it: what it has room for, and what of the level it does not get";
                if MenuRow::from_label(&format!("{}##problems-xbox", xbox::NAME)).icon(Icon::Disc).does(does).check(on).show(ui) {
                    watch = Some(!on);
                }
                if problems.of(st.source).any(|p| p.area == bsp_problems::AREA)
                    && MenuRow::new("repair-structures", "Fix all").does("Correct all structure assignments in one undo step").show(ui)
                {
                    cx.actions.push(Action::FixBsps(None));
                }
                let skipped: Vec<String> = problems.skipped.iter().filter(|v| st.source.is_none_or(|s| v["source"] == s))
                    .map(|v| format!("{}: {}", v["check"].as_str().or(v["source"].as_str()).unwrap_or("Check"), v["why"].as_str().unwrap_or_default()))
                    .collect();
                if !skipped.is_empty() {
                    let words = format!("{} did not run", crate::app::frame::plural(skipped.len(), "check", "checks"));
                    check |= MenuRow::new("problems-skipped", &words).does(&skipped.join("\n")).show(ui);
                }
                let of = |severity| problems.of(st.source).any(|p| p.severity == severity);
                if problems.checked && !of(Severity::Error) && of(Severity::Warning) {
                    menu::sub(ui, "problems-report-photo", "Error report", "Shows the Error Report photograph", None, || {
                        super::about::ass_error(ui, 160.0);
                    });
                }
            });
            return;
        }
        let here = cx.app.problems_here();
        let count = |s: Severity| problems.listed(st.source, here).filter(|p| p.severity == s).count();
        let counts: [(Level, usize, bool); 3] = std::array::from_fn(|n| (level(LEVELS[n]), count(LEVELS[n]), st.levels[n]));
        if let Some(n) = bar::centred(ui, size::FIELD, || findings::levels(ui, "problems-level", &counts)) {
            st.levels[n] = !st.levels[n];
        }
        bar::gap(ui);
        let sources: Vec<String> = std::iter::once(("Everything open", None))
            .chain(SOURCES.iter().map(|s| (source_label(s), Some(*s))))
            .map(|(words, source)| match problems.listed(source, here).count() {
                0 => words.to_owned(),
                n => format!("{words}  {n}"),
            })
            .collect();
        let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
        let on = SOURCES.iter().position(|s| Some(*s) == st.source).map_or(0, |i| i + 1);
        let tip = Tip::new("Found by", "Lists what one check found, or everything");
        let current = st.source.map_or("Everything open", source_label);
        if let Some(i) = Combo::new("problems-source", tip, current, SOURCE_W).bar().choose(ui, &sources, on) {
            st.selected = None;
            st.source = i.checked_sub(1).map(|i| SOURCES[i]);
        }
    });
    if check {
        if cx.app.xbox_watched() && st.source.is_none_or(|s| s == xbox::AREA) {
            cx.app.check_xbox();
        }
        cx.actions.push(Action::RefreshProblems(st.source.map(str::to_owned)));
    }
    if let Some(on) = watch {
        cx.app.watch_xbox(on);
        st.selected = None;
        st.source = on.then_some(xbox::AREA);
    }
}

fn list(cx: &mut Cx<'_, '_>, st: &mut ProblemsUi, [w, h]: [f32; 2], pick: Option<usize>) {
    let ui = cx.ui;
    let problems = &cx.app.problems;
    let typed = st.find.trim().to_lowercase();
    let finds = |p: &Problem| typed.split_whitespace().all(|word| [&p.message, &p.target, &p.code].iter().any(|s| s.to_lowercase().contains(word)));
    // The room the original Xbox has is all notes: whoever looks at that
    // check alone sees them.
    let alone = st.source == Some(xbox::AREA);
    let listed = |p: &Problem| alone || LEVELS.iter().zip(st.levels).any(|(s, on)| on && *s == p.severity);
    let here = cx.app.problems_here();
    // One asked for by name shows, whatever is in front.
    if let Some(p) = pick.map(|i| &problems.rows[i]).filter(|p| !here.has(p)) {
        st.source = Some(p.source);
    }
    let mut groups = grouped(&problems.rows, |p| listed(p) && st.source.map_or_else(|| here.has(p), |s| p.source == s) && finds(p));
    if let Some(index) = pick
        && let Some(group) = groups.iter().find(|group| group.contains(&index))
    {
        st.selected = Some(index);
        let p = &problems.rows[group[0]];
        st.open.insert(format!("{}-{}-{}", p.source, p.code, group[0]));
    }
    if let Some((by, down)) = st.sorted {
        let key = |g: &Vec<usize>| {
            let p = &problems.rows[g[0]];
            // Numbers of one length sort as words.
            match by {
                0 => p.message.to_lowercase(),
                1 => problems.seen(p).map(|s| format!("{:010}", s.times)).unwrap_or_default(),
                2 => problems.seen(p).and_then(|s| s.first).map(|s| format!("{s:010.2}")).unwrap_or_default(),
                3 => place(p).to_lowercase(),
                _ => fix(cx.app, p).0,
            }
        };
        groups.sort_by_cached_key(key);
        if !down {
            groups.reverse();
        }
    }
    if groups.is_empty() {
        let left_out = problems.listed(st.source, here).count();
        if left_out > 0 {
            let words = format!("{} left out", crate::app::frame::plural(left_out, "problem is", "problems are"));
            if feedback::empty(ui, "problems-all", Icon::Filter, &words, "By its level, or by the search", Some(("Show all", "Lists every level and empties the search")), [w, h]) {
                st.levels = [true; 3];
                st.find.clear();
            }
        } else if cx.app.checking().is_none() {
            let ran = problems.ran.iter().any(|v| st.source.is_none_or(|s| v["source"] == s));
            let (icon, words, hint) = if ran { (Icon::Done, "Nothing is wrong", "Check again after a change") } else { (Icon::Info, "These checks have not run", "Check runs them") };
            if feedback::empty(ui, "problems-again", icon, words, hint, Some(("Check", "Runs the checks again")), [w, h]) {
                cx.actions.push(Action::RefreshProblems(st.source.map(str::to_owned)));
            }
        }
        return;
    }
    // Only what the running game says has a count and a time.
    let layout = if groups.iter().flatten().any(|i| problems.seen(&problems.rows[*i]).is_some()) { Layout::Seen } else { Layout::Problems };
    scroll(ui, "##problems", [w, h], || {
        if let Some(by) = findings::head_for(ui, "problems-head", st.sorted, layout) {
            // A third press gives the worst first again.
            st.sorted = match st.sorted {
                Some((was, true)) if was == by => Some((by, false)),
                Some((was, false)) if was == by => None,
                _ => Some((by, true)),
            };
        }
        let [head_w, head_h] = [ui.content_region_avail()[0], (h - size::BAND).max(1.0)];
        scroll(ui, "##problem-rows", [head_w, head_h], || rows(ui, cx.app, cx.actions, cx.focused, st, &groups, layout));
    });
}

#[allow(clippy::too_many_arguments)]
fn rows(ui: &Ui, app: &App, actions: &mut Vec<Action>, focused: bool, st: &mut ProblemsUi, groups: &[Vec<usize>], layout: Layout) {
    let problems = &app.problems.rows;
    let mut lines = Vec::new();
    for group in groups {
        let several = group.len() > 1;
        if several {
            let p = &problems[group[0]];
            let key = format!("{}-{}-{}", p.source, p.code, group[0]);
            let open = st.open.contains(&key);
            lines.push(Line::Many(group, key, open));
            if !open {
                continue;
            }
        }
        lines.extend(group.iter().map(|i| Line::One(*i, several)));
    }
    st.shown.extend(lines.iter().filter_map(|l| if let Line::One(i, _) = l { Some(*i) } else { None }));
    tight(ui, || {
        for n in ListClipper::new(lines.len()).items_height(size::ROW).begin(ui).iter() {
            match &lines[n] {
                Line::Many(group, key, open) => {
                    let p = &problems[group[0]];
                    let places = format!("{} places", group.len());
                    let row = Finding::new(&format!("problems-{key}"), level(p.severity), p.words(), &places).does("Several that say the same").fold(*open).show_in(ui, layout);
                    if let Some(FindingHit::Fold(to)) = row.0 {
                        if to { st.open.insert(key.clone()) } else { st.open.remove(key) };
                    }
                }
                Line::One(i, inside) => one(ui, app, &problems[*i], *i, *inside, st, actions, focused, layout),
            }
        }
    });
    if let Some(_menu) = menu::here(ui, MENU)
        && let Some(i) = st.menu
        && let Some(p) = problems.get(i)
    {
        menu_rows(ui, app, p, i, actions);
    }
}

#[allow(clippy::too_many_arguments)]
fn one(ui: &Ui, app: &App, p: &Problem, i: usize, inside: bool, st: &mut ProblemsUi, actions: &mut Vec<Action>, focused: bool, layout: Layout) {
    let (words, does) = fix(app, p);
    let seen = app.problems.seen(p);
    // The game's own words, for who wants to look one up.
    let raw = seen.map(|s| format!("The game says: {}", s.said));
    let (times, first) = (seen.map(|s| s.times.to_string()).unwrap_or_default(), seen.and_then(|s| s.first).map(game_errors::clock).unwrap_or_default());
    let more: Vec<String> = [raw, Some(p.code.clone()), p.asset.clone(), p.field.as_ref().map(|f| format!("field {f}")), p.path.clone()].into_iter().flatten().filter(|s| !s.is_empty()).collect();
    let (id, more) = (format!("problem-{i}"), more.join("\n"));
    let row = Finding::new(&id, level(p.severity), p.words(), place(p)).does(&more).seen(&times, &first).fix(&words, does).inside(inside).selected(st.selected == Some(i), focused);
    let (hit, on) = row.show_in(ui, layout);
    if on.hovered && let Some(index) = app.problem_bsp(p) {
        super::areas::bsp_tip(app, &on, index, p.words());
    }
    match hit {
        Some(FindingHit::Pick) => {
            st.selected = Some(i);
            if matches!(Target::of(p), Some(Target::Start(_))) {
                actions.push(Action::OpenProblem(i));
            }
        }
        Some(FindingHit::Open) => {
            st.selected = Some(i);
            actions.push(Action::OpenProblem(i));
        }
        Some(FindingHit::Fix) => {
            st.selected = Some(i);
            actions.push(repair(p, i));
        }
        Some(FindingHit::Fold(_)) | None => {}
    }
    if on.asks_menu(ui) {
        (st.selected, st.menu) = (Some(i), Some(i));
        menu::open_here(ui, MENU);
    }
}

fn repair(p: &Problem, i: usize) -> Action {
    match Target::of(p) {
        Some(Target::Start(_) | Target::Area(_)) => Action::RepairProblem(p.clone()),
        _ if p.area == unpackaged::AREA => Action::RepairProblem(p.clone()),
        _ if p.area == bsp_problems::AREA => Action::FixBsps(p.field.clone()),
        _ if p.area == flag_rules::AREA => Action::FixLeftOutFlags,
        _ => Action::OpenProblem(i),
    }
}

fn menu_rows(ui: &Ui, app: &App, p: &Problem, i: usize, actions: &mut Vec<Action>) {
    let (words, does) = fix(app, p);
    let why = words.is_empty().then_some("It names no tag, file or page to open");
    if MenuRow::new("problem-open", "Go to it").does("Opens what it is about").off(why).show(ui) {
        actions.push(Action::OpenProblem(i));
    }
    if (matches!(p.area.as_str(), bsp_problems::AREA | flag_rules::AREA | unpackaged::AREA) || matches!(Target::of(p), Some(Target::Start(_) | Target::Area(_)))) && MenuRow::new("problem-fix", &words).does(does).show(ui) {
        actions.push(repair(p, i));
    }
    menu::rule(ui);
    if MenuRow::new("problem-copy", "Copy").does("Copies its words").icon(Icon::Copy).show(ui) {
        interact::set_system_text(ui, &format!("{}\t{}", p.message, place(p)));
    }
    if let Some(path) = &p.path {
        if MenuRow::new("problem-path", "Copy path").does("Copies the path of its file").show(ui) {
            interact::set_system_text(ui, path);
        }
        if MenuRow::new("problem-reveal", host_shell::words::show_in_manager()).does("Shows its file in the Finder").show(ui) {
            actions.push(Action::RevealPath(path.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_groups_keep_location_indexes_and_separate_severities() {
        let issue = Problem {
            source: "ui", area: "ui".into(), code: "missing".into(), severity: Severity::Error,
            message: "Image missing".into(), target: "screen/0".into(), asset: None,
            field: None, path: None, tool: None, at: None,
        };
        let rows = [
            issue.clone(), Problem {severity: Severity::Note, ..issue.clone()},
            Problem {target:"screen/1".into(), ..issue.clone()},
            Problem {source:"hud", ..issue},
        ];
        assert_eq!(grouped(&rows, |_| true), [vec![0, 2], vec![1], vec![3]]);
        assert_eq!(grouped(&rows, |p| p.source == "hud"), [vec![3]]);
        assert_eq!(grouped(&rows, |p| p.severity != Severity::Note), [vec![0, 2], vec![3]]);
        assert!(grouped(&rows[1..2], |p| p.severity != Severity::Note).is_empty());
        let mut problems = crate::app::problems::Problems::default();
        problems.rows = rows.to_vec();
        let all = crate::app::problems::Here { ui: true, hud: true };
        assert_eq!(problems.badge(all), (3, Severity::Error));
        assert_eq!(problems.badge(crate::app::problems::Here { ui: false, hud: true }), (1, Severity::Error));
        problems.rows.retain(|p| p.severity == Severity::Note);
        assert_eq!(problems.badge(all), (0, Severity::Note));
        assert_eq!(problems.counts(None)["note"], 1);
        problems.rows[0].severity = Severity::Warning;
        assert_eq!(problems.badge(all), (1, Severity::Warning));
    }

    /// Every finding that can be gone to says so in its link, and one that
    /// names nothing has none.
    #[test]
    fn a_finding_links_to_what_it_is_about() {
        let app = App::new();
        let fix = |p: &Problem| super::fix(&app, p);
        let bare = Problem {
            source: "check", area: "models".into(), code: "x".into(), severity: Severity::Error,
            message: "x".into(), target: String::new(), asset: None,
            field: None, path: None, tool: None, at: None,
        };
        assert_eq!(fix(&bare).0, "");
        assert_eq!(place(&bare), "Checks");
        let tag = Problem { asset: Some("tag:bipd:a".into()), ..bare.clone() };
        assert_eq!(fix(&tag).0, "Open the tag");
        assert_eq!(fix(&Problem { field: Some("mass".into()), ..tag }).0, "Show the field");
        assert_eq!(fix(&Problem { at: Some((12, 1)), ..bare.clone() }).0, "Go to line 12");
        assert_eq!(fix(&Problem { tool: Some(crate::app::ToolKind::Hud), ..bare.clone() }).0, "Open HUD");
        assert_eq!(fix(&Problem { area: flag_rules::AREA.into(), ..bare.clone() }).0, "Fix all flags");
        assert_eq!(fix(&Problem { area: "jobs".into(), path: Some("/a/b.log".into()), ..bare.clone() }).0, "Open the log");
        let level = |code: &str| Problem { area: level_checks::AREA.into(), code: code.into(), ..bare.clone() };
        assert_eq!(fix(&level("start.14.0.0.0")).0, "Move it out");
        assert_eq!(fix(&level("area.2")).0, "Bake this area");
        assert_eq!(fix(&level("trap.0")).0, "Show me");
        let tag = Problem { area: unpackaged::AREA.into(), ..bare.clone() };
        assert!(fix(&tag).0.starts_with("Add to "));
        assert!(matches!(repair(&tag, 0), Action::RepairProblem(_)));
    }
}
