//! The shared many-colours sheet over the page's open map. The sheet previews
//! swatches and Keep applies the batch to the map and its environment.

use super::edit_target::TagsOf;
use super::environment::level_docs;
use super::tag_doc::ManyWrites;
use super::{App, TagAction, tag_api};
use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::many::{self, Told};

mod found;
mod sheet;

const RUNS: u64 = 0xC010_0000_0000_0000;

#[derive(Default)]
pub(crate) struct Colours {
    draft: Option<Draft>,
    runs: u64,
}

struct Draft {
    level: bool,
    doc: Revision,
    items: Vec<found::Found>,
    to: Vec<(String, Colour)>,
}

/// A swatch points at the fields and keys present when the sheet opened.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Revision {
    map: Option<u64>,
    tags: u64,
    level: Option<(u64, u64)>,
}

impl Revision {
    fn of(app: &App, level: bool) -> Self {
        Self {
            map: app.tags.for_rev,
            tags: app.tags.rev(),
            level: level.then(|| (app.session.world_rev(), app.pairing.environment.own.rev())),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn change_colours(&mut self, level: bool) -> Result<(), String> {
        serve(self);
        if many::changed() {
            return Err("Keep the colours you are changing, or put them back, first".into());
        }
        let (title, items) = if level {
            self.open_world()?;
            self.take_world_tool(super::world_tool::WorldTool::Select)?;
            ("Colours of this level".to_owned(), found::of_level(self))
        } else {
            let tag = self
                .front_tag_doc()
                .ok_or("Open a tag to change its colours")?;
            (
                format!("Colours of {}", tag_api::display_name(&self.tags, tag)),
                found::of_tag(&self.tags, tag),
            )
        };
        if items.is_empty() {
            return Err("There are no colours to change together here".into());
        }
        let mut shown = sheet::items(self, TagsOf::Open, &items);
        for (row, found) in shown.iter_mut().zip(&items) {
            row.off = found.write_refusal(&self.tags);
        }
        many::open(&title, shown);
        if level {
            many::waits(Some(
                "Textures can be recoloured together in h2studio".to_owned(),
            ));
        }
        self.colours.draft = Some(Draft {
            level,
            doc: Revision::of(self, level),
            items,
            to: Vec::new(),
        });
        Ok(())
    }

    pub(crate) fn level_texture_count(&self) -> Result<usize, &'static str> {
        Err("The browser cannot read and write the level’s picture recipes yet. Open Textures in desktop Studio.")
    }

    pub(crate) fn level_textures(&mut self) -> Result<(), String> {
        self.level_texture_count().map(|_| ()).map_err(str::to_owned)
    }

    pub(crate) fn level_colours_open(&self) -> bool {
        many::is_open() && self.colours.draft.as_ref().is_some_and(|draft| draft.level)
    }

    pub(super) fn colours_closed(&mut self) {
        self.colours.draft = None;
        many::close();
        many::told();
    }

    fn keep_colours(&mut self, draft: Draft) -> Result<(), String> {
        let colours = sheet::picked_changes(&draft.items, &draft.to);
        let writes = found::writes(self, &self.tags, &colours)?;
        self.colours.runs += 1;
        let run = RUNS | self.colours.runs;
        if draft.level {
            self.level_colours_change(run, &writes.sky, &writes.water, writes.tags)?;
            level_docs::flush(self);
        } else {
            self.run_map_tag(TagAction::WriteMany(ManyWrites {
                label: "change colours together".to_owned(),
                run,
                writes: writes.tags,
            }));
        }
        Ok(())
    }
}

/// Takes the same messages as the desktop. Back discards the swatch draft.
pub(crate) fn serve(app: &mut App) {
    let told = many::told();
    let Some(mut draft) = app.colours.draft.take() else {
        return;
    };
    if draft.doc != Revision::of(app, draft.level) {
        let changed = many::changed() || told.iter().any(|said| matches!(said, Told::Keep));
        many::close();
        if changed {
            app.info("The level or its tags changed. Open the colours again");
        }
        return;
    }
    for said in told {
        match said {
            Told::Now { to, .. } => draft.to = to,
            Told::Keep => {
                if let Err(why) = app.keep_colours(draft) {
                    app.error(why);
                }
                return;
            }
            Told::Back => return,
            Told::Scope(_) | Told::Flash(_) | Told::Over(_) | Told::Look(_) | Told::Paint(_) => {}
        }
    }
    if many::is_open() {
        app.colours.draft = Some(draft);
    }
}
