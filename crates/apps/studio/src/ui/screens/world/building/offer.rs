//! Buildings to pick from, under the picture: what to make at the left, and
//! the cards of the last offer.

use building_kit::Style;

use super::{picture, told};
use crate::app::building::{Ask, COUNT, FIRST, Like};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{CARD, Card};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size as sizes, space};
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::screens::world::metres::{METRES, size};
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;

/// How wide what to make is, beside the cards.
const ASK_W: f32 = sizes::RIGHT.0;

#[derive(Default)]
pub(super) struct Offer {
    /// The style picked here; before one is, the last one used.
    style: Option<String>,
    /// How long and how high, in metres.
    long: Option<f32>,
    high: Option<f32>,
    /// In the shape of the one in hand, to take its place.
    shape: bool,
    /// The card pressed last.
    picked: Option<u32>,
}

impl Offer {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, styles: &Result<Vec<Style>, String>) {
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let styles = match styles {
            Ok(styles) if !styles.is_empty() => styles,
            other => {
                let why = other.as_ref().err().map(String::as_str).unwrap_or("Choose a Halo 2 disc with levels to build from");
                let act = Some(("Open disc or map", "Opens the level picker"));
                if feedback::empty(ui, "building-no-disc", Icon::Disc, "No building styles found", why, act, cx.room) {
                    crate::ui::states::press_fix(crate::app::panel_state::Fix::OpenSource);
                }
                return;
            }
        };
        let mut dock = Dock::new(ui, area);
        if area.width() < 2.0 * ASK_W {
            area.scroll(ui, "##building-offer", |column| {
                column.put(|_| self.ask(cx, styles));
                column.put(|width| self.cards(cx, width));
            });
            return;
        }
        dock.left(Len::Is(ASK_W), |ask| ask.scroll(ui, "##building-ask", |column| column.put(|_| self.ask(cx, styles))));
        dock.fill(|cards| cards.scroll(ui, "##building-cards", |column| column.put(|width| self.cards(cx, width))));
    }

    fn style<'a>(&self, cx: &Cx<'_, '_>, styles: &'a [Style]) -> Option<(usize, &'a Style)> {
        let key = self.style.as_deref().or(cx.app.building.style()).unwrap_or(FIRST);
        let at = styles.iter().position(|s| s.key == key).unwrap_or(0);
        Some((at, styles.get(at)?))
    }

    fn is_shaped(&self, cx: &Cx<'_, '_>) -> bool {
        self.shape && cx.app.building.hand().is_some()
    }

    /// Makes buildings of the style picked, others than the last ones.
    fn make(&self, cx: &mut Cx<'_, '_>, styles: &[Style]) {
        let Some((_, style)) = self.style(cx, styles) else { return };
        let last = cx.app.building.offer();
        let seed = if last.tried == 0 { 0 } else { last.seed.wrapping_add(1) };
        let mut ask = Ask { seed, count: COUNT, ..Ask::default() };
        if self.is_shaped(cx) {
            ask.like = Some(Like::Shape);
        } else {
            (ask.wish.long, ask.wish.high) = (self.long.map(|m| m / METRES), self.high.map(|m| m / METRES));
        }
        let done = cx.app.building_offer(Some(&style.key), ask);
        told(cx.app, done);
    }

    /// What to make, how far that is, and why it came to nothing.
    fn ask(&mut self, cx: &mut Cx<'_, '_>, styles: &[Style]) {
        let ui = cx.ui;
        let names: Vec<&str> = styles.iter().map(|s| s.name.as_str()).collect();
        if let Some((on, _)) = self.style(cx, styles) {
            let tip = Tip::new("Built like", "Choose the style for the next buildings");
            if let Some(n) = land::choice(ui, "building-style", tip, &names, on) {
                self.style = Some(styles[n].key.clone());
            }
        }
        if cx.app.building.hand().is_some() {
            let does = "Makes buildings as near as can be in shape to the one in hand. The one you press takes its place, under its name";
            land::tick(ui, "building-shaped-offer", "Shape", "Of the one in hand", does, &mut self.shape);
        }
        if !self.is_shaped(cx) {
            let tip = Tip::new("Length", "How long a building is, about");
            land::optional(ui, "building-long", tip, "Any", 40.0, &mut self.long, |n| n.ends([5.0, 150.0]).unit("m"));
            let tip = Tip::new("Height", "How high a building is, about");
            land::optional(ui, "building-high", tip, "Any", 15.0, &mut self.high, |n| n.ends([3.0, 80.0]).unit("m"));
        }

        #[cfg(not(feature = "native"))]
        super::cuts::show(cx);
        if let Some(at) = cx.app.building.progress() {
            let of = (at.of > 0).then(|| at.done as f32 / at.of as f32);
            let words = if at.of > 0 { format!("{}, {} of {}", at.doing, at.done, at.of) } else { at.doing };
            land::say(ui, Level::Info, &words);
            land::progress(ui, of);
            land::acts(ui, |_| {
                if Button::new("building-stop", "Stop", "Ends the work, and keeps the buildings there were").show(ui) {
                    cx.app.building_stop();
                }
            });
            return;
        }
        let off = cx.app.building.is_busy().then_some("The level is being built");
        let (words, tone) =
            if cx.app.building.offer().cards.is_empty() { ("Make buildings", Tone::Primary) } else { ("Make others", Tone::Plain) };
        let does = "Tries many buildings of the style and shows the best of them";
        // The first of a style are cut out of the disc, which is said first.
        #[cfg(not(feature = "native"))]
        let first = self.style(cx, styles).and_then(|(_, style)| Some((super::cuts::first(style), super::cuts::cost(cx, style)?)));
        #[cfg(not(feature = "native"))]
        let (words, does) = match &first {
            Some((words, cost)) => {
                land::say(ui, Level::Info, cost);
                (words.as_str(), cost.as_str())
            }
            None => (words, does),
        };
        land::acts(ui, |room| {
            if Button::new("building-make", words, does).tone(tone).width(room).off(off).show(ui) {
                self.make(cx, styles);
            }
        });
        let style = self.style(cx, styles).map(|(_, style)| style.key.clone());
        super::rooms::begin(cx, style.as_deref());
        let offer = cx.app.building.offer();
        let count = offer.cards.len();
        if count > 0 && count < offer.asked {
            land::say(ui, Level::Info, &format!("{count} of the {} asked for: the others were too alike", offer.asked));
        }
        if let Some(why) = cx.app.building.problem() {
            parts::lines(ui, Icon::Warning, t::TEXT, why);
        }
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        // One of the first is taken while the rest are tried.
        let busy = cx.app.building.is_busy() && !cx.app.building.is_offering();
        let count = cx.app.building.offer().cards.len();
        if count == 0 {
            return;
        }
        let mut pressed = None;
        layout::column_wide(ui, w, |column| column.inset(Pad::all(space::EDGE), |body| {
            body.put(|width| layout::flow(ui, width, [space::WORD; 2], &vec![CARD; count], |n, _| {
                let card = &cx.app.building.offer().cards[n];
                let (id, shown, judged) = (card.id, card.picture.clone(), &card.made.judged);
                let (name, note) = (size(judged.size), format!("{} triangles", crate::ui::kit::words::thousands(judged.faces)));
                let did: Vec<String> = card.made.steps.iter().map(|s| s.says()).collect();
                let does = if did.is_empty() { format!("{} as the game has it", card.base) } else { format!("Begun as {}. {}", card.base, did.join(". ")) };
                let picture = picture(cx, &format!("card-{n}"), shown.as_ref());
                let part = format!("building-card-{n}");
                let off = busy.then_some("Wait for the work that runs");
                let card = Card { id: &part, tip: Tip::new(&name, &does), note: &note, picture, icon: Icon::Building, selected: self.picked == Some(id), off };
                if card.show(ui).clicked {
                    pressed = Some(id);
                }
            }));
        }));
        if let Some(id) = pressed.filter(|_| !busy) {
            self.picked = Some(id);
            let done = cx.app.building_open_card(id);
            told(cx.app, done);
        }
    }
}
