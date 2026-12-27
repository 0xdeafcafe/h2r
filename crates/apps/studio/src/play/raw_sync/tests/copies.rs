//! Paint on a picture with smaller copies, live and in a saved level: the
//! invented map `fixture_with_smaller_copies`, whose floor has three
//! pictures of 8 by 8 texels with their copies of 4, 2 and 1, and a small
//! copy for far away of 4 by 4, the first its own and the others one between
//! them. [`Held`] is what the game would have after what it was sent.

use ::workspace::pixels::Brush;
use bitmap_edit::LayerId;

use super::*;
use crate::app::pixels::Pen;

const FLOOR: &str = r"bitm:levels\test\bitmaps\floor";
/// A colour as it is painted, and as an `A8R8G8B8` texel of the map.
const BLUE: [u8; 4] = [10, 20, 250, 255];
const STORED: [u8; 4] = [250, 20, 10, 255];
/// How many texels a full size of 8 by 8 has with its copies, one of 4 by 4
/// with its own, and the small copy for far away.
const WHOLE: usize = 64 + 16 + 4 + 1;
const HALF: usize = 16 + 4 + 1;
const FAR: usize = 16;

fn pixels(image: u32, lod: u32) -> Value {
    json!({"pixels": {"tag": format!("{:#010x}", fixture::id(7).0), "image": image, "lod": lod}})
}

fn far(image: u32) -> Value {
    let size = fixture::COPIES_FAR_SIZE;
    json!({"far": {"tag": format!("{:#010x}", fixture::id(7).0), "image": image, "size": size}})
}

/// The bytes of the floor's pictures, by the owner a batch names them by.
#[derive(Clone, Debug, PartialEq)]
struct Held(Vec<(Value, Vec<u8>)>);

impl Held {
    /// As the map `file` has them.
    fn of(file: &[u8]) -> Held {
        let mut map = map::Map::from_reader(std::io::Cursor::new(file.to_vec())).unwrap();
        let read = tags::DecodedTag::read(&mut map, fixture::id(7)).unwrap();
        let tags::TagData::Bitmap(bitmap) = read.data else {
            panic!("the floor is a bitmap");
        };
        let part = |r: tags::ResourceRange| {
            let from = r.pointer.offset as usize;
            file[from..from + r.size as usize].to_vec()
        };
        let mut all = Vec::new();
        for (n, image) in (0..).zip(&bitmap.images) {
            for (lod, range) in (0..).zip(image.lods) {
                all.extend(range.map(|r| (pixels(n, lod), part(r))));
            }
            all.extend(image.low_detail.map(|r| (far(n), part(r))));
        }
        Held(all)
    }

    fn get(&self, owner: &Value) -> Option<&[u8]> {
        self.0
            .iter()
            .find(|(o, _)| o == owner)
            .map(|(_, b)| b.as_slice())
    }

    /// Takes every batch from the `from`th on, each over the bytes it says
    /// were there. Answers how many there are.
    fn take(&mut self, raw: &RawGame, from: usize) -> usize {
        let batches = raw.calls("edit.batch");
        for e in batches[from..]
            .iter()
            .flat_map(|b| b["raw"].as_array().unwrap())
        {
            let mut each = self.0.iter_mut();
            let (_, held) = each
                .find(|(o, _)| *o == e["owner"])
                .unwrap_or_else(|| panic!("no such owner: {e}"));
            let now = bytes(&e["bytes"]);
            let at = e["offset"].as_u64().unwrap() as usize;
            let there = &mut held[at..at + now.len()];
            // The bytes themselves, or their hash where there are many.
            assert_eq!(e["was"], was_json(there), "{e}");
            there.copy_from_slice(&now);
        }
        batches.len()
    }

    /// The texels that are others than in `was`: whose, which and what.
    fn painted(&self, was: &Held) -> Vec<(Value, usize, Vec<u8>)> {
        let mut out = Vec::new();
        for (owner, now) in &self.0 {
            let was = was.get(owner).unwrap();
            let each = now.chunks(4).zip(was.chunks(4)).enumerate();
            out.extend(
                each.filter(|(_, (n, w))| n != w)
                    .map(|(at, (n, _))| (owner.clone(), at, n.to_vec())),
            );
        }
        out
    }
}

/// `owner`'s first `texels`, all of [`STORED`].
fn all_of(owner: Value, texels: usize) -> impl Iterator<Item = (Value, usize, Vec<u8>)> {
    (0..texels).map(move |at| (owner.clone(), at, STORED.to_vec()))
}

/// Waits until the game has all there is, after more than `had` batches.
fn sent(raw: &RawGame, play: &mut Play, app: &mut App, had: usize) {
    until(play, app, "all of the paint", |p, a| {
        raw.calls("edit.batch").len() > had && idle(p) && a.pairing.pending.is_empty()
    });
}

/// Covers picture `image` with [`BLUE`], in one step.
fn cover(api: &mut Api, app: &mut App, image: u32) {
    let all = json!({"x": 0, "y": 0, "w": fixture::COPIES_SIDE, "h": fixture::COPIES_SIDE});
    call(
        api,
        app,
        m::BITMAP_FILL,
        json!({"bitmap": "floor", "image": image, "rect": all, "color": BLUE}),
    );
}

