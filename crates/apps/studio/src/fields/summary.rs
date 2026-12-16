//! Read-only facts at the head of Tag data. Paths are the form's own,
//! including list indices. No offsets or pointers come from the table.
use super::{Row, find, row, titles};
use crate::app::{TagDoc, tag_api};
use map::{FourCC, TagId};
use tags::registry::Kind;

const PAGE: usize = 6;
const LOADED: &str = "magazines[0].rounds_loaded_maximum";

/// The first path is also the destination of a compound fact.
fn curated(group: FourCC) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match &group.0 {
        b"weap" => &[
            ("Class", "weapon_class"), ("Magazine", LOADED), ("Autoaim", "autoaim_angle"),
            ("Zoom levels", "magnification_levels"), ("Triggers", "triggers"), ("Barrels", "barrels"),
        ],
        b"bipd" => &[
            ("Model", "model"), ("Default team", "default_team"), ("Bounding radius", "bounding_radius"),
            ("Camera FOV", "camera_field_of_view"), ("Seats", "seats"), ("Weapons", "weapons"),
        ],
        b"styl" => &[
            ("Attitude", "attitude"), ("Decay", "combat_status_decay_options"),
            ("Behaviours on", "behaviors_1"), ("Special movement", "special_movement"),
        ],
        b"snd!" => &[
            ("Class", "sound_class"), ("Sample rate", "sample_rate"), ("Encoding", "encoding"),
            ("Compression", "compression"), ("Pitch ranges", "pitch_range_count"), ("Duration", "max_play_time"),
        ],
        b"bitm" => &[
            ("Layout", "texture_layout"), ("Usage", "image_usage"), ("Format", "import_format"),
            ("Requested mips", "requested_mips"), ("Sequences", "sequences"), ("Images", "images"),
        ],
        b"effe" => &[
            ("Events", "events"), ("Locations", "locations"), ("Loop start", "loop_start_event"),
            ("Looping sound", "looping_sound"), ("Always play", "always_play_distance"),
            ("Never play", "never_play_distance"),
        ],
        _ => return None,
    })
}

#[derive(Debug)]
struct Tile {
    label: String,
    path: String,
    value: String,
    set: bool,
}

struct Facts {
    tiles: Vec<Tile>,
    set: usize,
    total: usize,
}

/// Named, non-storage rows in display order, shared with the sections.
struct Root<'a> {
    doc: &'a TagDoc,
    tag: TagId,
    at: u32,
    rows: &'a [&'a Row<'a>],
}

