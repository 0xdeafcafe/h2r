//! Numbers of a tag as shapes over its model
//! (docs/apps/studio/field-shapes.md): a seat's look limits, its entry, an
//! object's bounds. `field_shapes::table` says which field is which shape;
//! this reads one where it stands on a posed model and writes what a drag
//! made of it. The picture is `super::super::shape_gpu`, the pane that shows
//! it `ui::screens::tag::shape`.

use field_shapes::table::{self, Hangs, Means, Row};
use field_shapes::{Frame, Shape};
use map::{FourCC, TagId};
use scenario_edit::native_view::preview::Matrix;

use super::{address, floats, name_at};
use crate::app::model_view::Posed;
use crate::app::tag_doc::{TagAction, TagDoc, TagWrite};
use crate::app::{Action, App};

/// Fields of a tag as one shape, where it stands on the model.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    /// The tag its fields are in: an object's light is in the light's.
    pub tag: TagId,
    pub row: &'static Row,
    /// Each field's `tag.set` path, as [`Row::fields`] has them.
    pub paths: Vec<String>,
    addresses: Vec<u32>,
    pub shape: Shape,
    /// What it hangs from, in the model's space.
    pub frame: Frame,
    /// That in words: `the marker driver_enter`.
    pub from: String,
    /// Why its numbers cannot be changed.
    pub off: Option<String>,
}

/// The shapes there are to draw, and why others are not.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shapes {
    pub drawn: Vec<Drawn>,
    pub missing: Vec<String>,
}

