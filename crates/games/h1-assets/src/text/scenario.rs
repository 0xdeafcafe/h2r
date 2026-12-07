//! Install a campaign scenario's text without changing Halo 1's message order.

use h1_map::H1Map;
use map::build::{Block, TagPayload, TagSet};
use map::{FourCC, TagId};

use crate::text::Result;
use crate::text::convert::{Locales, mission_hmt_rows, ustr_rows};
use crate::text::h1::{Hmt, Ustr, scenario_text};
use crate::text::hud;

/// The scenario's legacy localized object-name reference.
const SCENARIO_OBJECT_NAMES: u32 = 0x1f8;
const CHAPTER_TITLES: u32 = 0x200;

/// The converted data for a campaign scenario's text references and script
/// message literals. The help list and HUD messages also have `unic` tags
/// with English rows in their source order.
///
/// Each `unic` it installs keeps its rows ([`Self::unic_payloads`]): a
/// level put in the tag store carries them as the tag's payload
/// ([`crate::text::store::rows_payload`]), which a build from the store
/// mints again in the same order (`workspace::level_sandbox::settle`).
pub struct LevelText {
    object_names: Option<TagId>,
    hud_messages: Option<TagId>,
    message_names: Vec<String>,
    events: Vec<crate::text::events::Event>,
    subjects: Vec<crate::text::events::Subject>,
    control_phrases: Vec<Option<usize>>,
    chapters: Option<(TagId, Vec<u32>)>,
    /// Each installed `unic`'s tag path and its `(name, text)` rows.
    unics: Vec<(String, Vec<(String, String)>)>,
}

impl LevelText {
    /// Rebuild the scenario's lists and intern their string IDs. The caller
    /// installs the enlarged English table in the globals after conversion.
    pub fn install(map: &H1Map, set: &mut TagSet, locales: &mut Locales) -> Result<Self> {
        let refs = scenario_text(map)?;
        let mut object_names = None;
        let mut chapters = None;
        let mut unics = Vec::new();
        for tag in map
            .tags()
            .iter()
            .filter(|tag| tag.group == h1_map::Group::new(b"ustr"))
        {
            let list = Ustr::read(map, tag)?;
            let rows = ustr_rows(&tag.name, &list);
            let (converted, ids) = locales.add_rows(set, &rows)?;
            let unic = unicode_path(&tag.name);
            let id = converted.install(set, &unic)?;
            unics.push((unic, rows));
            if refs
                .object_names
                .is_some_and(|reference| reference.id == tag.id)
            {
                object_names = Some(id);
            }
            if refs.help_text.is_some_and(|reference| reference.id == tag.id) {
                chapters = Some((id, ids.into_iter().map(|key| key.0).collect()));
            }
        }

        let (path, messages) = if let Some(reference) = refs.hud_messages {
            let tag = map.tag(reference.id)?;
            let messages = Hmt::read(map, tag)?;
            let rows = mission_hmt_rows(&tag.name, &messages)?;
            let (translated, _) = locales.add_rows(set, &rows)?;
            let unic = unicode_path(&tag.name);
            translated.install(set, &unic)?;
            unics.push((unic, rows));
            (tag.name.clone(), messages)
        } else {
            (
                format!("{}\\hud", map.scenario().name),
                Hmt { messages: Vec::new() },
            )
        };
        let help = refs
            .help_text
            .map(|r| Ustr::read(map, map.tag(r.id)?))
            .transpose()?
            .map_or_else(Vec::new, crate::text::scenario_help::messages);
        let events = crate::text::events::read(
            map,
            crate::text::events::Scope::Campaign(refs.object_names),
        )?;
        let hud_messages = if messages.messages.is_empty()
            && help.is_empty()
            && events.entries.is_empty()
        {
            None
        } else {
            Some(hud::rebuild(
                &messages,
                &help,
                &events,
                &help_flash(map)?,
                unit_hud(map)?,
                Some(&set.strings),
            )?
            .install(set, &path)?)
        };
        let message_names = messages.messages.into_iter().map(|m| m.name).collect();
        Ok(Self {
            object_names,
            hud_messages,
            message_names,
            events: events.routes,
            subjects: events.subjects,
            control_phrases: events.control_phrases,
            chapters,
            unics,
        })
    }

