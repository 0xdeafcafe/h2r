//! The front tag's links in the shown map: what the open tag uses and what
//! uses it, each with the field the link goes through, read from the map's
//! reference graph (`app::disc_search`). The Tag screen's Used by and Uses
//! panes draw them (`ui::screens::tag`).
use map::TagId;

use crate::app::App;
use crate::app::disc_search::Reference;

/// A link of the open tag: the tag at its other end and the field it goes
/// through.
pub(in crate::ui) struct DiscLink {
    pub map: String,
    pub tag: u32,
    pub name: String,
    pub group: String,
    /// The field path in the tag that holds the reference.
    pub field: String,
    /// The field to focus when the link opens its source, if it can be.
    pub focus: Option<String>,
}

/// The graph's answer for the open tag.
pub(in crate::ui) enum DiscLinks<'a> {
    /// The tag is not in the reference index (no map shown, or not yet listed).
    Unknown,
    /// The map's graph is being read: maps done of the total.
    Scanning(usize, usize),
    Failed(String),
    Ready { uses: &'a [DiscLink], used_by: &'a [DiscLink], incomplete: bool },
}

type Read = Result<(Vec<DiscLink>, Vec<DiscLink>, bool), String>;

#[derive(Default)]
pub(in crate::ui) struct Browser {
    /// Reverse links can require a complete walk of a map: kept by the
    /// index generation and the tag's row.
    links: Option<(u64, usize, Read)>,
}

impl Browser {
    /// What the links kept were read from: they are the same while this is.
    pub(in crate::ui) fn read_of(&self) -> Option<(u64, usize)> {
        self.links.as_ref().map(|(generation, row, _)| (*generation, *row))
    }

    /// The open tag's links in the shown map, read once per index
    /// generation.
    pub(in crate::ui) fn links(&mut self, app: &App, tag: TagId) -> DiscLinks<'_> {
        let Some(map) = app.shown_map_name() else { return DiscLinks::Unknown };
        let mut cache = app.disc_index.borrow_mut();
        let index = cache.index(app);
        let Some(row) = index.row_for(map, tag.0) else {
            return DiscLinks::Unknown;
        };
        if self
            .links
            .as_ref()
            .is_none_or(|(g, n, _)| *g != index.generation || *n != row)
        {
            let read = match index.prepare_graphs(app, &[row]) {
                Ok(Some((done, total))) => return DiscLinks::Scanning(done, total),
                Err(why) => Err(why),
                Ok(None) => index.references(app, row).map(|r| {
                    let rows = |refs: &[Reference]| -> Vec<DiscLink> {
                        refs.iter()
                            .map(|l| {
                                let t = &index.rows[l.row];
                                DiscLink {
                                    map: t.map.clone(),
                                    tag: t.tag,
                                    name: t.name.clone(),
                                    group: t.group.clone(),
                                    field: l.field.clone(),
                                    focus: l.focus().map(str::to_owned),
                                }
                            })
                            .collect()
                    };
                    (rows(&r.uses), rows(&r.used_by), r.incomplete)
                }),
            };
            self.links = Some((index.generation, row, read));
        }
        match self.links.as_ref().map(|(_, _, read)| read) {
            Some(Ok((uses, used_by, incomplete))) => DiscLinks::Ready { uses, used_by, incomplete: *incomplete },
            Some(Err(why)) => DiscLinks::Failed(why.clone()),
            None => DiscLinks::Unknown,
        }
    }
}