/// An entry of a list whose fields are shapes: `seats`, 0.
pub(crate) type Entry = (&'static str, u32);

/// Whether a tag of `group` has any to show over its model. A light has no
/// model of its own: its shape shows on what carries it.
pub(crate) fn has_shapes(group: FourCC) -> bool {
    group.0 != *b"ligh" && (table::rows(group.0, "").next().is_some() || table::lists(group.0).next().is_some())
}

/// The entry the field at `path` is in: `seats[2].yaw` is in `seats`, 2.
pub(crate) fn entry_of(group: FourCC, path: &str) -> Option<Entry> {
    let (list, rest) = path.split_once('[')?;
    let (list, _) = table::lists(group.0).find(|(name, _)| *name == list)?;
    Some((list, rest.split_once(']')?.0.parse().ok()?))
}

fn frame_of(m: &Matrix) -> Frame {
    Frame { at: m.position, axes: [m.forward, m.left, m.up] }
}

/// The marker the first of `fields` that names one of the model's names.
fn marker(doc: &TagDoc, tag: TagId, before: &str, fields: &[&str], posed: &Posed) -> Result<(String, Frame), String> {
    let mut why = "It names no marker".to_owned();
    for field in fields {
        let Some(name) = name_at(doc, tag, &format!("{before}{field}")) else { continue };
        match posed.markers.iter().find(|(is, _)| *is == name) {
            Some((_, at)) => return Ok((name, frame_of(at))),
            None => why = format!("The model has no marker {name}"),
        }
    }
    Err(why)
}

fn root(posed: &Posed) -> Frame {
    posed.nodes.first().map_or(Frame::ROOT, frame_of)
}

/// The numbers of `row` whose fields' paths start with `before`.
fn read(doc: &TagDoc, tag: TagId, row: &'static Row, before: &str) -> Result<(Vec<String>, Vec<u32>, Shape), String> {
    let paths: Vec<String> = row.fields.iter().map(|field| format!("{before}{field}")).collect();
    let mut addresses = Vec::with_capacity(paths.len());
    let mut values = Vec::with_capacity(paths.len());
    for (n, path) in paths.iter().enumerate() {
        let at = address(doc, tag, path)?;
        addresses.push(at);
        values.push(match row.count(n) {
            1 => floats::<1>(doc, tag, at).map(|[a]| [a, 0.0, 0.0]),
            2 => floats::<2>(doc, tag, at).map(|[a, b]| [a, b, 0.0]),
            _ => floats::<3>(doc, tag, at),
        }?);
    }
    if !values.iter().flatten().all(|v| v.is_finite()) {
        return Err("One of its numbers is not a number".to_owned());
    }
    Ok((paths, addresses, row.shape(&values)))
}

fn shape_of(doc: &TagDoc, tag: TagId, row: &'static Row, before: &str, posed: &Posed) -> Result<Drawn, String> {
    let (from, frame) = match row.hangs {
        Hangs::Root => ("the model's first bone".to_owned(), root(posed)),
        Hangs::RootBy(field) => {
            let frame = root(posed);
            let by = floats::<3>(doc, tag, address(doc, tag, field)?)?;
            ("its offset from the model's first bone".to_owned(), Frame { at: frame.point(by), ..frame })
        }
        Hangs::Marker { at, faces } => {
            let (name, place) = marker(doc, tag, before, at, posed)?;
            let way = marker(doc, tag, before, faces, posed).map_or(place, |(_, way)| way);
            (format!("the marker {name}"), Frame { at: place.at, ..way })
        }
        Hangs::Attached => return Err("It shows on the object that carries the light: open that, and its attachment".to_owned()),
    };
    stood(doc, tag, row, before, from, frame)
}

fn stood(doc: &TagDoc, tag: TagId, row: &'static Row, before: &str, from: String, frame: Frame) -> Result<Drawn, String> {
    let (paths, addresses, shape) = read(doc, tag, row, before)?;
    let off = addresses.iter().enumerate().find_map(|(n, at)| doc.write_refusal(tag, *at, 4 * row.count(n) as u32, false));
    Ok(Drawn { tag, row, paths, addresses, shape, frame, from, off })
}

/// The light that attachment `n` of `tag` is, where its marker is.
fn light(doc: &TagDoc, tag: TagId, n: u32, posed: &Posed) -> Result<Drawn, String> {
    let via = format!("attachments[{n}].type");
    let link = doc.tag_refs(tag, None).links.into_iter().find(|link| link.via == via).ok_or("This attachment names nothing")?;
    let what = doc.tag(link.tag).filter(|t| t.group.0 == *b"ligh").ok_or("This attachment is no light")?.id;
    let before = format!("attachments[{n}].");
    let (from, frame) = if name_at(doc, tag, &format!("{before}marker")).is_some() {
        let (name, frame) = marker(doc, tag, &before, &["marker"], posed)?;
        (format!("the marker {name}"), frame)
    } else {
        ("the model's first bone".to_owned(), root(posed))
    };
    let kind = doc.read(what, address(doc, what, "kind")?, 2).and_then(|b| <[u8; 2]>::try_from(b).ok()).map(u16::from_le_bytes);
    let cone = match kind {
        Some(0) => false,
        Some(2 | 3) => true,
        _ => return Err("This kind of light has no end and no sides to show".to_owned()),
    };
    let row = table::rows(*b"ligh", "").find(|row| matches!(row.means, Means::Cone { .. }) == cone).ok_or("This light has no shape")?;
    stood(doc, what, row, "", from, frame)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The shapes of `entry` of `tag`, then those of the tag itself, on its
    /// model as it is `posed`.
    pub(crate) fn steer_shapes(&self, tag: TagId, entry: Option<Entry>, posed: &Posed) -> Shapes {
        let doc = self.shown_tags();
        let mut out = Shapes::default();
        let Some(group) = doc.tag(tag).map(|t| t.group) else { return out };
        if let Some((list, n)) = entry {
            let before = format!("{list}[{n}].");
            if list == "attachments" {
                match light(doc, tag, n, posed) {
                    Ok(drawn) => out.drawn.push(drawn),
                    Err(why) => out.missing.push(why),
                }
            }
            for row in table::rows(group.0, list) {
                match shape_of(doc, tag, row, &before, posed) {
                    Ok(drawn) => out.drawn.push(drawn),
                    // Fields that hang from the same thing lack it together.
                    Err(why) if out.missing.contains(&why) => {}
                    Err(why) => out.missing.push(why),
                }
            }
        }
        // What the whole tag has shows only once it is asked for, so what is
        // missing of it is said then.
        out.drawn.extend(table::rows(group.0, "").filter_map(|row| shape_of(doc, tag, row, "", posed).ok()));
        out
    }

    /// The numbers the field at `path` of `tag` is one of, wherever they
    /// stand: enough to change them by.
    #[cfg(feature = "native")]
    pub(crate) fn steer_field(&self, tag: TagId, path: &str) -> Result<Drawn, String> {
        let doc = self.shown_tags();
        let group = doc.tag(tag).ok_or("The level has no such tag")?.group;
        let kind = crate::app::index_links::place(path);
        let Some((row, _)) = table::find(group.0, &kind) else {
            return Err(table::why_not(group.0, &kind).map_or_else(|| format!("{path} has no shape over a model"), str::to_owned));
        };
        stood(doc, tag, row, super::entry(path), String::new(), Frame::ROOT)
    }

    /// Write `shape` over what `drawn` was read as. Writes that follow each
    /// other are one undo step until [`App::steer_shape_kept`].
    pub(crate) fn steer_shape_write(&mut self, drawn: &Drawn, shape: &Shape) -> Result<(), String> {
        if let Some(why) = &drawn.off {
            return Err(why.clone());
        }
        for (n, at) in drawn.addresses.iter().enumerate() {
            let count = drawn.row.count(n);
            let was = self.shown_tags().read(drawn.tag, *at, 4 * count as u32).ok_or("its number cannot be read")?;
            let mut now = was.clone();
            for &grip in shape.grips() {
                // One the drag left alone keeps the very bits it had.
                if let Some((_, k)) = drawn.row.part(grip).filter(|(field, _)| *field == n)
                    && shape.value(grip) != drawn.shape.value(grip)
                    && let Some(v) = drawn.row.stored(shape, grip)
                {
                    now[4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            if now != was {
                let label = drawn.row.fields[n].to_owned();
                // The form's own key for the field, so its box and its ball
                // are one kind of edit.
                let write = TagWrite { tag: drawn.tag, address: *at, bytes: now, label, merge: Some(crate::fields::key(*at)) };
                self.perform(Action::Tag(TagAction::Write(write)), false).map_err(|why| why.to_string())?;
            }
        }
        Ok(())
    }

    /// Before a shape is taken hold of: how many steps there are to undo.
    pub(crate) fn steer_shape_held(&mut self) -> usize {
        self.dispatch(Action::Tag(TagAction::Seal));
        self.shown_tags().undo_len()
    }

    /// It is let go of: the next change is another step.
    pub(crate) fn steer_shape_kept(&mut self) {
        self.dispatch(Action::Tag(TagAction::Seal));
    }

    /// Back to what it was when it was taken hold of, with no step left.
    pub(crate) fn steer_shape_back(&mut self, mark: usize) {
        if self.shown_tags().undo_len() > mark {
            self.shown_tags_mut().rollback(mark);
            self.shown_tags_mut().seal();
            if self.browsing().is_none() {
                self.push_tag_patches();
            }
        }
    }

    /// One change, as a ball makes it: `to` is what `grip` reads in the shape.
    /// One undo step.
    #[cfg(feature = "native")]
    pub(crate) fn steer_shape_set(&mut self, drawn: &Drawn, grip: field_shapes::Grip, to: f32) -> Result<Shape, String> {
        if !to.is_finite() {
            return Err("That is not a number".to_owned());
        }
        if drawn.shape.value(grip).is_none() {
            let has: Vec<&str> = drawn.shape.grips().iter().filter(|g| **g != field_shapes::Grip::Middle).map(|g| g.id()).collect();
            return Err(format!("It has {}", has.join(", ")));
        }
        let shape = drawn.shape.with(grip, to);
        if shape.value(grip) != Some(to) {
            return Err(format!("It cannot go that far: {} is as far as it goes", shape.said(grip)));
        }
        self.steer_shape_held();
        self.steer_shape_write(drawn, &shape)?;
        self.steer_shape_kept();
        Ok(shape)
    }
}
