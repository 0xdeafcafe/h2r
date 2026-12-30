//! How much of each connected agent's plan is used
//! (docs/apps/studio/assistant.md, "Usage"): the line under the assistant's
//! box with every limit behind it, the accounts in Settings, and the line
//! over a Make button.

use dear_imgui_rs::Ui;

use crate::app::{App, dates};
use crate::assistant::connect::{SIGNED_IN, Standing};
use crate::assistant::conversation::{Choice, Way};
use crate::assistant::usage::{self, Level, Meter, State, Usage};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::touch;
use crate::ui::kit::{feedback, menu, talk, words};
use crate::ui::shell::Cx;

/// The line under the box, and the one over a Make button.
pub(super) const TALL: f32 = 28.0;
const SIDE: f32 = 3.0;
const BAR: f32 = 72.0;
/// The list of every limit.
const ALL: &str = "##assistant-limits";
const ALL_WIDE: f32 = 306.0;
const ALL_ROW: f32 = 22.0;
/// A limit in Settings.
const CARD_ROW: f32 = 24.0;
const CARD_GAP: f32 = 10.0;

struct Account {
    choice: Choice,
    standing: Standing,
    usage: Usage,
}

/// The accounts that are connected. Rush has none of its own: it picks one
/// for each conversation.
fn accounts(app: &mut App) -> Vec<Account> {
    let mut all = Vec::new();
    for choice in Choice::ALL.into_iter().filter(|c| c.way != Way::Rush) {
        let standing = app.assistant_standing(choice);
        if standing.ready() {
            all.push(Account { choice, standing, usage: app.assistant_usage(choice) });
        }
    }
    all
}

impl Account {
    fn has_plan(&self) -> bool {
        self.standing == Standing::Ready(SIGNED_IN)
    }

    fn stands(&self) -> &'static str {
        if self.has_plan() && self.choice.way == Way::Codex { "Codex, signed in" } else { self.standing.words() }
    }

    /// What there is to say beside the limits, or in their place.
    fn says(&self) -> Option<&str> {
        match &self.usage.state {
            State::Not(why) => Some(why),
            State::Looking if self.usage.meters.is_empty() => Some("Asking how much is used"),
            _ => None,
        }
    }
}

fn bar(cell: Area, meter: &Meter) {
    let colour = match meter.level {
        Level::Fine => t::ACCENT,
        Level::High => t::WARN,
        Level::Full => t::ERROR,
    };
    feedback::meter(cell, meter.percent / 100.0, colour);
}

fn ink(meter: &Meter) -> [f32; 4] {
    match meter.level {
        Level::Fine => t::LABEL,
        Level::High => t::WARN,
        Level::Full => t::ERROR,
    }
}

fn wide(ui: &Ui, words: &str) -> f32 {
    ui.calc_text_size(words)[0].ceil()
}

/// `words` against the right of `cell`.
fn right(ui: &Ui, words: &str, ink: [f32; 4], cell: Area) {
    talk::one_line(ui, words, ink, cell.stick(Stick::Right, [wide(ui, words), cell.height()]));
}

fn bold(ui: &Ui, words: &str, cell: Area) {
    let _bold = words::push_bold(ui);
    talk::one_line(ui, words, t::TEXT, cell);
}

/// The other agent, for when the plan of `choice` is used up.
fn other(choice: Choice) -> Option<Choice> {
    match choice.way {
        Way::Claude => Some(Choice::ALL[1]),
        Way::Codex => Some(Choice::ALL[0]),
        Way::Rush | Way::Ollama => None,
    }
}

/// The line under the assistant's box: the limit that matters of the plan
/// that answers, and what this chat came to. Pressed, it lists every limit.
/// The agent to go on with instead, when that was pressed.
pub(super) fn under_box(cx: &mut Cx<'_, '_>, choice: Choice, cost: &str, working: bool, width: f32) -> Option<Choice> {
    let ui = cx.ui;
    let usage = cx.app.assistant_usage(choice);
    let to = usage.used_up().and_then(|_| other(choice)).filter(|to| cx.app.assistant_standing(*to).ready());
    let instead = to.map(|to| format!("Use {}", to.label()));
    let button = instead.as_deref().map(|words| {
        Button::new("assistant-use-other", words, "Goes on with the other agent, which is told what was said")
            .tone(Tone::Link)
            .off(working.then_some("It is still working: stop it first"))
    });
    let end = button.map_or_else(|| wide(ui, cost) + 2.0 * SIDE, |b| b.natural(ui)).min(width * 0.6);
    let mut pressed = false;
    layout::across(ui, [width, TALL.max(size::button())], &[Len::REST, Len::Is(end)], space::WORD, |n, cell| match (n, button) {
        (0, _) => limits(cx, choice, &usage, cell),
        (_, Some(button)) => {
            let place = cell.stick(Stick::Right, [cell.width(), size::button()]);
            pressed = place.draw(ui, |at| button.width(at.width()).show(ui)) == Some(true);
        }
        (_, None) => right(ui, cost, t::DIM, cell.pad(Pad::sides(SIDE, 0.0))),
    });
    to.filter(|_| pressed)
}

