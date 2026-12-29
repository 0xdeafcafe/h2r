//! File > New > Asset (docs/apps/studio/new-asset-flow.md): what the new
//! thing is, its name, what it starts from and the package it is saved to.
//! Make opens it at its first step.

use asset_flow::Kind;
use dear_imgui_rs::Ui;

use super::kit::button::{Button, Tone};
use super::kit::card::checklist::{Checklist, Entry};
use super::kit::dialog::{Body, Choice, Dialog, Foot};
use super::kit::field::{self, TextField};
use super::kit::game_art::GameArt;
use super::kit::icon::Icon;
use super::kit::layout::{self, Column, Len};
use super::kit::tabs;
use super::kit::tips::Tip;
use super::kit::tokens::{size, space};
use crate::app::asset_docs::{NewForm, group_of};
use crate::app::{Action, App};

pub(super) const POPUP: &str = "New###asset-new";

/// A kind, what the game needs of one, and what it goes without.
struct Offer {
    kind: Kind,
    name: &'static str,
    does: &'static str,
    icon: Icon,
    art: GameArt,
    needs: &'static [Entry],
    adds: &'static [Entry],
}

impl Offer {
    fn groups(&self) -> [(&'static str, &'static [Entry]); 2] {
        [("It needs", self.needs), ("You can add", self.adds)]
    }
}

const OFFERS: [Offer; 3] = [
    Offer {
        kind: Kind::Vehicle,
        name: "Vehicle",
        does: "Something to drive, fly or sit in",
        icon: Icon::Vehicle,
        art: GameArt::Vehicle,
        needs: &[("Model", Icon::Mesh), ("Materials", Icon::Material), ("Wheels and weight", Icon::Wheel), ("A driver's seat", Icon::Players)],
        adds: &[("Damage states", Icon::Split), ("Effects", Icon::Effect), ("Sounds", Icon::Sound)],
    },
    Offer {
        kind: Kind::Weapon,
        name: "Weapon",
        does: "Something to hold and fire",
        icon: Icon::Weapon,
        art: GameArt::Weapon,
        needs: &[("Model", Icon::Mesh), ("Materials", Icon::Material), ("Hold, fire and reload animations", Icon::Clip), ("Shots and ammo", Icon::Target)],
        adds: &[("Effects", Icon::Effect), ("Sounds", Icon::Sound), ("Crosshair and ammo count", Icon::Add)],
    },
    Offer {
        kind: Kind::Skybox,
        name: "Skybox",
        does: "What is over and behind a level",
        icon: Icon::Sky,
        art: GameArt::Sky,
        needs: &[("Sky picture", Icon::Picture)],
        adds: &[("Clouds and fog", Icon::Fog), ("Far hills", Icon::Land), ("Sun and light", Icon::Sun)],
    },
];

pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(mut form) = app.dialogs.asset_new.take() else { return };
    let mut shown = true;
    let mut other = false;
    Dialog::new(POPUP).card_creation().lead("Every step is yours to import, build here or make with AI from a concept.").show(ui, &mut shown, |d| {
        d.body(|| layout::column(ui, |column| {
            kinds(ui, column, d, &mut form);
            column.space(size::dialog_inset());
            column.put(|_| fields(ui, d, app, &mut form));
        }));
        let reason = app.asset_new_refusal(&form).or_else(|| form.destination.blocked(&form.package).map(str::to_owned));
        let more = Button::new("asset-new-more", "Level, tag, picture, sound and more", "Opens New for everything else").tone(Tone::Link);
        let make = Button::new("asset-new-make", "Make", "Saves it in the package and opens its first step").tone(Tone::Primary).off(reason.as_deref());
        let cancel = Button::new("asset-new-cancel", "Cancel", "Closes without making anything");
        match d.split_buttons(&[(Foot::Other, more), (Foot::Does, make), (Foot::Leaves, cancel)]) {
            Some(Foot::Does) => {
                actions.push(Action::Asset(form.action()));
                true
            }
            Some(Foot::Other) => {
                other = true;
                true
            }
            picked => picked.is_some(),
        }
    });
    if other {
        app.dialogs.new_map.get_or_insert_default();
    } else if shown {
        app.dialogs.asset_new = Some(form);
    }
}

