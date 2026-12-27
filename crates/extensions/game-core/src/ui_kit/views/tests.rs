use super::*;
use crate::ui_kit::preview;
use crate::ui_kit::screens;

fn read(body: &str) -> Result<ScreenDoc, DataError> {
    let text = format!("screen: t\n{body}");
    ScreenDoc::parse("t", &text, data::design())
}

fn list(options: &str, rest: &str) -> Result<ScreenDoc, DataError> {
    let options = if options.is_empty() { String::new() } else { format!("options:\n{options}") };
    read(&format!("view: list\n{options}backing: shell\nstates:\n  focus-0:\n    focus: 0\nwidgets:\n  title:\n    text: \"T\"\n{rest}"))
}

fn options(pairs: &[(&str, &str)]) -> Options {
    let value = |v: &str| match v.parse::<i32>() {
        Ok(n) => OptionValue::Number(n),
        Err(_) if v == "true" || v == "false" => OptionValue::Bool(v == "true"),
        Err(_) => OptionValue::Choice(v.into()),
    };
    pairs.iter().map(|(k, v)| (k.to_string(), value(v))).collect()
}

fn placed(name: &str, pairs: &[(&str, &str)]) -> Placed {
    place(name, &options(pairs), data::design()).unwrap_or_else(|(at, what)| panic!("{pairs:?}: {at}: {what}"))
}

/// Every mix of a view's options, with the least and the most of a number.
fn mixes(view: &ViewDef) -> Vec<Options> {
    let mut all = vec![Options::new()];
    for o in view.options {
        let values: Vec<OptionValue> = match o.values {
            Values::Bool => vec![OptionValue::Bool(true)],
            Values::Choice(c) => c.iter().map(|(n, _)| OptionValue::Choice((*n).into())).collect(),
            Values::Number { least, most, .. } => vec![OptionValue::Number(least), OptionValue::Number(most)],
        };
        let with: Vec<Options> = all
            .iter()
            .flat_map(|m| {
                values.iter().map(|v| {
                    let mut m = m.clone();
                    m.insert(o.name.into(), v.clone());
                    m
                })
            })
            .collect();
        all.extend(with);
    }
    all
}

/// Every mix of options either places everything on the page, with no two
/// pieces over each other, or is refused with the option to change.
#[test]
fn every_mix_of_options_is_laid_out_or_refused() {
    let page = crate::ui_kit::layout::SAFE;
    for view in all() {
        let mut drawn = 0;
        for mix in mixes(view) {
            let p = match place(view.name, &mix, data::design()) {
                Ok(p) => p,
                Err((at, what)) => {
                    assert!(at.starts_with("options."), "{} {mix:?}: {at}", view.name);
                    assert!(what.contains("write "), "{} {mix:?}: {what}", view.name);
                    continue;
                }
            };
            drawn += 1;
            let texts: Vec<(&String, [i16; 4])> = p
                .widgets
                .iter()
                .filter(|(_, w)| w.art.is_none())
                .filter_map(|(id, w)| Some((id, rect_of(w)?)))
                .collect();
            for (n, (id, a)) in texts.iter().enumerate() {
                let [t, l, b, r] = *a;
                assert!(t > b && l < r, "{} {mix:?}: {id} is empty, {a:?}", view.name);
                assert!(
                    t <= page.top && l >= page.left && b >= page.bottom && r <= page.right,
                    "{} {mix:?}: {id} leaves the page, {a:?}",
                    view.name
                );
                for (other, o) in &texts[n + 1..] {
                    let apart = t <= o[2] || o[0] <= b || r <= o[1] || o[3] <= l;
                    assert!(apart, "{} {mix:?}: {id} {a:?} is over {other} {o:?}", view.name);
                }
            }
        }
        assert!(drawn > 0, "{} draws nothing", view.name);
    }
}

