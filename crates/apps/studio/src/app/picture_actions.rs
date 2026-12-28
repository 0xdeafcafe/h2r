//! The selection the command pane hands to Make.

use super::graph::Address;
use super::pieces::{Front, key_of};
use super::shell::Page;
use super::{App, Doc};
use crate::asset_maker::references::Target;

#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Blank,
    Picked,
    Target(Target),
    MenuPiece(String),
    Hud { bitmap: map::TagId, sequence: i8 },
}

#[derive(Default)]
pub(super) struct RowPick(Option<PickedRow>);

struct PickedRow {
    page: Page,
    address: Option<Address>,
    world: u64,
    target: Target,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Only a whole, mapped colour texture has model parts. A sprite or
    /// a package-only reference still has its original flat view.
    pub(crate) fn make_picture_model_target(&self) -> Option<(String, [u32; 2])> {
        let draft = self.maker.ui.picture.as_ref()?;
        let Target::Bitmap { bitmap, image: 0, package: None } = draft.target.as_ref()? else {
            return None;
        };
        if draft.rect.is_some() {
            return None;
        }
        let original = draft.original.as_ref()?;
        let tag = format!("bitm:{}", bitmap.trim_start_matches("bitm:"));
        Some((tag, [original.traits.width, original.traits.height]))
    }

    /// Share the same UV mask between the model, flat preview and Keep.
    /// Resolve it first so an unavailable part leaves the previous pick intact.
    pub(crate) fn make_picture_part(&mut self, part: Option<usize>) -> Result<(), String> {
        let mask = if let Some(n) = part {
            let (tag, size) = self.make_picture_model_target().ok_or("Choose a model's picture first")?;
            Some(self.maker_part_mask(&tag, size, n)?)
        } else {
            None
        };
        let draft = self.maker.ui.picture.as_mut().ok_or("Open Picture AI first")?;
        draft.part = part;
        draft.mask = mask;
        draft.before = false;
        Ok(())
    }

    /// A material/tag row has the keyboard, or has just been picked.
    pub(crate) fn pick_picture_maker_row(&mut self, target: Target) {
        if self.drawn_link() != self.frame.chain.current() {
            return;
        }
        let page = self.front_page();
        let link = self.frame.chain.current().map(|l| l.address.clone());
        self.picture_maker_row.0 = Some(PickedRow {
            page,
            address: link,
            world: self.session.world_rev(),
            target,
        });
    }

    pub(crate) fn clear_picture_maker_row(&mut self) {
        self.picture_maker_row.0 = None;
    }

    /// The Library and page use the same path for a package's own bitmap.
    pub(crate) fn bitmap_maker_target(&self, bitmap: &str, image: usize) -> Target {
        let live = self
            .tags
            .tags()
            .iter()
            .any(|t| t.group.0 == *b"bitm" && t.name == bitmap);
        let package = if live {
            None
        } else {
            self.own_picture_of(&format!("bitm:{bitmap}"))
                .map(|own| own.package)
        };
        Target::Bitmap {
            bitmap: bitmap.to_owned(),
            image,
            package,
        }
    }

    pub(crate) fn hud_maker_subject(&self, front: &Front, piece: &str) -> Option<Subject> {
        if !matches!(front, Front::Hud(_)) || self.hud.own().is_some() {
            return None;
        }
        let widget = self.hud.session.as_ref()?.hud()?.widget(key_of(piece)?)?;
        Some(Subject::Hud {
            bitmap: widget.bitmap()?,
            sequence: widget.sequence(self.flat_mode(front)),
        })
    }

