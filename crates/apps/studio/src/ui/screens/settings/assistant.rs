//! Settings > Assistant: the skills and the servers of tools the owner adds
//! (docs/apps/studio/assistant.md, "Skills" and "Servers of tools"). What a
//! new one can run and where it is from is shown before it is added.

use dear_imgui_rs::{StyleColor, TableColumnWidth, Ui};

use super::{Part, Sections};
use crate::assistant::conversation::Choice;
use crate::assistant::extras::{Found, OWN, On, Runs, Server, Skill, Test, Turn};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Stick};
use crate::ui::kit::dialog::{Body, Dialog, Foot};
use crate::ui::kit::row::Table;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{line, Touch};
use crate::ui::kit::{menu, talk, words};
use crate::ui::screens::usage;
use crate::ui::shell::Cx;

#[path = "pictures.rs"]
mod pictures;

const ADD_SKILL: &str = "Add a skill###settings-add-skill";
const ADD_SERVER: &str = "Add a server of tools###settings-add-server";
const NO_DIALOGS: &str = "File pickers open in the window only";
/// The most of a list that is written out.
const NAMED: usize = 12;

pub(super) struct Assistant {
    sample: pictures::Sample,
    show_builtin: bool,
    open: [bool; 4],
    /// The link typed for a skill, while its dialog is up.
    link: Option<String>,
    /// The skills added in the dialog that is up.
    added: Vec<String>,
    server: Option<Draft>,
    wrong: String,
}

impl Default for Assistant {
    fn default() -> Self {
        Self { sample: Default::default(), show_builtin: false, open: [true; 4], link: None, added: Vec::new(), server: None, wrong: String::new() }
    }
}

/// A server as it is typed. Its keys go with it.
#[derive(Default)]
struct Draft {
    name: String,
    line: String,
    keys: Vec<(String, String)>,
}

/// What a row was asked.
enum Asked {
    Turn(Turn),
    Remove,
    Test,
}

/// The first of `all`, and how many more there are.
fn some(all: &[String]) -> String {
    let more = all.len().saturating_sub(NAMED);
    let first = all[..all.len().min(NAMED)].join(", ");
    if more == 0 { first } else { format!("{first} and {more} more") }
}