/// The places on the design file's grid.
#[test]
fn a_list_is_where_its_options_say() {
    let full = placed("list", &[("description", "under")]);
    assert_eq!((full.list().anchor, full.list().skin), ([-254, 130], 2));
    let [top, left, _, right] = full.rect("description").unwrap();
    let rows = rows_of(full.list());
    assert_eq!((top, left, right), (rows.cap - 8, rows.label, 204));

    let left = placed("list", &[("place", "left"), ("description", "side"), ("picture", "map")]);
    assert_eq!(left.rect("art.1"), Some([177, 39, -30, 259]));
    let help = left.rect("description").unwrap();
    assert_eq!([help[0], help[1], help[3]], [-38, 39, 259], "eight under the picture, as wide as it");

    let right = placed("list", &[("place", "right"), ("description", "side")]);
    assert_eq!(rows_of(right.list()).right, 259, "its bars end at the page's right");
    assert_eq!(right.rect("description").unwrap()[1], -258);

    // A picture or a frame of a screen with a list goes with that list alone.
    let screen_of = |p: &Placed, id: &str| p.widgets[id].art.as_ref().map(|a| a.screen);
    assert_eq!(screen_of(&left, "art.1"), Some(crate::skulls_menu::LEVEL_SELECT_SCREEN_ID));
    let right = placed("list", &[("place", "right"), ("picture", "map")]);
    assert_eq!((screen_of(&right, "art.0"), right.rect("art.0")), (Some(14), Some([177, -258, -30, -38])));
    assert_eq!(full.list().bitmaps_left_of, i16::MAX);
    assert_eq!(placed("list", &[("tabs", "3")]).list().bitmaps_left_of, i16::MIN, "moved down, it has no frame");

    assert_eq!(placed("list", &[("place", "top")]).list().visible, 3);
    assert_eq!(placed("list", &[("rows", "5")]).list().visible, 5);
    assert_eq!(placed("list", &[]).list().visible, 8);
}

/// The columns of a table are level, and its lines a row apart.
#[test]
fn a_table_is_under_its_rows() {
    let p = placed("list", &[("place", "left"), ("rows", "5"), ("table", "3"), ("heading", "true")]);
    let r = |id: &str| p.rect(id).unwrap_or_else(|| panic!("no {id}"));
    assert_eq!(r("panel.0")[1], r("text.heading")[1]);
    for k in 0..3 {
        let (label, value) = (r(&format!("panel.{}", 2 * k)), r(&format!("panel.{}", 2 * k + 1)));
        assert_eq!((label[0], label[2], label[3]), (value[0], value[2], value[1]));
        assert_eq!(label[0], r("panel.0")[0] - 22 * k as i16);
    }
    assert!(r("text.heading")[0] < rows_of(p.list()).bar);
}

#[test]
fn a_wrong_mix_is_refused_with_its_line_and_what_to_write() {
    for (options, rest, want) in [
        (
            "  description: side\n",
            "",
            "assets/ui/screens/t.yaml:4 options.description: a list on place: full is as wide as the page, so it has no side: write description: under, or place: left",
        ),
        (
            "  place: top\n  picture: map\n",
            "",
            "assets/ui/screens/t.yaml:5 options.picture: a list on place: top is as wide as the page, so a picture would lie on its rows: write place: left",
        ),
        (
            "  heading: true\n",
            "",
            "assets/ui/screens/t.yaml:4 options.heading: a heading is a table's: write table: 1 or more, or take heading out",
        ),
        (
            "  place: middle\n",
            "",
            "assets/ui/screens/t.yaml:4 options.place: middle is not one it takes: write full, left, right or top",
        ),
        (
            "  colour: red\n",
            "",
            "assets/ui/screens/t.yaml:4 options.colour: the list view has no option \"colour\": it has place, description, picture, rows, table, heading, columns, tabs",
        ),
        (
            "",
            "    at: [1, 2]\n",
            "assets/ui/screens/t.yaml:10 widgets.title.at: the list view places title: take this out, and move it with options (place, description, picture, rows, table, heading, columns, tabs)",
        ),
        (
            "",
            "  extra:\n    text: \"E\"\n",
            "assets/ui/screens/t.yaml:10 widgets.extra: the list view has no extra: with these options it has title, legend",
        ),
        (
            "",
            "  legend.2:\n    component: legend\n",
            "assets/ui/screens/t.yaml:10 widgets.legend.2: a screen has one legend: put these prompts in widgets.legend",
        ),
        (
            "",
            "  legend:\n    prompts: [[A, \"SELECT\"]]\n",
            "assets/ui/screens/t.yaml:11 widgets.legend.prompts: the legend has no way back: add [B, \"BACK\"], or take prompts out and the legend follows the focused row",
        ),
    ] {
        assert_eq!(list(options, rest).unwrap_err().to_string(), want);
    }
    let e = read("view: lists\n").unwrap_err().to_string();
    assert!(e.starts_with("assets/ui/screens/t.yaml:2 view: there is no view \"lists\": write one of list, detail,"), "{e}");
    for (line, want) in [
        ("kind: list\n", "t.yaml:3 kind: the list view gives the kind: take this line out"),
        ("layout: moved\n", "t.yaml:3 layout: the list view gives the layout: take this line out, and choose with options"),
    ] {
        let e = read(&format!("view: list\n{line}")).unwrap_err().to_string();
        assert!(e.contains(want), "{e}");
    }
    let e = read("kind: list\noptions:\n  place: left\n").unwrap_err();
    assert_eq!(e.at, "options");
}