fn kinds(ui: &Ui, column: &mut Column<'_>, d: &Body<'_>, form: &mut NewForm) {
    let height = OFFERS.iter().map(|offer| Checklist::height(&offer.groups())).fold(0.0, f32::max);
    column.beside(&[Len::REST; 3], size::dialog_column(), |n, cell| {
        let offer = &OFFERS[n];
        cell.put(|width| {
            let id = format!("asset-new-{}", offer.name);
            let card = Checklist {
                id: &id,
                tip: Tip::new(offer.name, offer.does),
                picture: offer.art.picture(),
                icon: offer.icon,
                selected: form.kind == offer.kind,
                groups: &offer.groups(),
            };
            if card.show(ui, width, height) {
                d.keep_open_on_return();
                if form.kind != offer.kind {
                    // Another kind starts from another class of thing.
                    (form.kind, form.from) = (offer.kind, String::new());
                }
            }
        });
    });
}

fn fields(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewForm) {
    let tip = Tip::new("Name", "Letters, digits and _. Its files and its tags are called this");
    let field = TextField::new("asset-new-name", tip, "farm_truck", d.width()).select_all();
    let taken = (!form.name.trim().is_empty() && !form.package.is_empty()).then(|| app.asset_name_refusal(&form.package, form.name.trim())).flatten();
    d.input_field("Name", field, &mut form.name, taken.as_deref());
    d.form("Start from", |width| start(ui, d, app, form, width));
    form.destination.draw(ui, app, d, &mut form.package);
}

fn start(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewForm, width: f32) {
    let switch = size::CARD_CREATION_SWITCH.min(width * 0.55);
    let picker = (size::CARD_CREATION_FIELD - size::CARD_CREATION_SWITCH - space::EDGE)
        .min((width - switch - space::EDGE).max(0.0));
    let columns = [Len::Is(switch), Len::Is(picker), Len::REST];
    layout::column_wide(ui, width, |row| row.beside(&columns, space::EDGE, |index, cell| {
        cell.put(|width| match index {
            0 => {
                let ways = [("Scratch", "Start with a blank asset"), ("One in the game", "Choose a tag to borrow from")];
                // Each as wide as its words, which fill the drawn width.
                let shared = (width < size::CARD_CREATION_SWITCH).then_some(width);
                if let Some(which) = tabs::named_choices(
                    ui, "asset-new-start", &[], &ways, &[], usize::from(form.from_game), shared,
                ) {
                    form.from_game = which == 1;
                    d.keep_open_on_return();
                }
            }
            1 => donor(ui, d, app, form, width),
            _ => field::note_width(ui, "You can still borrow parts from the game at any step.", width),
        });
    }));
}

fn donor(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewForm, width: f32) {
    let things = if form.from_game { app.asset_game_things(group_of(form.kind)) } else { Vec::new() };
    let options: Vec<_> = if form.from_game {
        things.iter().map(|path| ("", path.as_str())).collect()
    } else if form.from.is_empty() {
        Vec::new()
    } else {
        vec![("", form.from.as_str())]
    };
    let current = if form.from_game {
        things.iter().position(|path| path == &form.from).unwrap_or(usize::MAX)
    } else {
        0
    };
    let off = if !form.from_game {
        Some("Select One in the game to borrow its parts")
    } else if things.is_empty() {
        Some("Open your disc or a level to choose from the game")
    } else {
        None
    };
    let icon = match form.kind {
        Kind::Vehicle => Icon::Vehicle,
        Kind::Weapon => Icon::Weapon,
        Kind::Skybox => Icon::Sky,
    };
    let choice = Choice {
        id: "asset-new-from",
        label: "Which one",
        tip: "It lends its physics, animations, effects and sounds until this has its own",
        icon,
    };
    if let Some(path) = choice.inline(ui, &options, current, &mut form.query, width, off).and_then(|i| things.get(i)) {
        form.from.clone_from(path);
        d.keep_open_on_return();
    }
}