    fn hud_maker_target(
        &self,
        bitmap: map::TagId,
        sequence: i8,
    ) -> Result<(Target, Option<[u32; 4]>), String> {
        let entry = self
            .shown_tags()
            .tag(bitmap)
            .ok_or("The HUD picture is no longer open")?;
        let mut map = self.open_shown_map_edited()?;
        let decoded = tags::DecodedTag::read(&mut map, bitmap).map_err(|why| why.to_string())?;
        let tags::TagData::Bitmap(picture) = decoded.data else {
            return Err("The HUD piece has no bitmap".into());
        };
        let sprite = hud_edit::render::sprite_at(&picture, sequence)?;
        let [from_x, to_x, from_y, to_y] = sprite.bounds;
        let whole = from_x == 0.0 && to_x == 1.0 && from_y == 0.0 && to_y == 1.0;
        let rect = if whole {
            None
        } else {
            let [w, h, _] = picture.images[sprite.image].dimensions.map(f32::from);
            let [left, right, top, bottom] = sprite.bounds.map(|n| n.clamp(0.0, 1.0));
            let [x, x1, y, y1] =
                [left * w, right * w, top * h, bottom * h].map(|n| n.round() as u32);
            Some([x, y, x1.saturating_sub(x), y1.saturating_sub(y)])
        };
        Ok((self.bitmap_maker_target(&entry.name, sprite.image), rect))
    }

    fn picked_picture_maker(&self) -> Option<Subject> {
        let page = self.front_page();
        let link = self.frame.chain.current();
        match page {
            Page::Doc(doc @ Doc::SourceAsset(_)) => {
                let own = self.own_picture(doc)?;
                return Some(Subject::Target(Target::Bitmap {
                    bitmap: own.tag.trim_start_matches("bitm:").to_owned(),
                    image: 0,
                    package: Some(own.package),
                }));
            }
            Page::Doc(Doc::Material(id)) => {
                return Some(Subject::Target(Target::Material {
                    material: format!("graph:{id}"),
                }));
            }
            _ => {}
        }
        if let Some(row) = &self.picture_maker_row.0
            && row.page == page
            && row.address.as_ref() == link.map(|l| &l.address)
            && row.world == self.session.world_rev()
        {
            return Some(Subject::Target(row.target.clone()));
        }
        if let Some(front @ Front::Hud(_)) = self.flat_front() {
            let piece = self.piece_picked(&front)?;
            return self.hud_maker_subject(&front, &piece);
        }
        if let Some(front) = self.flat_front()
            && front.is_menu()
            && let Some(piece) = self.piece_picked(&front)
        {
            return Some(Subject::MenuPiece(piece));
        }
        let Address::Tag { key, .. } = &link?.address else {
            return None;
        };
        match &key.group.0 {
            b"bitm" => {
                let image = self
                    .pixels
                    .tag
                    .as_deref()
                    .is_some_and(|tag| tag.strip_prefix("bitm:") == Some(key.path.as_str()))
                    .then_some(self.pixels.at.image as usize)
                    .unwrap_or(0);
                Some(Subject::Target(self.bitmap_maker_target(&key.path, image)))
            }
            b"shad" => Some(Subject::Target(Target::Material {
                material: ::workspace::edits::key_text(key),
            })),
            _ => None,
        }
    }

    pub(crate) fn picture_maker_pick_off(&self) -> Option<String> {
        self.picked_picture_maker()
            .is_none()
            .then(|| "Pick a picture or material first".to_owned())
    }

    pub(super) fn open_picture_maker(&mut self, subject: Subject, update: bool) {
        let picked = match subject {
            Subject::Picked => self.picked_picture_maker(),
            subject => Some(subject),
        };
        let (target, rect) = match picked {
            Some(Subject::Blank) => (None, None),
            Some(Subject::Target(target)) => (Some(target), None),
            Some(Subject::Hud { bitmap, sequence }) => {
                match self.hud_maker_target(bitmap, sequence) {
                    Ok((target, rect)) => (Some(target), rect),
                    Err(why) => return self.error(why),
                }
            }
            Some(Subject::MenuPiece(piece)) => match self.ui_screens.widget_bitmap(&piece) {
                Some((bitmap, image)) => (Some(self.bitmap_maker_target(&bitmap, image)), None),
                None => return self.error("Pick a picture or material first"),
            },
            _ => return self.error("Pick a picture or material first"),
        };
        if let Err(why) = self.make_picture_open_rect(target, update, rect) {
            self.error(why);
        }
    }
}
