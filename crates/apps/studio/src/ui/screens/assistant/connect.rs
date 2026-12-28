//! Who can answer (docs/apps/studio/assistant.md, "Connections"): each with
//! how it stands, what it cannot do, its sign-in or where it comes from, a
//! key of the owner's instead, and the model to ask for.

use std::collections::HashMap;

use crate::app::rush_session::Harness;
use crate::assistant::connect::{Standing, install_url, limits, program};
use crate::assistant::conversation::{Choice, Way};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{talk, words};
use crate::ui::shell::Cx;


#[derive(Default)]
pub(super) struct Connect {
    /// A key as it is typed, by program. It goes when it is saved.
    keys: HashMap<Harness, String>,
    /// A model's name as it is typed, by [`Choice::id`].
    models: HashMap<&'static str, String>,
    wrong: String,
}

impl Connect {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let width = room[0] - 2.0 * space::EDGE - 10.0;
        scroll(ui, "##assistant-connect", room, || {
            let [x, y] = ui.cursor_screen_pos();
            let x = x + space::EDGE;
            ui.set_cursor_screen_pos([x, y + space::WORD]);
            let about = "The assistant is a program of your own, on your own account. ick starts it, gives it the editor's tools, and shows what it says.";
            words::paragraph(ui, about, t::DIM, width);
            if !self.wrong.is_empty() {
                self.down(cx, x);
                feedback::explain(ui, Level::Error, &self.wrong, width);
            }
            for choice in Choice::ALL {
                self.down(cx, x);
                self.one(cx, choice, width);
            }
            self.down(cx, x);
            let mut on = cx.app.assistant.settings().on_ick;
            let tip = Tip::new("Work on ick itself", "It works in ick's own source folder instead of the package's. Leave it off to make maps");
            if button::toggle(ui, "assistant-on-ick", &tip, &mut on, false, None) {
                cx.app.assistant_settings(|s| s.on_ick = on);
            }
            self.down(cx, x);
            let does = "Opens the settings, where you add skills and tools of your own";
            if Button::new("assistant-extras", "Skills and tools", does).show(ui)
                && let Err(why) = cx.app.open_page("settings")
            {
                self.wrong = why;
            }
            let [_, y] = ui.cursor_screen_pos();
            end_at(ui, [x, y + space::WORD]);
        });
    }

    /// The page was left: a key half typed does not stay.
    pub(super) fn left(&mut self) {
        self.keys.clear();
        self.models.clear();
        self.wrong.clear();
    }

    fn down(&self, cx: &Cx<'_, '_>, x: f32) {
        let [_, y] = cx.ui.cursor_screen_pos();
        cx.ui.set_cursor_screen_pos([x, y + space::WORD]);
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, choice: Choice, width: f32) {
        let ui = cx.ui;
        let settings = cx.app.assistant.settings();
        let standing = cx.app.assistant_standing(choice);
        let used = settings.choice == choice;
        let id = choice.id();
        let of = |name: &str| format!("assistant-{id}-{name}");
        talk::card(ui, width, if used { t::ACCENT } else { t::LINE }, |w| {
            words::paragraph(ui, choice.label(), t::TEXT, w);
            let level = match standing {
                Standing::Ready(_) => Level::Done,
                Standing::Looking => Level::Info,
                Standing::Missing | Standing::SignedOut => Level::Warning,
            };
            feedback::message(ui, level, standing.words(), w);
            for limit in limits(choice) {
                words::paragraph(ui, limit, t::DIM, w);
            }
            bar::action_group_spaced(ui, space::icon(), |row| {
                let off = used.then_some("New conversations are with it already");
                if row.show(Button::new(&of("use"), "Use", "New conversations are with it").tone(Tone::Primary).off(off)) {
                    self.wrong = Self::pick(cx, choice);
                }
                match standing {
                    Standing::Missing => {
                        let url = install_url(choice);
                        if row.show(Button::new(&of("get"), "Get it", url).tone(Tone::Link)) {
                            button::open_web(ui, url);
                        }
                    }
                    Standing::SignedOut | Standing::Ready(_) if !settings.keyed(choice) => {
                        let does = format!("Opens the sign-in of {} itself, in a terminal. ick sees no password and no key", program(choice));
                        let words = if standing.ready() { "Sign in again" } else { "Sign in" };
                        if row.show(Button::new(&of("sign-in"), words, &does).icon(Icon::Key)) {
                            self.wrong = cx.app.assistant_sign_in(choice).err().unwrap_or_default();
                        }
                    }
                    _ => {}
                }
                if row.show(Button::new(&of("look"), "Look again", "Asks the program again whether it is signed in").tone(Tone::Link)) {
                    cx.app.assistant.links.look_again();
                }
            });
            if choice.way != Way::Rush {
                self.key(cx, choice, settings.keyed(choice), w);
            }
            self.model(cx, choice, settings.models.get(id).map(String::as_str).unwrap_or_default(), w);
        });
    }

    /// New conversations are with `choice`, and so is the one shown when
    /// nothing was said in it yet.
    fn pick(cx: &mut Cx<'_, '_>, choice: Choice) -> String {
        let shown = cx.app.assistant.shown.clone().filter(|id| cx.app.assistant.get(id).is_some_and(|c| c.said_nothing()));
        match shown {
            Some(id) => {
                let model = cx.app.assistant.settings().models.get(choice.id()).cloned();
                cx.app.assistant_choose(&id, choice, model).err().unwrap_or_default()
            }
            None => {
                cx.app.assistant_settings(|s| s.choice = choice);
                String::new()
            }
        }
    }

    /// The owner's own API key, which goes into the Keychain and is not
    /// shown again.
    fn key(&mut self, cx: &mut Cx<'_, '_>, choice: Choice, keyed: bool, width: f32) {
        let ui = cx.ui;
        let id = choice.id();
        let of = |name: &str| format!("assistant-{id}-{name}");
        if keyed {
            if Button::new(&of("key-out"), "Remove API key", "Takes your key out of the Keychain. Its own sign-in is used again").show(ui) {
                self.wrong = cx.app.assistant_key(choice.runs, "").err().unwrap_or_default();
            }
            return;
        }
        let typed = self.keys.entry(choice.runs).or_default();
        let off = host_shell::can(host_shell::Offer::Vault).err();
        let hint = "API key, instead of the sign-in";
        let tip = Tip::new("API key", "Your own key, billed to your API account. It is kept in the Keychain and nowhere else");
        let button = Button::new("save", "Save", "").natural(ui).max(size::DIALOG_BUTTON[0] * 0.6);
        let [x, y] = ui.cursor_screen_pos();
        let field_width = (width - button - space::icon()).max(1.0);
        let save = bar::action_group_spaced(ui, space::icon(), |row| {
            let returned = row.item(field_width, |ui| {
                TextField::new(&of("key"), tip, hint, field_width).secret().off(off).show(ui, typed);
                field::returned(ui)
            });
            let none = off.or(typed.trim().is_empty().then_some("Type or paste a key first"));
            row.show(Button::new(&of("key-in"), "Save", "Puts the key in the Keychain and uses it from now on").width(button).off(none))
                || (returned && none.is_none())
        });
        if save {
            self.wrong = match cx.app.assistant_key(choice.runs, &std::mem::take(typed)) {
                Ok(()) => String::new(),
                Err(why) => why,
            };
        }
        end_at(ui, [x, y + size::BUTTON + space::ICON]);
    }

    fn model(&mut self, cx: &mut Cx<'_, '_>, choice: Choice, now: &str, width: f32) {
        let id = choice.id();
        let typed = self.models.entry(id).or_insert_with(|| now.to_owned());
        let tip = Tip::new("Model", "The model to ask for, by the name the program knows it by. Empty is the program's own choice");
        TextField::new(&format!("assistant-{id}-model"), tip, "Model: the program's own choice", width).show(cx.ui, typed);
        if cx.ui.is_item_deactivated() && typed.trim() != now {
            let model = typed.trim().to_owned();
            cx.app.assistant_settings(|s| match model.is_empty() {
                true => drop(s.models.remove(id)),
                false => drop(s.models.insert(id.to_owned(), model)),
            });
        }
    }
}