impl Root<'_> {
    fn facts(&self, group: FourCC, default: impl Fn(&tags::registry::Field) -> Option<f64>) -> Facts {
        let table = curated(group);
        let mut tiles = Vec::new();
        let mut scalars = Vec::new();
        let mut refs = 0;
        let mut first_ref = None;
        let mut set = 0;
        for r in self.rows.iter().copied() {
            let on = self.is_set(r, &default);
            set += usize::from(on);
            if table.is_some() {
                continue;
            }
            match &r.field.kind {
                Kind::TagRef { .. } | Kind::Datum { .. } => {
                    if first_ref.is_none() || (on && refs == 0) {
                        first_ref = Some(r);
                    }
                    refs += usize::from(on);
                }
                Kind::Block(_) => {
                    if let Some(list) = r.list {
                        tiles.push(Tile {
                            label: r.label.clone(), path: r.path.clone(), value: list.count.to_string(), set: on,
                        });
                    }
                }
                kind if on && scalars.len() < 4 && titles::scalar(kind) => {
                    if let Some(value) = self.value(r) {
                        scalars.push(Tile { label: r.label.clone(), path: r.path.clone(), value, set: true });
                    }
                }
                _ => {}
            }
        }
        if let Some(table) = table {
            for &(label, path) in table {
                let root = path.split('[').next().unwrap_or(path);
                if let Some(r) = self.rows.iter().find(|r| r.path == root)
                    && let Some(tile) = self.tile(label, path, self.is_set(r, &default))
                {
                    tiles.push(tile);
                }
            }
        } else {
            if let Some(r) = first_ref {
                tiles.push(Tile {
                    label: "References set".into(), path: r.path.clone(), value: refs.to_string(), set: refs > 0,
                });
            }
            tiles.extend(scalars);
        }
        Facts { tiles, set, total: self.rows.len() }
    }

    fn is_set(&self, r: &Row, default: &impl Fn(&tags::registry::Field) -> Option<f64>) -> bool {
        if let Some(list) = r.list {
            return list.count > 0;
        }
        let Some(b) = self.doc.read(self.tag, r.address, r.field.kind.width()) else { return false };
        match &r.field.kind {
            Kind::Datum { .. } | Kind::TagRef { .. } | Kind::StringId => {
                !matches!(row::le(&b[b.len() - 4..]), 0 | 0xffff_ffff)
            }
            Kind::Data => row::le(&b[..4]) != 0,
            Kind::Block(_) => false,
            Kind::Enum { values, .. } => values.get(row::le(&b) as usize)
                .is_none_or(|s| !matches!(s.as_str(), "none" | "default" | "unused")),
            Kind::Float { .. } => {
                let d = default(r.field);
                b.chunks_exact(4).any(|c| {
                    let v = f32::from_bits(row::le(c) as u32);
                    let shown = if row::is_angle(r.field) { v.to_degrees() } else { v };
                    v != 0.0 && d != Some(f64::from(shown))
                })
            }
            Kind::Int { bytes, signed, .. } => {
                let d = default(r.field);
                b.chunks_exact(*bytes as usize).any(|c| {
                    let raw = row::le(c);
                    let v = if *signed { super::sign(raw, c.len()) } else { raw as i64 };
                    v != 0 && d != Some(v as f64)
                })
            }
            _ => b.iter().any(|&v| v != 0),
        }
    }

    fn number(&self, path: &str) -> Option<f64> {
        let (at, _, f) = tag_api::resolve(self.doc, self.tag, path).ok()?;
        tag_api::value(self.doc, self.tag, at, &f).as_f64()
    }

    fn value(&self, r: &Row) -> Option<String> {
        self.doc.read(self.tag, r.address, r.field.kind.width())?;
        Some(match &r.field.kind {
            Kind::Block(_) => r.list?.count.to_string(),
            Kind::Float { count: 1, .. } if row::is_angle(r.field) => {
                format!("{}°", decimal(self.number(&r.path)?.to_degrees()))
            }
            _ => find::value_text(self.doc, self.tag, self.at, r),
        })
    }

    fn tile(&self, label: &str, path: &str, mut set: bool) -> Option<Tile> {
        let value = match path {
            LOADED => {
                let rounds = self.number(path)? as i64;
                let total = self.number("magazines[0].rounds_total_maximum")? as i64;
                if rounds <= 0 || total < 0 {
                    return None;
                }
                let rest = total % rounds;
                let extra = if rest == 0 { String::new() } else { format!(" + {rest}") };
                format!("{rounds} × {}{extra}", total / rounds)
            }
            "autoaim_angle" => {
                let degrees = self.number(path)?.to_degrees();
                let range = self.number("autoaim_range")? as f32;
                set |= range != 0.0;
                format!("{degrees:.2}° · {range} wu")
            }
            "camera_field_of_view" => format!("{}°", decimal(self.number(path)?.to_degrees())),
            "bounding_radius" | "always_play_distance" | "never_play_distance" => {
                format!("{} wu", decimal(self.number(path)?))
            }
            "max_play_time" => format!("{} ms", self.number(path)?),
            "behaviors_1" => {
                // Slots include the unnamed entries in the behaviour list.
                // Mask the spare high bits of the final word.
                let mut on = 0;
                let mut total = 0;
                for i in 1..=5 {
                    let (at, _, f) = tag_api::resolve(self.doc, self.tag, &format!("behaviors_{i}")).ok()?;
                    let Kind::Flags { bytes, bits } = &f.kind else { return None };
                    let b = self.doc.read(self.tag, at + f.offset, u32::from(*bytes))?;
                    let n = bits.len().min(b.len() * 8);
                    total += n;
                    on += (row::le(&b) & ((1u64 << n) - 1)).count_ones();
                }
                set = on > 0;
                format!("{on} of {total}")
            }
            _ => self.value(self.rows.iter().find(|r| r.path == path)?)?,
        };
        Some(Tile {
            label: label.to_owned(), path: path.to_owned(),
            value: if value.is_empty() { "None".into() } else { value }, set,
        })
    }
}

fn decimal(n: f64) -> String {
    format!("{n:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
}