/// What else a view refuses: each says where, and what to write.
#[test]
fn a_views_own_rules_are_refused_with_what_to_write() {
    let row = |n: usize, kind: &str| {
        let more = if kind == "value" { "    values: [\"1\", \"2\"]\n    current: 0\n" } else { "" };
        format!("  row.{n}:\n    kind: {kind}\n    text: \"R\"\n{more}")
    };
    let on = |view: &str, options: &str, rest: &str| {
        read(&format!("view: {view}\n{options}backing: shell\nstates:\n  s:\n    focus: 0\nwidgets:\n  title:\n    text: \"T\"\n{rest}"))
    };
    let refused = |view: &str, options: &str, rest: &str, at: &str, says: &str| {
        let e = on(view, options, rest).err().unwrap_or_else(|| panic!("{view} takes {options}{rest}"));
        assert_eq!(e.at, at, "{e}");
        assert!(e.what.contains(says), "{e}");
    };
    refused("list", "options:\n  place: left\n  columns: 2\n", "", "options.columns", "write place: full");
    refused("list", "options:\n  tabs: 1\n", "", "options.tabs", "write tabs: 2 or more");
    refused("list", "options:\n  columns: 2\n  tabs: 2\n", "", "options.columns", "write columns: 1");
    let value = format!("rows:\n{}", row(0, "value"));
    refused("list", "options:\n  tabs: 2\n", &value, "rows.row.0.kind", "write kind: pick");
    // Headings.
    let rows = |kinds: &[&str]| format!("rows:\n{}", kinds.iter().enumerate().map(|(n, k)| row(n, k)).collect::<String>());
    refused("list", "", &rows(&["heading", "action"]), "rows.row.0", "opens on its first row");
    refused("list", "", &rows(&["action", "heading"]), "rows.row.1", "nothing under it");
    assert!(on("list", "", &rows(&["action", "heading", "action"])).is_ok());
    // What stands in for the rows.
    let blank = "blank:\n  loading:\n    text: \"Loading\"\n";
    refused("list", "", blank, "blank.loading", "no state shows it");
    refused("form", "", blank, "blank.loading", "take blank out");
    // A form, a scoreboard, progress.
    refused("form", "", &rows(&["action"]), "rows", "a field to fill in");
    refused("form", "", &rows(&["value", "value"]), "rows.row.1", "the row that sends it");
    refused("form", "", &rows(&["value"; 9]), "rows", "room for 8");
    refused("scoreboard", "options:\n  lines: 13\n", "", "options.lines", "write lines: 12 or fewer");
    let short = "rows:\n  row.0:\n    kind: action\n    text: \"P\"\n    values: [\"1\"]\n";
    refused("scoreboard", "", short, "rows.row.0.values", "1 figures where the scoreboard has 3 columns");
    refused("notice", "", &rows(&["action"]), "rows", "write view: message");
    // The cards view names their layout.
    let cards = "cards:\n  layout: grid\n  items:\n    card.0:\n      name: \"A\"\n    card.1:\n      name: \"B\"\n";
    refused("cards", "", cards, "cards.layout", "show: row, carousel or grid");
}

/// A message's answers are at the foot of the dialog, and its words have the
/// lines they leave.
#[test]
fn answers_are_at_the_foot_of_the_dialog() {
    for size in ["large", "small"] {
        let (two, three) = (placed("message", &[("size", size), ("answers", "2")]), placed("message", &[("size", size), ("answers", "3")]));
        let last = |p: &Placed| p.list().anchor[1] - 22 * (p.list().visible - 1);
        assert_eq!(last(&two), last(&three), "{size}: the last answer stays");
        assert!(two.lines("body") > three.lines("body"), "{size}");
        assert!(two.rect("body").unwrap()[2] > first_label(two.list())[0], "{size}");
        assert!(two.rect("status").is_none() && placed("message", &[("size", size)]).rect("status").is_some());
    }
}

/// Left and right cross two columns, the shorter one's last row standing in
/// for a row that is not there.
#[test]
fn two_columns_are_crossed_level() {
    let p = placed("list", &[("columns", "2"), ("rows", "4")]);
    assert_eq!(p.shown(), Some(8));
    assert_eq!([p.across(1, 7, true), p.across(3, 7, true), p.across(5, 7, false)], [Some(5), Some(6), Some(1)]);
    assert_eq!([p.across(1, 4, true), p.across(1, 7, false), p.across(5, 7, true)], [None; 3]);
    let ([x, y], at) = (p.second.unwrap(), p.list().anchor);
    assert_eq!(y, at[1], "level");
    assert!(x > rows_of(p.list()).right, "clear of the first");
}

