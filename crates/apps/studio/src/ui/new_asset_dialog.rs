//! File > New > Asset (docs/apps/studio/new-asset-flow.md): what the new
//! thing is, its name, what it starts from and the package it is saved to.
//! Make opens it at its first step.

use asset_flow::Kind;
use dear_imgui_rs::Ui;

use super::kit::button::{Button, Tone};
use super::kit::card::Card;
use super::kit::dialog::{Body, Choice, Dialog, Foot};
use super::kit::field::TextField;
use super::kit::icon::Icon;
use super::kit::layout::{self, Column, Len};
use super::kit::row::{self, Row};
use super::kit::tabs;
use super::kit::tips::Tip;
use super::kit::tokens::space;
use crate::app::asset_docs::{NewForm, group_of};
use crate::app::{Action, App};

pub(super) const POPUP: &str = "New###asset-new";

/// A kind, what the game needs of one, and what it goes without.
struct Offer {
    kind: Kind,
    name: &'static str,
    does: &'static str,
    icon: Icon,
    needs: &'static [(&'static str, Icon)],
    adds: &'static [(&'static str, Icon)],
}

const OFFERS: [Offer; 3] = [
    Offer {
        kind: Kind::Vehicle,
        name: "Vehicle",
        does: "Something to drive, fly or sit in",
        icon: Icon::Vehicle,
        needs: &[("Model", Icon::Mesh), ("Materials", Icon::Material), ("Wheels and weight", Icon::Wheel), ("A driver's seat", Icon::Players)],
        adds: &[("Damage states", Icon::Split), ("Effects", Icon::Effect), ("Sounds", Icon::Sound)],
    },
    Offer {
        kind: Kind::Weapon,
        name: "Weapon",
        does: "Something to hold and fire",
        icon: Icon::Weapon,
        needs: &[("Model", Icon::Mesh), ("Materials", Icon::Material), ("Hold, fire and reload animations", Icon::Clip), ("Shots and ammo", Icon::Target)],
        adds: &[("Effects", Icon::Effect), ("Sounds", Icon::Sound), ("Crosshair and ammo count", Icon::Add)],
    },
    Offer {
        kind: Kind::Skybox,
        name: "Skybox",
        does: "What is over and behind a level",
        icon: Icon::Sky,
        needs: &[("Sky picture", Icon::Picture)],
        adds: &[("Clouds and fog", Icon::Fog), ("Far hills", Icon::Land), ("Sun and light", Icon::Sun)],
    },
];

pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(mut form) = app.dialogs.asset_new.take() else { return };
    let mut shown = true;
    let mut other = false;
    Dialog::new(POPUP).creation().lead("Every step is yours to import, build here or make with AI from a concept.").show(ui, &mut shown, |d| {
        d.body(|| layout::column(ui, |column| {
            column.gap(space::EDGE);
            kinds(ui, column, &mut form);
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

fn kinds(ui: &Ui, column: &mut Column<'_>, form: &mut NewForm) {
    column.beside(&[Len::REST; 3], space::EDGE, |n, cell| {
        let offer = &OFFERS[n];
        cell.put(|width| {
            let id = format!("asset-new-{}", offer.name);
            let card = Card { id: &id, tip: Tip::new(offer.name, offer.does), note: offer.does, picture: None, icon: offer.icon, selected: form.kind == offer.kind, off: None };
            if card.choice(ui, width).clicked && form.kind != offer.kind {
                // Another kind starts from another class of thing.
                (form.kind, form.from) = (offer.kind, String::new());
            }
        });
        for (words, list) in [("It needs", offer.needs), ("You can add", offer.adds)] {
            cell.put(|_| row::group(ui, words));
            for (name, icon) in list {
                let id = format!("asset-new-{}-{name}", offer.name);
                cell.put(|width| Row::new(&id, name).icon(*icon).show_width(ui, width));
            }
        }
    });
}

fn fields(ui: &Ui, d: &Body<'_>, app: &mut App, form: &mut NewForm) {
    let tip = Tip::new("Name", "Letters, digits and _. Its files and its tags are called this");
    let field = TextField::new("asset-new-name", tip, "farm_truck", d.width()).select_all();
    let taken = (!form.name.trim().is_empty() && !form.package.is_empty()).then(|| app.asset_name_refusal(&form.package, form.name.trim())).flatten();
    d.input_field("Name", field, &mut form.name, taken.as_deref());
    d.form("Start from", |_| {
        if let Some(at) = tabs::segmented(ui, &["Scratch", "One in the game"], "asset-new-start", usize::from(form.from_game)) {
            form.from_game = at == 1;
        }
    });
    if form.from_game {
        let things = app.asset_game_things(group_of(form.kind));
        let options: Vec<(&str, &str)> = things.iter().map(|path| ("", path.as_str())).collect();
        let now = things.iter().position(|p| *p == form.from).unwrap_or(usize::MAX);
        let choice = Choice { id: "asset-new-from", label: "Which one", tip: "It lends its physics, animations, effects and sounds until this has its own", icon: Icon::Vehicle };
        if let Some(path) = choice.show(d, &options, now, &mut form.query).and_then(|n| things.get(n)) {
            form.from.clone_from(path);
        }
        if things.is_empty() {
            d.note("Open your disc or a level to pick from the game's");
        }
    } else {
        d.note("You can still borrow parts from the game at any step.");
    }
    d.destination_slot();
    form.destination.draw(ui, app, d, &mut form.package);
}
