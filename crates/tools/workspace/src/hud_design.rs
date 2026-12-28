//! Personal HUD settings beside the installed tag store. A design names
//! fields and local assets. No resolved disc pixels go to a package.
use map::FourCC;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
use tags::repo::{Body, LooseTag, TagKey, Value};
use weapon_glyph::draw::{Icon, Weapon};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fit {
    pub source: String,
    pub turn: f32,
    pub size: f32,
    pub place: [i32; 2],
    pub lines: f32,
    pub same: bool,
}
impl Default for Fit {
    fn default() -> Self {
        Self {
            source: "model".into(),
            turn: 0.0,
            size: 100.0,
            place: [0; 2],
            lines: 50.0,
            same: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub fit: Fit,
    /// Only a personally supplied picture. Game pictures always resolve
    /// through the local weapon's original panel.
    pub own: Option<Mask>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub alpha: Vec<u8>,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub pictures: BTreeMap<String, Picture>,
    pub panels: BTreeMap<String, Vec<Piece>>,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub text: bool,
    pub index: usize,
    pub name: String,
    #[serde(default)]
    pub string: Option<String>,
    /// Widget-relative changed bytes, excluding all relocations.
    pub changes: BTreeMap<usize, u8>,
    /// Widget-relative reference fields, by path, never a compiled datum.
    pub references: BTreeMap<usize, Option<String>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Designs(pub BTreeMap<String, Design>);
const FILE: &str = "studio-huds.json";
impl Designs {
    pub fn read(store: &Path) -> Result<Self, String> {
        let file = store.join(FILE);
        match std::fs::read(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
            Ok(b) => serde_json::from_slice(&b).map_err(|why| format!("{FILE}: {why}")),
        }
    }
    pub fn save(&self, store: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        content::store::write_atomic(&store.join(FILE), &bytes).map_err(|e| e.to_string())
    }
    pub(crate) fn fingerprint(store: &Path) -> Result<String, String> {
        match std::fs::read(store.join(FILE)) {
            Ok(b) => Ok(format!("; HUD {}", content_hash::Sha256::of(&b))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl Design {
    /// Fixups stay symbolic until the map builder allocates addresses.
    pub(crate) fn apply(&self, tag: &mut LooseTag) -> Result<(), String> {
        if tag.key.group != FourCC(*b"nhdt") {
            return Ok(());
        }
        let Some(pieces) = self.panels.get(&tag.key.path) else {
            return Ok(());
        };
        let Body::Tree(tree) = &mut tag.body else {
            return Err("Cannot edit a HUD alias".into());
        };
        for edit in pieces {
            let (root, size) = if edit.text {
                (0x10, 0x54)
            } else {
                (0x08, 0x64)
            };
            let index = tree
                .nodes
                .first()
                .and_then(|n| {
                    n.fields.iter().find_map(|(at, v)| match v {
                        Value::Block(i) if *at == root => Some(*i as usize),
                        _ => None,
                    })
                })
                .ok_or("HUD widget block is missing")?;
            let node = tree
                .nodes
                .get_mut(index)
                .ok_or("HUD widget block has changed")?;
            if node.size as usize != size || edit.index >= node.count as usize {
                return Err("HUD widget layout has changed".into());
            }
            let start = edit.index * size;
            let name = node.fields.iter().find_map(|(at, v)| match v {
                Value::String(s) if *at as usize == start => Some(s.as_str()),
                _ => None,
            });
            if name.is_some_and(|s| s != edit.name.as_str()) {
                return Err(format!("HUD piece {} has changed", edit.name));
            }
            let data = node
                .bytes
                .get_mut(start..start + size)
                .ok_or("Incomplete HUD widget")?;
            for (&at, &byte) in &edit.changes {
                if !(4..0x20).contains(&at)
                    && !(if edit.text { 0x2c..0x4c } else { 0x30..0x58 }).contains(&at)
                    && !(!edit.text && (0x60..0x64).contains(&at))
                {
                    return Err("Cannot write an address or string as a HUD value".into());
                }
                data[at] = byte;
            }
            if let Some(text) = &edit.string {
                if !edit.text || text.is_empty() || text.len() > 255 {
                    return Err("Invalid HUD text key".into());
                }
                let addr = (start + 0x28) as u32;
                node.fields.retain(|(n, _)| *n != addr);
                data[0x28..0x2c].fill(0);
                node.fields.push((addr, Value::String(text.clone())));
                node.fields.sort_by_key(|(n, _)| *n);
            }
            for (&at, path) in &edit.references {
                let group = match (edit.text, at) {
                    (false, 0x20) => FourCC(*b"bitm"),
                    (false, 0x28) | (true, 0x20) => FourCC(*b"shad"),
                    _ => return Err("Unknown HUD reference".into()),
                };
                let addr = (start + at + 4) as u32;
                node.fields.retain(|(n, _)| *n != addr);
                if let Some(path) = path {
                    if path.is_empty()
                        || path
                            .split('\\')
                            .any(|p| matches!(p, "" | "." | "..") || p.contains(['/', ':', '\0']))
                    {
                        return Err("Invalid HUD asset name".into());
                    }
                    data[at..at + 4].copy_from_slice(&group.as_u32().to_le_bytes());
                    data[at + 4..at + 8].fill(0);
                    node.fields
                        .push((addr, Value::Ref(TagKey::new(group, path.clone()))));
                    node.fields.sort_by_key(|(n, _)| *n);
                } else {
                    data[at + 4..at + 8].fill(255);
                }
            }
        }
        Ok(())
    }
}

impl Picture {
    pub fn draw(
        &self,
        wp: &Weapon,
        store: &Path,
        path: &str,
        w: usize,
        h: usize,
    ) -> Result<Icon, String> {
        let f = &self.fit;
        let game;
        let mask = match f.source.as_str() {
            "model" => {
                return weapon_glyph::draw::adjusted_icon(
                    wp, w, h, f.turn, f.size, f.place, f.lines,
                );
            }
            "own" => self.own.as_ref().ok_or("Choose a local PNG")?,
            "game" => {
                let (width, height, rgba) = crate::hud_arsenal::authored(store, path)?;
                game = Mask {
                    width,
                    height,
                    alpha: rgba.chunks_exact(4).map(|p| p[3]).collect(),
                };
                &game
            }
            _ => return Err("Unknown picture source".into()),
        };
        mask.fit(w, h, f)
    }
}
impl Mask {
    fn fit(&self, w: usize, h: usize, f: &Fit) -> Result<Icon, String> {
        if self.width.checked_mul(self.height) != Some(self.alpha.len())
            || self.alpha.is_empty()
            || w == 0
            || h == 0
        {
            return Err("Invalid HUD picture dimensions".into());
        }
        let n = w
            .checked_mul(h)
            .filter(|n| *n <= 4096 * 4096)
            .ok_or("HUD picture is too large")?;
        let scale = (w as f32 / self.width as f32).min(h as f32 / self.height as f32)
            * f.size.clamp(1.0, 100.0)
            / 100.0;
        let dx = ((self.width as f32 * scale).round() as usize).clamp(1, w);
        let dy = ((self.height as f32 * scale).round() as usize).clamp(1, h);
        let shift = |free: usize, n: i32| (free / 2).saturating_add_signed(n as isize).min(free);
        let x = shift(w - dx, f.place[0]);
        let y = shift(h - dy, f.place[1]);
        let mut cover = vec![0.0; n];
        for j in 0..dy {
            for i in 0..dx {
                let src = (j * self.height / dy) * self.width + i * self.width / dx;
                cover[(y + j) * w + x + i] = f32::from(self.alpha[src]) / 255.0;
            }
        }
        Ok(Icon {
            width: w,
            height: h,
            cover,
            cut: vec![0.0; n],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_settings_change_the_level_key_and_round_trip() {
        let root = crate::level_tests::temp("hud-design");
        let before = Designs::fingerprint(&root).unwrap();
        let mut all = Designs::default();
        all.0.entry("sample".into()).or_default().pictures.insert(
            "rifle".into(),
            Picture {
                fit: Fit {
                    turn: 20.0,
                    ..Fit::default()
                },
                own: None,
            },
        );
        all.save(&root).unwrap();
        assert_ne!(before, Designs::fingerprint(&root).unwrap());
        assert_eq!(all.0, Designs::read(&root).unwrap().0);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn local_widget_references_follow_the_tag_and_leave_addresses_to_the_builder() {
        use tags::repo::{Node, Tree};
        let name = "unit".to_string();
        let mut tag = LooseTag {
            key: TagKey::new(FourCC(*b"nhdt"), name.clone()),
            body: Body::Tree(Tree {
                nodes: vec![
                    Node {
                        fields: vec![(8, Value::Block(1))],
                        ..Default::default()
                    },
                    Node {
                        size: 0x64,
                        count: 1,
                        bytes: vec![0; 0x64],
                        fields: vec![(0, Value::String("shield".into()))],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
        };
        let mut edit = Piece {
            name: "shield".into(),
            ..Default::default()
        };
        edit.references.insert(0x20, Some("local".into()));
        edit.changes.insert(0x34, 9);
        let mut d = Design::default();
        d.panels.insert(name.clone(), vec![edit]);
        d.apply(&mut tag).unwrap();
        let Body::Tree(t) = &tag.body else {
            unreachable!()
        };
        assert_eq!(t.nodes[1].bytes[0x34], 9);
        assert_eq!(
            tag.references(),
            vec![TagKey::new(FourCC(*b"bitm"), "local")]
        );
        assert_eq!(&t.nodes[1].bytes[0x24..0x28], &[0; 4]);
        let piece = &mut d.panels.get_mut(&name).unwrap()[0];
        piece.changes.insert(0x24, 1);
        assert!(d.apply(&mut tag).is_err());
    }

    #[test]
    fn fitting_a_mask_clamps_to_the_panel() {
        let mask = Mask {
            width: 2,
            height: 1,
            alpha: vec![255, 128],
        };
        let result = mask
            .fit(
                4,
                4,
                &Fit {
                    size: 50.0,
                    place: [90, 90],
                    ..Fit::default()
                },
            )
            .unwrap();
        assert_eq!(&result.cover[14..], &[1.0, 128.0 / 255.0]);
    }
}