    /// Each `unic` [`Self::install`] made, by its tag path, with its rows as
    /// the payload its stored tag carries
    /// ([`crate::text::store::rows_payload`]), in source order.
    pub fn unic_payloads(&self) -> impl Iterator<Item = (&str, Vec<u8>)> + '_ {
        self.unics
            .iter()
            .map(|(path, rows)| (path.as_str(), crate::text::store::rows_payload(rows)))
    }

    /// Replaces the scenario references whose Halo 1 equivalents were
    /// rebuilt, or clears those references when Halo 1 leaves them null.
    pub fn write(&self, scenario: &mut Block) {
        for (at, group, id) in [
            (CHAPTER_TITLES, FourCC(*b"unic"), self.chapters.as_ref().map(|(id, _)| *id)),
            (SCENARIO_OBJECT_NAMES, FourCC(*b"unic"), self.object_names),
            (hud::SCENARIO_HMT, hud::GROUP, self.hud_messages),
        ] {
            scenario.fixups.retain(|f| f.offset != at);
            scenario.put_u32(at as usize, group.as_u32());
            scenario.put_u32(at as usize + 4, u32::MAX);
            if let Some(id) = id {
                scenario.tag_ref(at, id);
            }
        }
    }

    /// Bind interaction and pickup routes to the rebuilt object definitions.
    pub fn write_object_prompts(&self, set: &mut TagSet) {
        for event in &self.events {
            event.write(set);
        }
        let definitions = self
            .subjects
            .iter()
            .enumerate()
            .filter_map(|(i, subject)| set.find(subject.group, &subject.object).map(|id| (i, id)))
            .collect::<Vec<_>>();
        let Some(tag) = self.hud_messages.and_then(|id| set.tag_mut(id)) else {
            return;
        };
        let TagPayload::Built(root) = &mut tag.payload else {
            return;
        };
        hud::bind_subjects(root, definitions);
    }

    /// Index control prompts by the new placements, including gaps from
    /// source controls that could not be converted.
    pub fn write_control_prompts(
        &self,
        set: &mut TagSet,
        placed: impl Iterator<Item = (i16, i16)>,
    ) {
        let Some(tag) = self.hud_messages.and_then(|id| set.tag_mut(id)) else {
            return;
        };
        let TagPayload::Built(root) = &mut tag.payload else {
            return;
        };
        let mut rows = Vec::new();
        for (source, target) in placed {
            let (Ok(source), Ok(target)) = (usize::try_from(source), usize::try_from(target)) else {
                continue;
            };
            let Some(Some(row)) = self.control_phrases.get(source) else {
                continue;
            };
            let row = u16::try_from(*row).expect("HUD shared rows fit in 16 bits");
            if rows.len() <= target {
                rows.resize(target + 1, u16::MAX);
            }
            rows[target] = row;
        }
        if !rows.is_empty() {
            let count = rows.len() as u32;
            let bytes = rows.into_iter().flat_map(u16::to_le_bytes).collect();
            root.fixups.retain(|fixup| fixup.offset != hud::CONTROL_PROMPTS);
            root.block(hud::CONTROL_PROMPTS, count, Block::new(bytes));
        }
    }

    /// The shared locale IDs addressed by the chapter records' source text indices.
    pub fn chapter_text_ids(&self) -> &[u32] {
        self.chapters.as_ref().map_or(&[], |(_, ids)| ids.as_slice())
    }

    /// Retail Halo 2's legacy script setters take a signed short index.
    pub fn message_index(&self, token: &str) -> Option<u32> {
        self.message_names
            .iter()
            .position(|name| name.eq_ignore_ascii_case(token))
            .and_then(|index| i16::try_from(index).ok())
            .map(|index| index as u32)
    }
}

/// Tag path used for the localized counterpart of a Halo 1 text list.
pub fn unicode_path(h1_path: &str) -> String {
    format!("h1\\{h1_path}")
}

// Halo 1's help draw passes this hudg record to the flash interpolator
// (0xdf9cd). A missing record is an invalid campaign source.
fn help_flash(map: &H1Map) -> Result<[u8; 0x18]> {
    let tag = map
        .tags()
        .iter()
        .find(|tag| tag.group == h1_map::Group::new(b"hudg"))
        .ok_or_else(|| crate::text::Error::Invalid("level has no HUD globals".into()))?;
    let bytes = map.tag_data(tag)?;
    bytes
        .get(0xd0..0xe8)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| crate::text::Error::Invalid("HUD globals shorter than their help flash".into()))
}

fn unit_hud(map: &H1Map) -> Result<&[u8]> {
    let Some(tag) = map.find(h1_map::Group::new(b"unhi"), "ui\\hud\\cyborg") else {
        return Ok(&[]);
    };
    Ok(map.tag_data(tag)?)
}
