//! An article or a card occupies the document reached through the chain.
//! Keep the Library beside it, and put the sources and links in a dock.

use crate::app::App;
use crate::app::graph::Address;
use crate::app::shell::Page;
use crate::app::shortcuts::Command;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::pane::window;
use crate::ui::kit::tips::Bound;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen};

pub(in crate::ui) struct Reader;

#[derive(Clone, Copy)]
enum Reading<'a> {
    Card(&'a str),
    Article(&'a str),
}

fn current(app: &App) -> Option<Reading<'_>> {
    let Address::Other { kind, rest } = &app.frame.chain.current()?.address else { return None };
    match kind.as_str() {
        "reference" => Some(Reading::Card(rest)),
        "article" => Some(Reading::Article(rest)),
        _ => None,
    }
}

/// Follow a link inside a document without losing the one it came from.
pub(super) fn follow(app: &mut App, kind: &str, rest: String) {
    app.hop_to(Address::Other { kind: kind.to_owned(), rest }, "primary");
}

impl Screen for Reader {
    fn id(&self) -> &'static str {
        "reading"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        page == app.front_page() && current(app).is_some()
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Left).then_some("library")
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let (name, icon) = match current(app) {
            Some(Reading::Article(_)) => ("Links and sources", Icon::Link),
            Some(Reading::Card(_)) => ("Card details", Icon::Info),
            None => return Vec::new(),
        };
        vec![Pane::new("details", name, icon, Place::Right)]
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        for forward in [false, true] {
            let (id, icon, name, key, why) = if forward {
                bar::next(ui);
                ("reading-forward", Icon::Forward, "Forward", Command::ChainForward, "There is no later page")
            } else {
                ("reading-back", Icon::Back, "Back", Command::ChainBack, "There is no earlier page")
            };
            let off = (!crate::ui::frame::can_step(cx.app, forward)).then_some(why);
            let tool = Tool::new(id, icon, name, "Walk through the pages you have opened").key(Bound::Shell(key)).off(off);
            if tool.show(ui) {
                crate::ui::frame::step(cx.app, forward);
            }
        }
        bar::gap(ui);
        bar::said(ui, match current(cx.app) {
            Some(Reading::Card(_)) => "Art bible / Reference card",
            Some(Reading::Article(_)) => "Art bible / Encyclopedia",
            None => "Art bible",
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        draw(cx, false);
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        draw(cx, true);
    }
}

fn draw(cx: &mut Cx<'_, '_>, details: bool) {
    let Some(reading) = current(cx.app) else { return };
    let (kind, key) = match reading {
        Reading::Article(slug) => ("article", slug.to_owned()),
        Reading::Card(id) => ("reference", id.to_owned()),
    };
    // Each page keeps both scroll positions when a link is followed.
    let id = format!("##read-{kind}-{key}-{details}");
    let ui = cx.ui;
    let fonts = cx.studio.fonts();
    window::inset(ui, &id, cx.room, || match (kind, details) {
        ("article", false) => cx.studio.article.draw(ui, cx.app, &fonts, &key),
        ("article", true) => cx.studio.article.details(ui, cx.app, &key),
        (_, false) => cx.studio.reference.draw(ui, cx.app, cx.gpu, &fonts, &key),
        (_, true) => cx.studio.reference.details(ui, cx.app, cx.gpu, &key),
    });
}
