//! Try the same parts as the editor, including a rejected name and a long list.

use dear_imgui_rs::Ui;
use super::super::button::{Button, Tone};
use super::super::dialog::{Dialog, Foot};
use super::super::icon::Icon;
use super::super::row::Row;
use super::super::tips::Tip;
use super::super::words;

const EXAMPLES: [(&str, &str, &str); 7] = [
    ("Pick", "kit-try-dialog", "Pick a marker###kit-dialog-frame"),
    ("Long list", "kit-try-long", "Pick a marker###kit-dialog-long"),
    ("Form", "kit-try-form", "New package###kit-dialog-form"),
    ("Field error", "kit-try-error", "Rename a package###kit-dialog-error"),
    ("Question", "kit-try-delete", "Delete a package###kit-dialog-delete"),
    ("Waiting", "kit-try-wait", "Export a package###kit-dialog-wait"),
    ("Preview", "kit-try-preview", "Choose a starter###kit-dialog-preview"),
];

#[derive(Default)]
pub(super) struct Samples {
    query: String,
    name: String,
    author: String,
    picked: String,
}

pub(super) fn draw(ui: &Ui, s: &mut Samples) {
    let mut launch = None;
    super::states(ui, "kit-dialog-states", |row| {
        for (i, (kind, id, label)) in EXAMPLES.into_iter().enumerate() {
            row(kind, &mut |state| {
                let title = label.split('#').next().unwrap_or(label);
                if Button::new(id, title, "Opens a sample dialog").off(state.off()).show(ui) {
                    launch = Some(i);
                }
            });
        }
    });
    if !s.picked.is_empty() { words::muted(ui, &s.picked); }
    for (i, (_, _, label)) in EXAMPLES.into_iter().enumerate() {
        let mut open = launch == Some(i) || ui.is_popup_open(label);
        if !open { continue; }
        if launch == Some(i) {
            s.query.clear();
            s.name = if i == 3 { "Cairn".into() } else { String::new() };
            s.author.clear();
        }
        let dialog = Dialog::new(label);
        match i {
            0 | 1 | 6 => {
                let preview = i == 6;
                let dialog = if preview { dialog.preview().lead("Choose a starter for *Cairn*.") }
                    else { dialog.close_id("kit-close-dialog").lead("Choose a marker on *Warthog*.") };
                dialog.show(ui, &mut open, |d| {
                    let picked = d.body(|| {
                        let names: Vec<String> = match i {
                            1 => (1..=50).map(|n| format!("Marker {n}")).collect(),
                            6 => ["Campaign", "Slayer", "Capture the flag"].map(String::from).to_vec(),
                            _ => ["Camera", "Driver", "Gunner", "Headlights", "Left wheel", "Right wheel", "Tail lights"].map(String::from).to_vec(),
                        };
                        if d.search("kit-dialog-search", "Search", &mut s.query) { d.select(0); }
                        let query = s.query.to_lowercase();
                        let rows: Vec<_> = names.into_iter().filter(|n| n.to_lowercase().contains(&query)).collect();
                        d.note(format!("{} matches", rows.len()));
                        if rows.is_empty() { words::muted(ui, "No matches"); return None; }
                        let at = std::cell::Cell::new(d.selection(rows.len()));
                        let list = |_: f32| d.list("##kit-dialog", rows.len(), false, || {
                            for (i, name) in rows.iter().enumerate() {
                                if d.pick(Row::new(name, name).does("Picks this sample"), i == at.get()) { at.set(i); }
                            }
                        });
                        if preview {
                            d.preview(d.list_height(rows.len()), list, |_| {
                                words::body(ui, &rows[at.get()]);
                                words::muted(ui, match rows[at.get()].as_str() {
                                    "Campaign" => "One player and a starting point",
                                    "Slayer" => "Individual spawn points",
                                    _ => "Two teams and two flags",
                                });
                            });
                        } else { list(d.width()); }
                        d.select(at.get());
                        Some(rows[at.get()].clone())
                    });
                    let answer = d.action("kit-marker", "Choose", false, picked.is_none().then_some("Find a match first"));
                    if answer == Some(true) { s.picked = picked.unwrap_or_default(); }
                    answer.is_some()
                });
            }
            2 | 3 => dialog.lead("Save these changes in a package.").show(ui, &mut open, |d| {
                let error = |name: &str| (name.trim() == "Cairn").then_some("A package called Cairn already exists.");
                d.body(|| {
                    let why = error(&s.name);
                    d.input("Name", "kit-name", Tip::new("Name", "Names the package"), "Package name", &mut s.name, why);
                    d.input("Author", "kit-author", Tip::new("Author", "Credits the author"), "Optional", &mut s.author, None);
                });
                let off = error(&s.name).or(s.name.trim().is_empty().then_some("Name the package first"));
                d.action("kit-form", "Save", false, off).is_some()
            }),
            4 => dialog.show(ui, &mut open, |d| {
                d.body(|| d.ask("Delete Cairn?", "This removes the package and its three changes."));
                d.note("3 changes");
                d.action("kit-dialog", "Delete", true, None).is_some()
            }),
            _ => dialog.lead("Writing *Cairn* to a file.").show(ui, &mut open, |d| {
                d.body(|| d.progress(Some(0.65), "Writing pictures, about 12 seconds left"));
                d.note("65%");
                d.background(Some(Button::new("kit-stop", "Stop", "Stops the sample export").tone(Tone::Danger))).is_some()
            }),
        }
    }
}