/// The focus passes over a heading, both ways.
#[test]
fn the_focus_passes_over_a_heading() {
    use crate::ui_kit::spec::step_over;
    use components::row;
    let rows = [row::action("A"), row::heading("two"), row::action("B")];
    assert_eq!(rows[1].label, "TWO");
    assert_eq!((step_over(&rows, 0, true), step_over(&rows, 2, false)), (Some(2), Some(0)));
}

/// A state of a list that is loading, empty or failed has one row that says
/// so, and only a failed one is asked for again.
#[test]
fn a_list_says_what_stands_in_for_its_rows() {
    let doc = data::require("layout.list.states").unwrap();
    let states = states_of(&doc).unwrap();
    assert_eq!(states.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), BLANKS);
    for (name, s) in &states {
        assert_eq!(s.rows.len(), 1, "{name}");
        assert_eq!(s.rows[0].label, doc.blank[name.as_str()].text);
        let prompts = s.rows[0].prompts.as_ref().unwrap();
        assert_eq!(prompts.len(), if name == "failed" { 2 } else { 1 }, "{name}");
    }
}

/// The tab that is on is white, whichever a state says, and the legend says
/// how to turn.
#[test]
fn one_tab_is_on() {
    let doc = data::require("layout.list.tabs").unwrap();
    let states = states_of(&doc).unwrap();
    for (n, (name, s)) in states.iter().enumerate() {
        let on: Vec<&str> = s.texts.iter().filter(|t| t.colour == [1.0; 3] && t.id.starts_with("tab.")).map(|t| t.id.as_str()).collect();
        assert_eq!(on, [format!("tab.{n}")], "{name}");
        assert!(s.rows[0].prompts.as_ref().unwrap().iter().any(|p| p.text.eq_ignore_ascii_case("tab")), "{name}");
    }
}

/// An optional text a screen fills stays in its doc.
#[test]
fn a_named_optional_text_is_kept_when_written() {
    for page in ["layout.form", "layout.dialog.small"] {
        let d = data::require(page).unwrap();
        assert_eq!(ScreenDoc::parse(page, &data::to_yaml(&d), data::design()).unwrap(), *d, "{page}");
    }
    assert!(data::to_yaml(&data::require("layout.form").unwrap()).contains("text: \"{error}\""));
}

/// More rows than show need `scrolls`, or the focus runs off the end.
#[test]
fn rows_that_do_not_show_are_refused() {
    let rows: String = (0..6).map(|k| format!("  row.{k}:\n    kind: action\n    text: \"R\"\n")).collect();
    let e = list("  rows: 5\n", &format!("rows:\n{rows}")).unwrap_err();
    assert_eq!(e.at, "rows");
    assert!(e.what.starts_with("6 rows where 5 show"), "{}", e.what);
    assert!(list("  rows: 6\n", &format!("rows:\n{rows}")).is_ok());
}

/// What a doc on a view is written as is what was read, and laid out again it
/// is the same.
#[test]
fn a_doc_on_a_view_is_written_without_what_the_view_gives() {
    let d = list("  place: left\n  description: side\n", "").unwrap();
    assert_eq!((d.kind.as_str(), d.layout.is_some()), ("list", true));
    assert!(d.widgets.contains_key("description"));
    let text = data::to_yaml(&d);
    for given in ["kind:", "layout:", " at:", " size:", "component:", "art."] {
        assert!(!text.contains(given), "{given} in\n{text}");
    }
    assert!(text.contains("view: list\noptions:\n  place: left\n  description: side\n"), "{text}");
    assert_eq!(ScreenDoc::parse("t", &text, data::design()).unwrap(), d);
}

#[test]
fn an_option_is_set_and_taken_back() {
    let d = list("", "").unwrap();
    let under = d.with_option("description", Some(OptionValue::Choice("under".into()))).unwrap();
    assert!(under.widgets.contains_key("description"));
    assert_eq!(under.with_option("description", None).unwrap(), d);
    assert!(d.with_option("description", Some(OptionValue::Choice("side".into()))).unwrap_err().contains("write description: under"));
    let left = d.with_view("list", options(&[("place", "left")])).unwrap();
    assert_eq!(left.widget("title").and_then(|w| w.text.as_deref()), Some("T"), "its words stay");
}