/// Folder and server keys stay stable for settings, actions and probes.
fn display_name(key: &str) -> String {
    if key.contains(' ') || key.contains(char::is_uppercase) {
        return key.to_owned();
    }
    let mut name = key.replace(['-', '_'], " ");
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

/// One boxed list with a source column between the name and the controls.
fn entries(ui: &Ui, id: &str, test: Option<Button<'_>>, draw: impl FnOnce(&Table<'_>)) {
    layout::column(ui, |column| {
        let mut inset = super::field_inset(column.width());
        inset.right = space::icon();
        column.inset(inset, |list| {
            list.put(|w| {
                ui.group(|| {
                    let _face = crate::theme::Around::default()
                        .colour(StyleColor::TableRowBg, t::LIST)
                        .colour(StyleColor::TableRowBgAlt, t::LIST)
                        .colour(StyleColor::TableBorderLight, t::ROW_LINE);
                    let _padding = crate::theme::push_cell_padding([space::edge(), (size::PANE_TOOLS - size::field()).max(0.0) * 0.5]);
                    let scope = size::LEVEL_CARD.min(w / 3.0);
                    let actions = size::FIELD + test.map_or(0.0, |button| button.natural(ui) + space::word());
                    if let Some(table) = Table::data(ui, id, 3, [w, 0.0]) {
                        table.column("Name", Some(TableColumnWidth::Fixed((size::DIALOG_CAP - space::edge()).min(w / 3.0))));
                        table.column("Source", Some(TableColumnWidth::Stretch(1.0)));
                        table.column("Actions", Some(TableColumnWidth::Fixed(scope + space::word() + actions)));
                        draw(&table);
                    }
                });
                line(&crate::theme::paint(), ui.item_rect_min(), ui.item_rect_max(), t::FIELD_LINE);
            });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn entry(ui: &Ui, table: &Table<'_>, id: &str, tip: Tip<'_>, source: &str, summary: Option<&str>, tested: Option<([f32; 4], &str)>) -> Touch {
    table.row(size::PANE_TOOLS);
    table.cell(0);
    let name = field::Shown { ink: t::TEXT, ..field::Shown::new(&format!("{id}-name"), tip, tip.name, ui.content_region_avail()[0].max(1.0)) }.show(ui);
    table.cell(1);
    let summary = summary.map(str::trim).filter(|s| {
        !s.is_empty() && !s.contains('\n') && ui.calc_text_size(*s)[0] <= ui.content_region_avail()[0]
    });
    table.text_beside(&name, t::DIM, summary.unwrap_or(source));
    // How its test went, under where it comes from: the row grows to say it whole.
    if let Some((ink, words)) = tested {
        layout::column(ui, |under| {
            under.space(size::field());
            under.put(|w| words::paragraph(ui, words, ink, w));
        });
    }
    table.cell(2);
    name
}

fn entry_tools(
    ui: &Ui,
    id: &str,
    name: Touch,
    test: Option<Button<'_>>,
    mut scope: impl FnMut(f32),
) -> (bool, bool, crate::ui::kit::popup_anchor::Rect) {
    let mut columns = vec![Len::REST];
    if let Some(test) = test {
        columns.push(Len::Is(test.natural(ui)));
    }
    columns.push(Len::Is(size::field()));
    let mut tested = false;
    let mut opened = name.asks_menu(ui);
    let mut anchor = crate::ui::kit::popup_anchor::Rect { min: name.min, max: name.max };
    layout::across(ui, [ui.content_region_avail()[0], size::field()], &columns, space::word(), |i, cell| {
        match (i, test) {
            (0, _) => scope(cell.width()),
            (1, Some(test)) => tested = test.beside_field().width(cell.width()).show(ui),
            _ => {
                opened |= Tool::new(&format!("{id}-more"), Icon::More, "More", "Shows the source and ways to change this entry")
                    .side(cell.width().min(cell.height())).show(ui);
                let (min, max) = cell.corners();
                anchor = crate::ui::kit::popup_anchor::Rect { min, max };
            }
        }
    });
    (tested, opened, anchor)
}

fn test_button<'a>(id: &'a str, busy: bool, result: &'a str) -> Button<'a> {
    Button::new(id, "Test", result).off(busy.then_some("It is being asked"))
}

/// The choices of where a thing is on, and which is in effect.
fn places(on: &On, package: Option<&str>) -> (Vec<(String, Turn)>, usize) {
    let off = match on.elsewhere(package) {
        0 => "Off".to_owned(),
        1 => "Off here, on with another package".to_owned(),
        n => format!("Off here, on with {n} other packages"),
    };
    let mut all = vec![(off, Turn::Off)];
    if package.is_some() {
        all.push(("This package".to_owned(), Turn::Here));
    }
    all.push(("Everywhere".to_owned(), Turn::Everywhere));
    let now = on.state(package);
    let at = all.iter().position(|(_, turn)| *turn == now).unwrap_or(0);
    (all, at)
}

/// A skill or tool server with its scope, test and source actions.
#[allow(clippy::too_many_arguments)]
fn added(
    ui: &Ui,
    table: &Table<'_>,
    id: &str,
    tip: Tip<'_>,
    source: &str,
    places: &(Vec<(String, Turn)>, usize),
    test: Option<Button<'_>>,
    went: Option<([f32; 4], &str)>,
) -> Option<Asked> {
    let (all, at) = places;
    let options: Vec<&str> = all.iter().map(|(words, _)| words.as_str()).collect();
    let mut asked = None;
    let name_hit = entry(ui, table, id, tip, source, test.is_none().then_some(tip.does), went);
    let on = format!("{id}-on");
    let where_on = Tip::new("Where it is on", "The conversations that have it. A new choice counts from the next message");
    let (tested, open, anchor) = entry_tools(ui, id, name_hit, test, |width| {
        if let Some(to) = Combo::new(&on, where_on, options[*at], width).choose(ui, &options, *at) {
            asked = Some(Asked::Turn(all[to].1));
        }
    });
    if tested {
        asked = Some(Asked::Test);
    }
    if let Some(_popup) = menu::context_at(ui, &format!("{id}-actions"), anchor, open) {
        menu::group(ui, "Where it is on");
        for (i, (words, token)) in all.iter().enumerate() {
            if menu::MenuRow::new(&format!("{id}-scope-{i}"), words).radio(i == *at)
                .does("Applies to the next message").show(ui)
            {
                asked = Some(Asked::Turn(*token));
            }
        }
        menu::rule(ui);
        if menu::MenuRow::new(&format!("{id}-source"), "Copy source").does(tip.note).show(ui) {
            crate::ui::console::copy_text(ui, tip.note);
        }
        if menu::MenuRow::from_label(&format!("Remove##{id}-remove"))
            .danger().does("Removes it and its keys from ick").show(ui)
        {
            asked = Some(Asked::Remove);
        }
    }
    asked
}

impl Assistant {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, sections: &mut Sections, spark: &mut super::spark::SparkForm, pictures: &mut bool) {
        cx.app.assistant_open();
        let ui = cx.ui;
        if std::mem::take(&mut cx.app.upscale.open_settings) {
            sections.go(Part::Pictures);
        }
        let [mut who, mut skills, mut servers, mut local] = self.open;
        who |= sections.mark(ui, Part::Assistant);
        form::section(ui, "settings-assistant", "Assistant", "", &mut who, || {
            sections.mark(ui, Part::Connections);
            Self::who(cx);
            layout::column(ui, |column| {
                column.inset(super::field_inset(column.width()), |body| usage::cards(cx, body));
            });
        });
        skills |= sections.mark(ui, Part::Skills);
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_DIALOGS);
        let add = Button::new("settings-skill-add", "Add skill…", "Choose a folder or a link and review the skill").icon(Icon::Add);
        let (mut add_folder, mut add_link) = (false, false);
        let added = cx.app.assistant.settings().skills.len();
        let builtins = self.show_builtin || added == 0;
        let count = (added + if builtins { OWN.len() } else { 0 }).to_string();
        form::Head {
            id: "settings-skills", words: "Skills", note: &count,
            tools_w: add.natural(ui) + space::icon(),
            ..Default::default()
        }.show(ui, &mut skills, |_| (), || {
            if add.show(ui) {
                menu::open_below(ui, "##settings-skill-source", false);
            }
        }, || self.skills(cx, builtins));
        if let Some(_popup) = menu::popup(ui, "##settings-skill-source") {
            if added > 0 && menu::MenuRow::new("settings-show-builtin", "Show built-in skills")
                .does("Lists the skills that come with ick alongside the ones you added").check(self.show_builtin).show(ui)
            {
                self.show_builtin = !self.show_builtin;
            }
            add_folder = menu::MenuRow::new("settings-skill-folder", "Add from a folder")
                .does("Shows the skills in the folder before you add one").icon(Icon::Folder).off(no_dialogs).show(ui);
            add_link = menu::MenuRow::new("settings-skill-link", "Add from a link")
                .does("Shows the skills at the link before you add one").icon(Icon::Link).show(ui);
        }
        if add_folder && let Some(folder) = FileDialog::new().set_title("A folder with a skill").pick_folder() {
            self.begin_skill();
            cx.app.assistant_look_at(&folder.display().to_string());
        } else if add_link {
            self.begin_skill();
            cx.app.assistant.extras.offer = None;
        }
        servers |= sections.mark(ui, Part::Tools);
        let add = Button::new("settings-server-add", "Add server…", "By the command that starts it, or its link").icon(Icon::Add);
        let mut add_server = false;
        form::Head {
            id: "settings-servers", words: "Tools from other programs",
            note: &cx.app.assistant.settings().servers.len().to_string(), tools_w: add.natural(ui) + space::icon(),
            ..Default::default()
        }.show(ui, &mut servers, |_| (), || add_server = add.show(ui), || self.servers(cx));
        if add_server {
            (self.server, self.wrong) = (Some(Draft::default()), String::new());
        }
        spark.draw(ui, cx.app, sections);
        *pictures |= sections.mark(ui, Part::Pictures);
        form::section(ui, "settings-pictures", "Pictures", "Larger pictures from this disc", pictures, || self.sample.draw(cx, sections));
        let show_local = {
            let job = cx.app.upscale.job();
            job.busy || job.proposal.as_ref().is_some_and(|job| job.busy) || matches!(job.phase, "done" | "stopped" | "failed")
        };
        if show_local {
            let disc = if cx.app.play_disc().is_some() { "Halo 2" } else { "" };
            form::section(ui, "settings-picture-local", "On this computer", disc, &mut local, || self.sample.progress(cx));
        }
        self.open = [who, skills, servers, local];
        self.skill_dialog(cx);
        self.server_dialog(cx);
    }

    fn who(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let choice = cx.app.assistant.settings().choice;
        let tip = Tip::new("Who answers", "The program that starts new conversations");
        let standing = cx.app.assistant_standing(choice);
        let status = standing.words();
        let labels = Choice::ALL.map(Choice::label);
        let at = Choice::ALL.iter().position(|v| *v == choice).unwrap_or_default();
        Property { id: "settings-who", tip, ..Property::default() }.form(ui, |w, _| {
            let link = Button::new("settings-connections", "Connections", "Opens Connections in the Assistant pane").beside_field();
            let reserved = link.natural(ui);
            let lead = if standing.ready() { size::ICON + space::word() } else { 0.0 };
            let status_width = (ui.calc_text_size(status)[0].ceil() + lead + space::edge()).min(w);
            let provider = size::SETTINGS_PROVIDER.min(w);
            let mut draw = |n, cell: Area| match n {
                0 => {
                    if let Some(next) = Combo::new("settings-provider", tip, choice.label(), cell.width()).choose(ui, &labels, at)
                        && let Err(why) = cx.app.pick_default_assistant(Choice::ALL[next])
                    {
                        cx.app.error(why);
                    }
                }
                1 => {
                    let status = field::Shown {
                        ink: t::TEXT,
                        lead,
                        ..field::Shown::new("settings-standing", Tip::new(status, "Reported by the program itself"), status, status_width.min(cell.width()))
                    };
                    status.show(ui);
                    if standing.ready() {
                        let (at, _) = cell.stick(Stick::Left, [size::ICON; 2]).corners();
                        crate::ui::kit::icon::draw_at(ui, Level::Done.icon(), at, size::ICON, 1.0);
                    }
                }
                _ => if link.width(cell.width()).show(ui) {
                    (cx.app.frame.assistant.out, cx.app.frame.assistant.front) = (true, true);
                    cx.app.assistant.connect = true;
                },
            };
            if provider + status_width + reserved + 2.0 * space::word() <= w {
                let cells = [Len::Is(provider), Len::REST, Len::Is(reserved)];
                layout::across(ui, [w, size::field()], &cells, space::word(), draw);
            } else {
                let sizes = [provider, status_width, reserved.min(w)].map(|width| [width, size::field()]);
                layout::flow(ui, w, [space::word(), space::GROUP], &sizes, &mut draw);
            }
        });
        super::in_a_copy(ui, cx.app);
        let tip = Tip::new("May touch", "Where the assistant can make changes");
        use crate::app::assistants::WorksIn;
        let choices = ["Only the open draft", "A copy of the level, sent to Review"];
        let at = usize::from(cx.app.assistants.works_in() == WorksIn::Copy);
        let locked = if cx.app.agent_edits.open().is_some() {
            Some("Requested edit only")
        } else if cx.app.loaded_map().is_none() {
            Some("Open a level to work in a copy")
        } else {
            None
        };
        Property { id: "settings-scope", tip, ..Property::default() }.form(ui, |w, _| {
            let scope = Combo::new("settings-scope-value", tip, locked.unwrap_or(choices[at]), w)
                .icon(Icon::Lock).off(locked);
            if let Some(next) = scope.choose(ui, &choices, at)
                && let Err(why) = cx.app.assistants.set_works_in(if next == 1 { WorksIn::Copy } else { WorksIn::Live })
            {
                cx.app.error(format!("The setting was not kept: {why}"));
            }
        });
    }

    fn skills(&mut self, cx: &mut Cx<'_, '_>, builtins: bool) {
        let ui = cx.ui;
        let settings = cx.app.assistant.settings();
        let package = cx.app.assistant_package();
        entries(ui, "settings-skill-list", None, |table| {
            for own in OWN.iter().filter(|_| builtins) {
                let id = format!("settings-skill-{}", own.id);
                let tip = Tip::new(own.name, own.about).note("Comes with ick");
                let name_hit = entry(ui, table, &id, tip, "Comes with ick", None, None);
                let was = !settings.own_off.contains(own.id);
                let mut on = was;
                let choices = ["Off", "Everywhere"];
                let (_, open, anchor) = entry_tools(ui, &id, name_hit, None, |width| {
                    let key = format!("{id}-scope");
                    let choice = Tip::new("Where it is on", "Use this built-in skill in your conversations");
                    if let Some(i) = Combo::new(&key, choice, choices[usize::from(was)], width).choose(ui, &choices, usize::from(was)) {
                        on = i == 1;
                    }
                });
                if let Some(_popup) = menu::context_at(ui, &id, anchor, open) {
                    menu::group(ui, "Comes with ick");
                    let words = Tip { name: "Use this skill", ..tip };
                    if menu::MenuRow::new(&format!("{id}-turn"), "Use this skill").does(own.about).check(on).show(ui) {
                        on = !on;
                    }
                    crate::ui::kit::button::check(ui, &format!("{id}-on"), &words, &mut on, false, None);
                }
                if on != was {
                    cx.app.assistant_turn_own(own.id, on);
                }
            }
            for Skill { name, about, from, on } in &settings.skills {
                let id = format!("settings-skill-{name}");
                let source = if from.contains("://") { "Web link" } else { "Local folder" };
                let label = display_name(name);
                let tip = Tip::new(&label, about).note(from);
                match added(ui, table, &id, tip, source, &places(on, package.as_deref()), None, None) {
                    Some(Asked::Turn(to)) => cx.app.assistant_turn_skill(name, to),
                    Some(Asked::Remove) => {
                        if let Err(why) = cx.app.assistant_remove_skill(name) {
                            cx.app.error(why);
                        }
                    }
                    Some(Asked::Test) | None => {}
                }
            }
        });
        if self.link.is_none() && cx.app.assistant.extras.offer.is_some() {
            let resume = layout::column(ui, |column| {
                column.inset(super::field_inset(column.width()), |body| {
                    body.put(|_| Button::new("settings-skill-resume", "Review skills", "Returns to the skill lookup").show(ui))
                })
            });
            if resume {
                self.begin_skill();
            }
        }
    }

    fn begin_skill(&mut self) {
        (self.link, self.added, self.wrong) = (Some(String::new()), Vec::new(), String::new());
    }

    fn servers(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let settings = cx.app.assistant.settings();
        if settings.servers.is_empty() {
            layout::column(ui, |column| {
                column.inset(super::field_inset(column.width()), |body| {
                    body.put(|w| words::paragraph(ui, "Add a server to give the assistant tools from a program or site.", t::DIM, w));
                });
            });
            return;
        }
        let package = cx.app.assistant_package();
        entries(ui, "settings-server-list", Some(test_button("", false, "")), |table| {
            for server in &settings.servers {
                let id = format!("settings-server-{}", server.name);
                let result = cx.app.assistant.extras.tests.get(&server.name);
                let busy = matches!(result, Some(Test::Asking(_)));
                let status = match result {
                    Some(Test::Asking(_)) => "Asking it".to_owned(),
                    Some(Test::Went(Err(why))) => format!("The test failed. Check this server and try again.\n{why}"),
                    _ if server.tools.is_empty() => "Not tested yet".to_owned(),
                    _ => {
                        let names: Vec<_> = server.tools.iter().map(|tool| tool.name.clone()).collect();
                        format!("Brings {}: {}", names.len(), some(&names))
                    }
                };
                let line = server.line();
                let (source, about) = if matches!(server.runs, Runs::Link { .. }) {
                    ("Web server", "A server on the web")
                } else {
                    ("Local server", "A program on this computer")
                };
                let label = display_name(&server.name);
                let tip = Tip::new(&label, about).note(&line);
                let test = format!("{id}-test");
                let detail = format!("Starts it, asks which tools it brings, and ends it.\n{status}");
                let went = match result {
                    Some(Test::Asking(_)) => Some((t::DIM, status.as_str())),
                    Some(Test::Went(Err(_))) => Some((t::ERROR, status.as_str())),
                    Some(Test::Went(Ok(_))) => Some((t::LABEL, status.as_str())),
                    None => None,
                };
                let asked = added(ui, table, &id, tip, source, &places(&server.on, package.as_deref()), Some(test_button(&test, busy, &detail)), went);
                match asked {
                    Some(Asked::Turn(to)) => cx.app.assistant_turn_server(&server.name, to),
                    Some(Asked::Remove) => {
                        if let Err(why) = cx.app.assistant_remove_server(&server.name) {
                            cx.app.error(why);
                        }
                    }
                    Some(Asked::Test) => cx.app.assistant_test_server(&server.name),
                    None => {}
                }
            }
        });
    }

    fn skill_dialog(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.link.is_none() {
            return;
        }
        let mut want = true;
        let lead = if cx.app.assistant.extras.offer.is_some() {
            "Review what the assistant can read and run before adding a skill."
        } else {
            "Paste a link to a SKILL.md, a repository or a folder in it."
        };
        Dialog::new(ADD_SKILL).lead(lead).show(ui, &mut want, |d| {
            if cx.app.assistant.extras.offer.is_none() {
                return self.ask_link(cx, d);
            }
            self.offered(cx, d)
        });
        if !want {
            self.link = None;
            if cx.app.assistant.extras.offer.as_ref().is_some_and(|o| o.found.is_some()) {
                cx.app.assistant.extras.offer = None;
            }
            self.wrong.clear();
        }
    }

    /// Whether the dialog is done with.
    fn ask_link(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>) -> bool {
        let link = self.link.get_or_insert_default();
        d.body(|| {
            let tip = Tip::new("Link", "Where the skill is on the web. ick shows you what is there first");
            d.input("Link", "settings-link", tip, "https://", link, None);
        });
        let off = link.trim().is_empty().then_some("Type or paste a link first");
        match d.action("settings-link-look", "Look", false, off) {
            Some(true) => {
                cx.app.assistant_look_at(link);
                false
            }
            foot => foot.is_some(),
        }
    }

    fn offered(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>) -> bool {
        let ui = cx.ui;
        let Some(offer) = &cx.app.assistant.extras.offer else { return true };
        if offer.found.is_none() {
            d.body(|| {
                words::paragraph(ui, &format!("Looking for skills in {}", offer.from), t::TEXT, d.width());
                d.progress(None, "Review skills in Settings to see the result.");
            });
            crate::perf::keep_drawing("assistant-skill");
            return d.background(None).is_some();
        }
        let (missed, add) = d.body_named("##settings-offered", || {
            let w = d.width();
            words::paragraph(ui, &format!("From {}", offer.from), t::DIM, w);
            let found: Vec<Found> = match &offer.found {
                None => Vec::new(),
                Some(Err(why)) => {
                    feedback::explain(ui, Level::Error, why, w);
                    Vec::new()
                }
                Some(Ok(found)) => found.clone(),
            };
            let missed = matches!(&offer.found, Some(Err(_)));
            if !found.is_empty() {
                let about = "The assistant reads a skill and does as it says. Add only what you trust. What it wants to run is still asked about.";
                words::paragraph(ui, about, t::TEXT, w);
            }
            if !self.wrong.is_empty() {
                feedback::explain(ui, Level::Error, &self.wrong, w);
            }
            let mut add = None;
            let had = cx.app.assistant.settings().skills;
            for (n, one) in found.iter().enumerate() {
                let again = had.iter().any(|s| s.name == one.name);
                if self.card(ui, n, one, again, w) {
                    add = Some(n);
                }
            }
            (missed, add.map(|n| (n, found[n].name.clone())))
        });
        if let Some((n, name)) = add {
            match cx.app.assistant_add_skill(n) {
                Ok(()) => {
                    self.added.push(name);
                    self.wrong.clear();
                }
                Err(why) => self.wrong = why,
            }
        }
        let back = Button::new("settings-offered-back", "Another link", "Goes back to the link").tone(Tone::Primary);
        let done = Button::new("settings-offered-done", "Close", "Closes it without adding any more skills");
        if missed {
            match d.buttons(&[(Foot::Does, back), (Foot::Leaves, done)]) {
                Some(Foot::Does) => { cx.app.assistant.extras.offer = None; false }
                hit => hit.is_some(),
            }
        } else {
            d.buttons(&[(Foot::Does, done)]).is_some()
        }
    }

    /// One skill that can be added. Whether it is.
    fn card(&self, ui: &Ui, n: usize, one: &Found, again: bool, w: f32) -> bool {
        let mut add = false;
        let runs = !one.runs.is_empty();
        talk::card(ui, w, if runs { t::WARN } else { t::LINE }, |w| {
            words::paragraph(ui, &one.name, t::TEXT, w);
            words::paragraph(ui, &one.about, t::DIM, w);
            words::paragraph(ui, &format!("{} files: {}", one.files.len(), some(&one.files)), t::DIM, w);
            if runs {
                feedback::explain(ui, Level::Warning, &format!("It has scripts and programs the assistant can want to run: {}", some(&one.runs)), w);
            } else {
                feedback::explain(ui, Level::Info, "It has no scripts. It can still tell the assistant to run commands", w);
            }
            if !one.uses.is_empty() {
                words::paragraph(ui, &format!("It says it uses: {}", one.uses), t::DIM, w);
            }
            if !one.left.is_empty() {
                words::paragraph(ui, &format!("Left out, for they lead out of its folder: {}", some(&one.left)), t::DIM, w);
            }
            let done = self.added.contains(&one.name).then_some("It is added");
            let (words, does) = match again {
                true => ("Replace yours", "Puts it in place of the skill of this name you have"),
                false => ("Add", "Copies it into ick and turns it on everywhere"),
            };
            add = Button::new(&format!("settings-offered-{n}"), words, does).tone(if again { Tone::Danger } else { Tone::Primary }).off(done).show(ui);
        });
        add
    }

    fn server_dialog(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(draft) = &mut self.server else { return };
        let wrong = &mut self.wrong;
        let mut want = true;
        Dialog::new(ADD_SERVER).lead("Connect the assistant to a tool server.").show(ui, &mut want, |d| {
            let made = d.body(|| {
                let w = d.width();
                let tip = Tip::new("Name", "Use small letters, numbers and dashes");
                let name_error = Server::checked_name(&draft.name).err().filter(|_| !draft.name.trim().is_empty());
                if d.input("Name", "settings-server-name", tip, "Name", &mut draft.name, name_error.as_deref()) {
                    wrong.clear();
                }
                let tip = Tip::new("Command or link", "Enter the command or web address without API keys. Add keys separately below");
                let line_error = Server::of(&draft.name, &draft.line).err().filter(|_| {
                    !draft.line.trim().is_empty() && Server::checked_name(&draft.name).is_ok()
                });
                if d.input("Command or link", "settings-server-line", tip, "npx -y some-server, or https://", &mut draft.line, line_error.as_deref()) {
                    wrong.clear();
                }
                keys(ui, draft, d);
                let made = Server::of(&draft.name, &draft.line);
                match &made {
                    Ok(server) => {
                        let says = match &server.runs {
                            Runs::Link { url } => format!("The assistant sends what a tool is given to {url}, with the keys above."),
                            Runs::Command { .. } => format!("This program runs on your computer, and can do what you can, each time a conversation begins:\n{}", server.line()),
                        };
                        feedback::explain(ui, Level::Warning, &says, w);
                    }
                    Err(_) => {}
                }
                if !wrong.is_empty() {
                    feedback::explain(ui, Level::Error, wrong, w);
                }
                Some(made)
            });
            let Some(made) = made else { return false };
            let off = made.as_ref().err().map(String::as_str);
            match d.action("settings-server", "Add it", false, off) {
                Some(true) => {
                    let Ok(server) = made else { return false };
                    let name = server.name.clone();
                    let keys = draft.keys.iter().filter(|(k, v)| !k.is_empty() || !v.is_empty()).map(|(k, v)| (k.trim().to_owned(), v.clone())).collect();
                    match cx.app.assistant_add_server(server, keys) {
                        Ok(()) => {
                            wrong.clear();
                            cx.app.assistant_test_server(&name);
                            true
                        }
                        Err(why) => {
                            *wrong = why;
                            false
                        }
                    }
                }
                foot => foot.is_some(),
            }
        });
        if !want {
            self.server = None;
            self.wrong.clear();
        }
    }
}

/// The keys of a server that is being added, and one more.
fn keys(ui: &Ui, draft: &mut Draft, d: &Body<'_>) {
    let link = draft.line.contains("://");
    let off = host_shell::can(host_shell::Offer::Vault).err();
    let mut gone = None;
    for (n, (name, value)) in draft.keys.iter_mut().enumerate() {
        let tip = match link {
            true => Tip::new("Header", "The header the key goes in, often Authorization"),
            false => Tip::new("Variable", "The variable the program reads the key from"),
        };
        d.form(tip.name, |room| {
            let side = size::dialog_control();
            layout::across(ui, [room, side], &[Len::REST, Len::Is(side)], space::icon(), |i, cell| {
                if i == 0 {
                    TextField::new(&format!("settings-key-{n}"), tip, if link { "Authorization" } else { "NAME" }, cell.width())
                        .off(off).show(ui, name);
                } else if Tool::new(&format!("settings-key-{n}-out"), Icon::Close, "Leave it out", "Takes this key off the list")
                    .side(cell.width().min(cell.height())).show(ui)
                {
                    gone = Some(n);
                }
            });
        });
        let tip = Tip::new("Key", "It goes in the Keychain and nowhere else");
        let id = format!("settings-key-{n}-value");
        let field = TextField::new(&id, tip, if link { "Bearer and the key" } else { "The key" }, d.width());
        d.input_field("Key", field.secret().off(off), value, None);
    }
    if let Some(n) = gone {
        draft.keys.remove(n);
    }
    let words = if draft.keys.is_empty() { "It needs a key" } else { "Another key" };
    if d.form("", |_| Button::new("settings-key-more", words, "For a server that wants a key of yours").tone(Tone::Link).off(off).show(ui)) {
        draft.keys.push(Default::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::assistant::extras::folder;
    use crate::assistant::tests::Bench;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Press, Step};

    fn frames(h: &mut Headless, app: &mut App) {
        (0..4).for_each(|_| h.frame(app, 1.0 / 60.0).unwrap());
    }

    fn click(h: &mut Headless, app: &mut App, id: &str) {
        let id = format!("##{id}");
        let met = h.account(app, &id);
        if let Err(why) = h.step(app, &Step::Click(id, Press::Left)) {
            panic!("{why:#}\n{met}");
        }
        frames(h, app);
    }

    fn shot(h: &mut Headless, app: &mut App, name: &str) {
        let dir = std::env::temp_dir().join("studio-assistant-shots");
        std::fs::create_dir_all(&dir).unwrap();
        h.screenshot(app, 6, &dir.join(format!("settings-{name}.png"))).unwrap();
    }

    #[test]
    fn finding_a_picture_setting_edits_the_proposal_without_starting_a_job() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Bench::new();
        let app = &mut b.app;
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        app.open_page("settings").unwrap();
        frames(&mut h, app);
        click(&mut h, app, "settings-find");
        h.step(app, &Step::Type("sharpen".into())).unwrap();
        frames(&mut h, app);
        assert!(h.scene.find("##settings-section-skills").is_err());
        click(&mut h, app, "settings-section-larger");
        click(&mut h, app, "large-size-1");
        assert_eq!(app.upscale.settings.scale, 4);
        click(&mut h, app, "large-Normal");
        assert!(app.upscale.settings.kinds.contains(&texture_upscale::Kind::Normal));
        assert!(h.scene.find("##check-large").is_ok());
        assert!(h.scene.find("##make-large").is_err());
        assert!(!app.upscale.job().busy);
    }

    #[test]
    fn added_names_read_as_words_without_changing_their_keys() {
        assert_eq!(display_name("making-a-level"), "Making a level");
        assert_eq!(display_name("build_log"), "Build log");
        assert_eq!(display_name("My HUD"), "My HUD");
    }

    #[test]
    fn the_places_are_named_for_the_package_that_is_open() {
        let named = |on: &On, package: Option<&str>| {
            let (all, at) = places(on, package);
            (all.len(), all[at].0.clone())
        };
        assert_eq!(named(&On::Everywhere, None), (2, "Everywhere".to_owned()));
        assert_eq!(named(&On::Packages(["a".to_owned()].into()), Some("a")), (3, "This package".to_owned()));
        assert_eq!(named(&On::Packages(["a".to_owned()].into()), Some("b")), (3, "Off here, on with another package".to_owned()));
        assert_eq!(some(&(0..14).map(|n| n.to_string()).collect::<Vec<_>>()), "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 and 2 more");
    }

    #[test]
    fn a_skill_is_shown_whole_before_it_is_added() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let from = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("SKILL.md"), "---\nname: rocks\ndescription: Places rocks along a cliff.\n---\n").unwrap();
        std::fs::write(from.path().join("place.sh"), "#!/bin/sh\n").unwrap();
        let mut b = Bench::new();
        let app = &mut b.app;
        let mut h = Headless::new([1280.0, 1300.0], 1.0).unwrap();
        app.open_page("settings").unwrap();
        frames(&mut h, app);
        let provider = h.scene.find("##settings-provider").unwrap().0;
        let first = h.scene.find("##settings-skill-h2-studio-agent-name").unwrap().0;
        let second = h.scene.find("##settings-skill-h2-blockout-name").unwrap().0;
        let scope = h.scene.find("##settings-skill-h2-studio-agent-scope").unwrap().0;
        assert_eq!(first[0] - provider[0], space::edge());
        assert_eq!(second[1] - first[1], size::PANE_TOOLS);
        assert_eq!(scope[2] - scope[0], size::LEVEL_CARD);
        shot(&mut h, app, "0-assistant");
        click(&mut h, app, "settings-skill-h2-rules-more");
        click(&mut h, app, "settings-skill-h2-rules-on");
        assert!(app.assistant.settings().own_off.contains("h2-rules"));
        // The first press beside an open menu only closes it.
        click(&mut h, app, "settings-skill-add");
        click(&mut h, app, "settings-skill-add");
        h.step(app, &Step::Click("###menu-settings-skill-link".into(), Press::Left)).unwrap();
        frames(&mut h, app);
        assert!(h.scene.find("##settings-link").is_ok());
        // The dialog shows what a folder has as it does what a link has.
        app.assistant_look_at(&from.path().display().to_string());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.assistant.extras.offer.as_ref().is_some_and(|o| o.found.is_none()) {
            assert!(std::time::Instant::now() < until);
            app.poll_assistant();
        }
        frames(&mut h, app);
        shot(&mut h, app, "1-skill-offered");
        assert!(app.assistant.settings().skills.is_empty());
        click(&mut h, app, "settings-offered-0");
        assert_eq!(app.assistant.settings().skills[0].name, "rocks");
        assert!(folder(&app.data_root()).join("rocks/place.sh").is_file());
        click(&mut h, app, "settings-offered-done");
        shot(&mut h, app, "2-skill-added");
        click(&mut h, app, "settings-skill-rocks-more");
        click(&mut h, app, "settings-skill-rocks-remove");
        assert!(app.assistant.settings().skills.is_empty());
    }

    #[test]
    fn a_server_shows_its_command_and_is_tested_when_it_is_added() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Bench::new();
        let app = &mut b.app;
        let mut h = Headless::new([1280.0, 1300.0], 1.0).unwrap();
        app.open_page("settings").unwrap();
        frames(&mut h, app);
        // What the page reads in the background moves the button as it
        // arrives, on a slow machine between the aim and the press.
        for _ in 0..5 {
            click(&mut h, app, "settings-server-add");
            if h.scene.find("##settings-server-line").is_ok() {
                break;
            }
        }
        h.step(app, &Step::Type("notes".into())).unwrap();
        frames(&mut h, app);
        click(&mut h, app, "settings-server-line");
        h.step(app, &Step::Type("npx -y notes".into())).unwrap();
        frames(&mut h, app);
        shot(&mut h, app, "3-server");
        click(&mut h, app, "settings-server-ok");
        assert_eq!(app.assistant.settings().servers[0].line(), "npx -y notes");
        assert!(app.assistant.extras.tests.contains_key("notes"));
        shot(&mut h, app, "4-server-added");
    }
}