/// The limit that matters, over the list of them all.
fn limits(cx: &mut Cx<'_, '_>, choice: Choice, usage: &Usage, cell: Area) {
    let ui = cx.ui;
    let tip = Tip::new("Usage", "Shows every limit of each agent you connected");
    let on = touch(ui, "##assistant-usage", cell.size(), &tip);
    if on.clicked {
        menu::open_below(ui, ALL, false);
    }
    let inside = cell.pad(Pad::sides(SIDE, 0.0));
    match usage.lead() {
        Some(lead) => {
            let full = usage.used_up().is_some();
            let said = if full { lead.used_up() } else { lead.words() };
            let parts = inside.columns(&[Len::Is(BAR), Len::Is(wide(ui, &said)), Len::REST], space::WORD);
            bar(parts[0], lead);
            talk::one_line(ui, &said, if on.hovered && !full { t::TEXT } else { ink(lead) }, parts[1]);
            if let Some(back) = lead.back().filter(|_| full) {
                talk::one_line(ui, &back, t::DIM, parts[2]);
            }
        }
        None => {
            let standing = cx.app.assistant_standing(choice);
            let said = match &usage.state {
                State::Looking => "Asking how much is used",
                State::Not(_) if choice.way == Way::Rush => "Rush picks the account",
                State::Not(_) if standing == Standing::Ready(SIGNED_IN) => "It did not say how much is used",
                _ => standing.words(),
            };
            talk::one_line(ui, said, if on.hovered { t::TEXT } else { t::DIM }, inside);
        }
    }
    on.ring(ui, &crate::theme::paint(), false);
    if let Some(_list) = menu::form_popup(ui, ALL) {
        every(ui, &accounts(cx.app));
    }
}

/// Every limit of every account, in the list over the line.
fn every(ui: &Ui, all: &[Account]) {
    layout::column_wide(ui, ALL_WIDE, |column| {
        // The list is as wide as this whatever is in it.
        column.put(|width| ui.dummy([width, 0.0]));
        if all.is_empty() {
            column.put(|width| words::paragraph(ui, "No agent is connected yet. Connections has them all.", t::DIM, width));
        }
        for (n, account) in all.iter().enumerate() {
            if n > 0 {
                column.space(space::ICON);
            }
            column.band(ALL_ROW, |row| {
                bold(ui, usage::account(account.choice), row);
                right(ui, account.stands(), t::DIM, row);
            });
            for meter in &account.usage.meters {
                column.band(ALL_ROW, |row| {
                    let parts = row.columns(&[Len::Is(104.0), Len::REST, Len::Is(40.0)], space::WORD);
                    talk::one_line(ui, &meter.name(), t::TEXT, parts[0]);
                    bar(parts[1], meter);
                    right(ui, &meter.share(), if meter.level == Level::Fine { t::TEXT } else { ink(meter) }, parts[2]);
                });
            }
            if let Some(says) = account.says() {
                column.put(|width| words::paragraph(ui, says, t::DIM, width));
            }
            let week = account.usage.meters.iter().find(|m| m.is_week()).or(account.usage.lead());
            if let Some(again) = week.and_then(Meter::starts_again) {
                column.put(|width| words::paragraph(ui, &again, t::DIM, width));
            }
        }
    });
}

/// A card for each account in Settings. Nothing where none is connected.
pub(super) fn cards(cx: &mut Cx<'_, '_>, column: &mut Column<'_>) {
    let ui = cx.ui;
    let all = accounts(cx.app);
    if all.is_empty() {
        return;
    }
    column.gap(space::WORD);
    column.put(|width| words::paragraph(ui, "Each account you connected, with every limit it has.", t::DIM, width));
    for account in &all {
        if column.put(|width| card(ui, account, width)) {
            cx.app.assistant_usage_again(account.choice);
        }
    }
}