/// The legend is made of what the focused row does, and always says how to
/// leave.
#[test]
fn the_legend_follows_the_focused_row() {
    let says = |r: Option<RowSpec>, extra: &[Prompt]| -> Vec<(Vec<Glyph>, String)> {
        legend(r.as_ref(), extra).into_iter().map(|p| (p.glyphs, p.text)).collect()
    };
    use components::row;
    let last = |v: &[(Vec<Glyph>, String)]| v.last().map(|p| p.0.clone());
    let y = Prompt::new(&[Glyph::Y], "Friends");
    for r in [row::action("A"), row::value("V", &["1", "2"], 0), row::open("O", "t"), row::text("T", "", 5)] {
        let v = says(Some(r), std::slice::from_ref(&y));
        assert_eq!(v.len(), 3, "{v:?}");
        assert_eq!(last(&v), Some(vec![Glyph::B]));
    }
    assert_eq!(says(Some(row::info("I", "v")), &[]).len(), 1);
    assert_eq!(says(None, &[Prompt::new(&[Glyph::B], "Leave")]).len(), 1, "one way back");
}

/// Every one of our screens is on a view, or on the list of those still to
/// move; the list holds no other.
#[test]
fn a_screen_is_on_a_view_or_still_to_move() {
    for name in screens::NAMES.iter().filter(|n| !n.starts_with("design.")) {
        let Some(doc) = data::screen(name) else { continue };
        assert_ne!(
            doc.view.is_some(),
            BY_HAND.contains(name),
            "{name}: a screen names a view (docs/extensions/game/ui-views.md); one that does comes off views::BY_HAND"
        );
    }
    for name in BY_HAND {
        assert!(data::screen(name).is_some(), "{name} is not a screen");
    }
}

/// A picker shows each view in every mix of options it has, and nothing on it
/// runs past an edge or into another piece.
#[test]
fn every_view_has_a_sample_with_nothing_wrong() {
    let from = preview::From::Synthetic;
    for view in all() {
        // Two options at a time: each is drawn and checked.
        for mix in mixes(view).into_iter().filter(|m| m.len() <= 2) {
            if place(view.name, &mix, data::design()).is_err() {
                continue;
            }
            let spec = sample(view.name, &mix).unwrap_or_else(|e| panic!("{} {mix:?}: {e}", view.name));
            if let ("list", Some(OptionValue::Number(rows))) = (view.name, mix.get("rows")) {
                let columns = if mix.get("columns") == Some(&OptionValue::Number(2)) { 2 } else { 1 };
                assert_eq!(spec.rows.len(), *rows as usize * columns, "{mix:?}: as many rows as it shows");
            }
            let drawn = from.view(&spec, "sample").unwrap();
            let r = crate::ui_kit::findings::of_view(&drawn, from.source(), crate::ui_kit::layout::Rules::for_spec(&spec), Vec::new());
            let wrong: Vec<_> = r.findings.iter().filter(|f| ["unsafe", "text_overlap", "on_other_art", "misplaced"].contains(&f.kind.as_str())).collect();
            assert!(wrong.is_empty(), "{} {mix:?}: {wrong:?}", view.name);
        }
    }
}

/// The `full` state of a screen whose code makes its rows is a real sample:
/// the most rows, each with its longest words.
#[test]
fn a_screens_full_state_has_all_it_can_hold() {
    let full = |name: &str| {
        let mut s = crate::ui_kit::screens::states(name).unwrap();
        let at = s.iter().position(|(n, _)| n == FULL).unwrap_or_else(|| panic!("{name} has no {FULL} state"));
        s.swap_remove(at).1
    };
    let home = full("campaign-home");
    let labels: Vec<&str> = home.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Resume Halo CE", "Resume Halo 2", "Resume Halo 3", "New Campaign", "Co-op"]);
    let cells = home.texts.iter().filter(|t| t.id.starts_with("panel.") && !t.text.is_empty()).count();
    assert_eq!(cells, 16, "eight lines of a label and a value");
    let coop = full("coop");
    let value = |i: usize| coop.rows[i].cells(ValueStyle::Column).1.unwrap_or_default();
    assert_eq!(
        [value(0), value(1), value(3), value(4), value(5)],
        ["Assault on the Control Room", "Legendary", "MasterChief1170 is in; ready", "1000 ms", "Ready"]
    );
    for name in ["skulls", "skulls.h1"] {
        let s = full(name);
        let longest = s.rows.iter().filter_map(|r| r.description.as_ref()).map(String::len).max();
        assert_eq!(s.rows[s.focus].description.as_ref().map(String::len), longest, "{name}: the longest help has the focus");
    }
    let bots = full("clankers");
    let rows = &bots.dialog.as_ref().unwrap().rows;
    let longest = rows.iter().filter_map(|r| r.description.as_ref()).map(String::len).max();
    assert_eq!(rows[bots.focus].description.as_ref().map(String::len), longest);
}