/// A texel painted on the first smaller copy goes to the two places the game
/// has that copy in, and to the one it draws from far away, which is that
/// size. Nothing else is written, and a step back puts the file's there.
#[test]
fn paint_on_a_smaller_copy_reaches_every_place_the_game_has_it() {
    let file = fixture::fixture_with_smaller_copies();
    let (_t, _game, raw, mut app, mut play, _api) = paired_on("raw-copy", &file);
    play.apply_edits(&mut app, Apply::Send).unwrap();
    app.picture_open(FLOOR, LayerId::default(), None).unwrap();
    assert_eq!(app.picture_copies(), 4);
    app.picture_copy_show(1).unwrap();
    app.pixels.brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: BLUE,
    };
    app.pixels_pen(Pen::Brush, &[[0.5, 0.5]]).unwrap();
    sent(&raw, &mut play, &mut app, 0);

    let on_disc = Held::of(&file);
    let mut held = on_disc.clone();
    let had = held.take(&raw, 0);
    let one = |owner: Value, at: usize| (owner, at, STORED.to_vec());
    // After the full size's 64 texels, and first in its own block.
    let places = [one(pixels(0, 0), 64), one(pixels(0, 1), 0), one(far(0), 0)];
    assert_eq!(held.painted(&on_disc), places);

    assert!(app.pixels_undo(false).unwrap());
    sent(&raw, &mut play, &mut app, had);
    held.take(&raw, had);
    assert_eq!(held, on_disc);
    assert!(
        play.edits.raw.base.is_empty(),
        "the game has the file's again"
    );
}

/// A stroke on the full size sends that alone while it goes on, and all the
/// copies made of it at its end.
#[test]
fn a_stroke_s_smaller_copies_go_at_its_end() {
    let file = fixture::fixture_with_smaller_copies();
    let (_t, _game, raw, mut app, mut play, mut api) = paired_on("raw-copies-stroke", &file);
    play.apply_edits(&mut app, Apply::Send).unwrap();
    let tag = fixture::id(7);
    app.dispatch(Action::Bitmap(BitmapAction::Select { tag, image: 0 }));
    app.textures.brush.size = 64.0;
    app.textures.brush.hardness = 1.0;
    app.textures.fg = BLUE;
    let layer = LayerId::default();
    app.dispatch(Action::Bitmap(BitmapAction::StrokeBegin { tag, layer }));
    app.dispatch(Action::Bitmap(BitmapAction::StrokeTo { x: 4.0, y: 4.0 }));
    until(&mut play, &mut app, "the stroke so far", |p, _| {
        raw.calls("edit.batch").len() == 1 && idle(p)
    });
    let on_disc = Held::of(&file);
    let mut held = on_disc.clone();
    let had = held.take(&raw, 0);
    assert_eq!(
        held.painted(&on_disc),
        all_of(pixels(0, 0), 64).collect::<Vec<_>>()
    );

    app.dispatch(Action::Bitmap(BitmapAction::StrokeEnd));
    sent(&raw, &mut play, &mut app, had);
    let had = held.take(&raw, had);
    let whole = all_of(pixels(0, 0), WHOLE).chain(all_of(pixels(0, 1), HALF));
    let whole: Vec<_> = whole.chain(all_of(far(0), FAR)).collect();
    assert_eq!(held.painted(&on_disc), whole);

    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "bitmaps"}));
    sent(&raw, &mut play, &mut app, had);
    held.take(&raw, had);
    assert_eq!(held, on_disc);
}

/// Paint on a picture whose small copy for far away another has too leaves
/// that one: the other has not changed.
#[test]
fn a_small_copy_of_two_pictures_is_not_sent() {
    let file = fixture::fixture_with_smaller_copies();
    let mut map = map::Map::from_reader(std::io::Cursor::new(file.clone())).unwrap();
    let places = tags::low_detail_places(&mut map).unwrap();
    let second = fixture::COPIES_FAR_SIZE as u32;
    assert_eq!(
        places.into_iter().collect::<Vec<_>>(),
        [(0, 1), (second, 2)]
    );

    let (_t, _game, raw, mut app, mut play, mut api) = paired_on("raw-copy-shared", &file);
    play.apply_edits(&mut app, Apply::Send).unwrap();
    cover(&mut api, &mut app, 1);
    sent(&raw, &mut play, &mut app, 0);
    let on_disc = Held::of(&file);
    let mut held = on_disc.clone();
    held.take(&raw, 0);
    let painted = all_of(pixels(1, 0), WHOLE).chain(all_of(pixels(1, 1), HALF));
    assert_eq!(held.painted(&on_disc), painted.collect::<Vec<_>>());
}

/// A saved level has the paint in every copy of the picture, the one for far
/// away too. A picture that has that one with another has none after, and
/// the other keeps it.
#[test]
fn a_saved_level_has_the_paint_in_every_copy() {
    let file = fixture::fixture_with_smaller_copies();
    let t = Temp::new("copies-saved");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let map = t.0.join("example.map");
    std::fs::write(&map, &file).unwrap();
    app.dispatch(Action::OpenSource(map));
    let mut api = Api::new();
    cover(&mut api, &mut app, 0);
    cover(&mut api, &mut app, 1);
    let to = t.0.join("saved.map");
    app.dispatch(Action::SaveMapAs(to.clone()));
    assert!(to.is_file(), "{:?}", app.log().last());

    let on_disc = Held::of(&file);
    let saved = Held::of(&std::fs::read(&to).unwrap());
    let first = all_of(pixels(0, 0), WHOLE).chain(all_of(pixels(0, 1), HALF));
    let first = first.chain(all_of(far(0), FAR));
    let second = all_of(pixels(1, 0), WHOLE).chain(all_of(pixels(1, 1), HALF));
    assert_eq!(
        saved.painted(&on_disc),
        first.chain(second).collect::<Vec<_>>()
    );
    assert_eq!(saved.get(&far(1)), None);
    assert_eq!(saved.get(&far(2)), on_disc.get(&far(2)));
}