/// Whether it is to be asked again.
fn card(ui: &Ui, account: &Account, width: f32) -> bool {
    let mut again = false;
    talk::card(ui, width, t::LINE, |width| {
        layout::column_wide(ui, width, |column| {
            column.band(CARD_ROW.max(size::button()), |row| again = head(ui, account, row));
            for meter in &account.usage.meters {
                column.band(CARD_ROW, |row| {
                    let parts = row.columns(&[Len::Is(120.0), Len::REST, Len::Is(84.0), Len::Is(150.0)], CARD_GAP);
                    talk::one_line(ui, &meter.name(), t::TEXT, parts[0]);
                    bar(parts[1], meter);
                    let used = format!("{} used", meter.share());
                    right(ui, &used, if meter.level == Level::Fine { t::TEXT } else { ink(meter) }, parts[2]);
                    talk::one_line(ui, &meter.back().unwrap_or_default(), t::DIM, parts[3]);
                });
            }
            if let Some(says) = account.says() {
                column.put(|width| words::paragraph(ui, says, t::DIM, width));
            }
        });
    });
    again
}

/// Whose account it is and how it stands, and when it was asked last.
fn head(ui: &Ui, account: &Account, row: Area) -> bool {
    let name = usage::account(account.choice);
    let name_wide = {
        let _bold = words::push_bold(ui);
        wide(ui, name)
    };
    let looked = match (&account.usage.state, account.usage.at) {
        _ if !account.has_plan() => String::new(),
        (State::Looking, _) => "Looking".to_owned(),
        (_, Some(at)) => format!("Looked {}", dates::ago(dates::now(), at)),
        (_, None) => String::new(),
    };
    let id = format!("settings-usage-{}", account.choice.id());
    let look = Button::new(&id, "Look again", "Asks the agent again how much is used").tone(Tone::Link);
    let look_wide = if account.has_plan() { look.natural(ui) } else { 0.0 };
    let parts = row.columns(&[Len::Is(name_wide), Len::REST, Len::Is(wide(ui, &looked)), Len::Is(look_wide)], space::WORD);
    bold(ui, name, parts[0]);
    talk::one_line(ui, account.stands(), t::DIM, parts[1]);
    talk::one_line(ui, &looked, t::DIM, parts[2]);
    let place = parts[3].stick(Stick::Right, [look_wide, size::button()]);
    place.draw(ui, |at| look.width(at.width()).show(ui)) == Some(true)
}

/// What a press of Make comes to and what it comes out of, for `pictures` of
/// `maker` (`ImageSource::name`), at `each` US dollars where there is a price.
pub(super) fn of_make(cx: &mut Cx<'_, '_>, maker: &str, pictures: usize, each: Option<f64>, width: f32) {
    let ui = cx.ui;
    let choice = Choice::of(maker);
    let usage = choice.map(|choice| cx.app.assistant_usage(choice)).unwrap_or_default();
    let lead = usage.lead();
    let from = match (choice, lead) {
        (Some(choice), Some(lead)) => format!("{}: {}", choice.label(), lead.words()),
        (Some(choice), None) => choice.label().to_owned(),
        (None, _) if maker == "openai" => "On your OpenAI key".to_owned(),
        (None, _) => String::new(),
    };
    let mut comes_to = if pictures == 1 { "1 picture".to_owned() } else { format!("{pictures} pictures") };
    if let Some(each) = each.filter(|usd| *usd > 0.0) {
        comes_to += &format!(", about US${:.2}", each * pictures as f64);
    }
    let end = wide(ui, &comes_to);
    // The words matter more than the bar where there is little room.
    let bars = lead.filter(|_| BAR + wide(ui, &from) + end + 2.0 * space::WORD <= width);
    let cells = [Len::Is(BAR), Len::REST, Len::Is(end)];
    let skipped = usize::from(bars.is_none());
    layout::across(ui, [width, TALL], &cells[skipped..], space::WORD, |n, cell| match (n + skipped, bars) {
        (0, Some(lead)) => bar(cell, lead),
        (1, _) => talk::one_line(ui, &from, lead.map_or(t::LABEL, ink), cell),
        _ => talk::one_line(ui, &comes_to, t::DIM, cell),
    });
}
