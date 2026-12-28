//! Everywhere a thing that wears the picture is seen
//! (docs/apps/studio/design/picture.md, "Everywhere it is seen"): each way
//! read once ([`crate::app::in_hands::seen`]), drawn small with the picture as
//! it is painted, and one of them on the page to paint on.

use std::collections::HashMap;
use std::sync::Arc;

use map::TagId;
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview;

use super::{App, GraphKey, Mode, Painted, Role, Subject, Texels, User, Worn, render_in, shading};
use crate::app::in_hands::held::Standing;
use crate::app::in_hands::seen::{self, Bases, OTHERS, Seen, Stance, Way, Wears};
use crate::app::art_reads::Got;
use crate::app::map_pack::Picture;
use crate::app::model_view::Orbit;

/// How wide a player sees, across.
const SIGHT: f32 = 70.0;
/// The materials of whoever holds a thing are numbered from here on, so none
/// of them is taken for the thing's own.
const HOLDER: u16 = 0x1000;
/// How much more than the thing is in sight when someone else holds it: who
/// does is seen round it.
const ROOM: f32 = 1.5;

/// The level, the picture, the object that wears it and who holds it.
type WaysKey = (GraphKey, String, TagId, Option<usize>);

/// An object everywhere it is seen, ready to draw.
pub(crate) struct Ways {
    pub object: TagId,
    pub path: String,
    /// It is a weapon, so it is in hands too.
    pub weapon: bool,
    /// How many models and how many pictures it has among them.
    pub counts: [usize; 2],
    /// It has no model for whoever holds it, nor arms nor a pose.
    pub bare: bool,
    /// Who can hold it, by number and name, and who does.
    pub players: Vec<(usize, String)>,
    pub player: Option<usize>,
    /// Each, or why it is not seen that way.
    pub each: Vec<(Way, Result<Sight, String>)>,
}

/// It as it is seen one way.
pub(crate) struct Sight {
    pub faces: usize,
    pub wears: Wears,

    /// Why it is not just as in the game.
    pub lacks: Option<String>,
    /// The box round it and who holds it.
    all: ([f32; 3], [f32; 3]),
    pub(super) worn: Arc<Worn>,
}

/// A small picture of one way, and what it was drawn from.
pub(super) struct Card {
    of: (Arc<Ways>, Way),
    changes: u64,
    others: Vec<Painted>,
    mode: Mode,
    size: [u32; 2],
    picture: Arc<Picture>,
}

/// What the page keeps of them (`BitmapPreview::ways`).
#[derive(Default)]
pub(super) struct Kept {
    pub(super) read: Option<(WaysKey, Got<Arc<Ways>>)>,
    cards: Vec<Card>,
}

/// `piece`'s places and the way each looks, as `nodes` stand.
fn posed((piece, nodes): &Standing) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let model = &piece.model.model;
    let each = model.vertices.iter().map(|v| {
        let at = model.skin(v, nodes);
        // The end of its normal moves with it.
        let mut end = *v;
        end.position = std::array::from_fn(|k| v.position[k] + v.normal[k]);
        let facing = geometry::sub(model.skin(&end, nodes), at);
        (at, geometry::normalize(facing))
    });
    each.unzip()
}

impl Worn {
    /// `things` as they stand, each with where its colours are from. The
    /// first is the one that wears the picture, on its materials `painted`.
    pub(super) fn standing(
        things: &[Standing],
        bases: &[Bases],
        painted: Vec<u16>,
    ) -> Option<Self> {
        let mut all: Option<Self> = None;
        for (n, thing) in things.iter().enumerate() {
            let bases = bases.get(n).cloned().unwrap_or_default();
            let mut one = Self::of_piece(&thing.0, Vec::new(), bases);
            (one.mesh.positions, one.mesh.normals) = posed(thing);
            one.stood
                .iter_mut()
                .for_each(|s| s.nodes = Some(thing.1.clone()));
            let Some(whole) = &mut all else {
                one.mesh.front = one.mesh.bounds();
                one.painted.clone_from(&painted);
                all = Some(one);
                continue;
            };
            let from = whole.mesh.positions.len() as u32;
            let by = HOLDER * n as u16;
            whole.mesh.positions.extend(one.mesh.positions);
            whole.mesh.normals.extend(one.mesh.normals);
            whole.mesh.uvs.extend(one.mesh.uvs);
            whole.mesh.clear.extend(one.mesh.clear.iter().map(|m| m | by));
            let triangles = one.mesh.triangles.into_iter();
            whole
                .mesh
                .triangles
                .extend(triangles.map(|(t, m)| (t.map(|i| i + from), m.map(|m| m | by))));
            whole
                .others
                .extend(one.others.into_iter().map(|(m, i)| (m | by, i)));
            let bases = one.bases.into_iter();
            whole.bases.extend(bases.map(|(m, p, i)| (m | by, p, i)));
            whole.stood.extend(one.stood);
        }
        all.filter(|w| !w.mesh.triangles.is_empty())
    }
}

impl Sight {
    fn of(way: Way, stance: &Stance) -> Result<Self, String> {
        let painted = match &stance.wears {
            Wears::Same(on) => on.clone(),
            _ => Vec::new(),
        };
        let nothing = || "Its model has no faces".to_owned();
        let mut worn =
            Worn::standing(&stance.things, &stance.bases, painted).ok_or_else(nothing)?;
        if way == Way::Far {
            // The game's picture of it would be the near one's.
            worn.stood.clear();
        }
        Ok(Self {
            faces: stance.faces(),
            wears: stance.wears.clone(),

            lacks: stance.lacks.clone(),
            all: stance.bounds().ok_or_else(nothing)?,
            worn: Arc::new(worn),
        })
    }

    /// Where its small picture is taken from: your own eyes for what is in
    /// your hands.
    pub(super) fn camera(&self, way: Way, size: [u32; 2]) -> Camera {
        if way == Way::Hands {
            return preview::first_person_camera(SIGHT.to_radians(), size);
        }
        Orbit::default().camera(self.all, size)
    }
}

impl Ways {
    fn of(seen: Seen) -> Self {
        let counts = seen.counts();
        let each = seen
            .ways
            .into_iter()
            .map(|(way, stance)| (way, stance.and_then(|s| Sight::of(way, &s))));
        Self {
            object: seen.object,
            path: seen.path,
            weapon: seen.weapon,
            counts,
            bare: seen.bare,
            players: seen.players,
            player: seen.player,
            each: each.collect(),
        }
    }

    /// What `way` is called: who holds it by name when it is not a player.
    pub(crate) fn title(&self, way: Way) -> String {
        let who = self.player.filter(|p| way == Way::Held && *p >= OTHERS);
        let who = who.and_then(|p| self.players.iter().find(|(n, _)| *n == p));
        who.map_or_else(
            || way.label(self.weapon).to_owned(),
            |(_, name)| format!("Held by {name}"),
        )
    }

    /// Where in the object's tag what it lacks to be seen `way` is set up.
    pub(crate) fn set_up(&self, way: Way) -> Option<&'static str> {
        (self.bare && way == Way::Hands).then_some("first_person")
    }

    pub(crate) fn way(&self, way: Way) -> Result<&Sight, String> {
        let is = self.each.iter().find(|(w, _)| *w == way);
        let (_, sight) = is.ok_or("Only a weapon is seen in anyone's hands")?;
        sight.as_ref().map_err(Clone::clone)
    }
}

/// How the page looks at a thing that is seen `way`: from behind it in your
/// hands, from beside it anywhere else.
pub(crate) fn looks(way: Way) -> Orbit {
    match way {
        Way::Hands => Orbit {
            yaw: std::f32::consts::PI,
            pitch: 0.2,
            zoom: 1.0,
            on: None,
            moved: [0.0; 3],
            held: None,
        },
        Way::Held => Orbit {
            zoom: ROOM,
            ..Orbit::default()
        },
        Way::Ground | Way::Far => Orbit::default(),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The object whose ways are shown: the one the picture is on, or else
    /// the first that wears it.
    fn bitmap_ways_of(&self, users: &[User]) -> Option<User> {
        let subject = self.bitmap_preview_subject(users);
        let on = users.iter().find(|u| subject == Subject::User(u.key()));
        let on = on.filter(|u| u.surface.is_none());
        on.or_else(|| users.iter().find(|u| u.surface.is_none()))
            .cloned()
    }

    /// All that wears the picture in front, once that is read.
    pub(crate) fn bitmap_users_there(&self) -> Option<&[User]> {
        let tag = self.pixels.tag.as_deref()?;
        let (_, users) = self.bitmap_preview.users.as_ref()?;
        let known = self.bitmap_preview_users_known(tag);
        users.as_deref().ok().filter(|_| known)
    }

    /// Whether an object wears the picture in front, as far as is read yet.
    pub(crate) fn bitmap_has_ways(&self) -> bool {
        let users = self.bitmap_users_there().unwrap_or_default();
        users.iter().any(|u| u.surface.is_none())
    }

    /// The way the thing on the page is seen: the one that was picked, or
    /// what its own model is.
    pub(crate) fn bitmap_way(&self, users: &[User]) -> Option<Way> {
        let subject = self.bitmap_preview_subject(users);
        let on = users
            .iter()
            .find(|u| subject == Subject::User(u.key()))
            .filter(|u| u.surface.is_none())?;
        let own = if on.tag == on.mode {
            Way::Hands
        } else {
            Way::Ground
        };
        Some(self.bitmap_preview.way.unwrap_or(own))
    }

    fn ways_job(
        &self,
        tag: &str,
        user: &User,
    ) -> (
        WaysKey,
        Result<impl FnOnce() -> Got<Arc<Ways>> + Send + 'static + use<>, String>,
    ) {
        let player = self.bitmap_preview.player;
        let key = (
            self.anim_graph_key(TagId::NULL),
            tag.to_owned(),
            user.tag,
            player,
        );
        let of = user.tag;
        let path = tag
            .split_once(':')
            .map_or(tag, |(_, p)| p)
            .replace('/', "\\");
        let job = self
            .shown_map()
            .map(|map| move || seen::read(map, of, &path, player).map(|s| Arc::new(Ways::of(s))));
        (key, job)
    }

    /// The object that wears the picture in front, everywhere it is seen,
    /// once it is read on a worker.
    pub(crate) fn bitmap_ways(&mut self) -> Option<Got<Arc<Ways>>> {
        let Some(tag) = self.pixels.tag.clone() else {
            return Some(Err("no picture is open".to_owned()));
        };
        if self.bitmap_users_wait(&tag) {
            return None;
        }
        let users = self.bitmap_users(&tag).unwrap_or_default();
        let Some(user) = self.bitmap_ways_of(&users) else {
            return Some(Err(NONE.to_owned()));
        };
        let (key, job) = self.ways_job(&tag, &user);
        if let Some((k, ways)) = &self.bitmap_preview.ways.read
            && *k == key
        {
            return Some(ways.clone());
        }
        let want = (tag, key.2, key.3);
        let ways = self.art_read(&want, |art| &mut art.ways, |_| job)?;
        self.keep_ways(key, ways.clone());
        Some(ways)
    }

    /// [`App::bitmap_ways`] read here and now, for a call that answers at
    /// once.
    pub(crate) fn bitmap_ways_now(&mut self) -> Got<Arc<Ways>> {
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let users = self.bitmap_users(&tag)?;
        let user = self.bitmap_ways_of(&users).ok_or(NONE)?;
        let (key, job) = self.ways_job(&tag, &user);
        if let Some((k, ways)) = &self.bitmap_preview.ways.read
            && *k == key
        {
            return ways.clone();
        }
        let ways = job.and_then(|job| job());
        self.keep_ways(key, ways.clone());
        ways
    }

    fn keep_ways(&mut self, key: WaysKey, ways: Got<Arc<Ways>>) {
        let kept = &mut self.bitmap_preview.ways;
        // The small pictures it had stay until the new ones are drawn.
        if kept
            .read
            .as_ref()
            .is_none_or(|(k, _)| (&k.1, k.2) != (&key.1, key.2))
        {
            kept.cards.clear();
        }
        kept.read = Some((key, ways));
    }

    /// Has the thing that wears the picture on the page as it is seen `way`,
    /// to paint on.
    pub(crate) fn bitmap_see(&mut self, way: Way) -> Result<(), String> {
        let ways = self.bitmap_ways_now()?;
        ways.way(way)?;
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let users = self.bitmap_users(&tag)?;
        let user = self.bitmap_ways_of(&users).ok_or(NONE)?;
        let subject = Subject::User(user.key());
        if self.bitmap_preview_subject(&users) != subject {
            self.bitmap_preview.pick(&tag, subject);
        }
        self.bitmap_preview.way = Some(way);
        self.bitmap_preview.orbit = looks(way);
        Ok(())
    }

    /// Who holds it, by a number of [`Ways::players`].
    pub(crate) fn bitmap_held_by(&mut self, player: usize) {
        self.bitmap_preview.player = Some(player);
    }

    /// The small picture of each way of `ways`, `size` large. At most `most`
    /// that are not as the picture in front is now are drawn again, those
    /// that are the furthest behind first, and the others stay as they were.
    /// Those in `but` are drawn some other way. And whether all are as they
    /// should be.
    pub(crate) fn bitmap_cards(
        &mut self,
        ways: &Arc<Ways>,
        size: [u32; 2],
        most: usize,
        but: &[Way],
    ) -> Result<(Vec<(Way, Arc<Picture>)>, bool), String> {
        let now = self.pixels.canvas().ok_or("no picture is open")?;
        self.bitmap_preview.follow(now);
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let (role, _) = self.bitmap_role(&tag);
        let each = ways.each.iter();
        let each = each.filter_map(|(way, s)| Some((*way, self.painted(&s.as_ref().ok()?.worn))));
        let painted: Vec<(Way, Vec<Painted>)> = each.collect();
        let others_of = |way: Way| painted.iter().find(|(w, _)| *w == way).map(|(_, p)| p);
        let over = self.painted_over(painted.iter().flat_map(|(_, p)| p));
        let preview = &mut self.bitmap_preview;
        let (changes, mode) = (preview.changes, preview.mode);
        let (now, rgba) = preview.flat.as_ref().ok_or("no picture is open")?;
        let bitmap = Texels {
            width: now.width(),
            height: now.height(),
            rgba,
        };
        let cards = &mut preview.ways.cards;
        cards.retain(|c| ways.way(c.of.1).is_ok());
        let is_now = |c: &Card| {
            Arc::ptr_eq(&c.of.0, ways) && (c.changes, c.mode, c.size) == (changes, mode, size)
        };
        // A picture of its own is not drawn again for a stroke.
        let still = |c: &Card, sight: &Sight| {
            !matches!(sight.wears, Wears::Same(_))
                && Arc::ptr_eq(&c.of.0, ways)
                && c.mode == mode
                && c.size[0] >= size[0]
                && c.size[1] >= size[1]
        };
        let held = |c: &Card, sight: &Sight| {
            others_of(c.of.1) == Some(&c.others) && (is_now(c) || still(c, sight))
        };
        let mut behind: Vec<(u64, Way)> = Vec::new();
        for (way, sight) in ways.each.iter().filter(|(way, _)| !but.contains(way)) {
            let Ok(sight) = sight else { continue };
            match cards.iter().find(|c| c.of.1 == *way) {
                Some(card) if held(card, sight) => {}
                Some(card) => behind.push((card.changes + 1, *way)),
                None => behind.push((0, *way)),
            }
        }
        behind.sort_by_key(|(when, _)| *when);
        let whole = behind.len() <= most;
        for (_, way) in behind.into_iter().take(most) {
            let sight = ways.way(way)?;
            let camera = sight.camera(way, size);
            let picture = taken(&sight.worn, (mode, &role), bitmap, &over, camera, size);
            cards.retain(|c| c.of.1 != way);
            cards.push(Card {
                of: (ways.clone(), way),
                changes,
                others: others_of(way).cloned().unwrap_or_default(),
                mode,
                size,
                picture,
            });
        }
        let order = ways
            .each
            .iter()
            .filter_map(|(way, _)| cards.iter().find(|c| c.of.1 == *way));
        Ok((order.map(|c| (c.of.1, c.picture.clone())).collect(), whole))
    }
}

/// `worn` with the picture `bitmap` on it, `role` in its material, and those
/// of its others in `over` as they are painted, drawn on the CPU.
pub(super) fn taken(
    worn: &Worn,
    (mode, role): (Mode, &Role),
    bitmap: Texels<'_>,
    over: &HashMap<(TagId, usize), Arc<Picture>>,
    camera: Camera,
    size: [u32; 2],
) -> Arc<Picture> {
    let (mesh, painted, camera) = (&worn.mesh, &worn.painted, Some(camera));
    let others = worn.others(over);
    let drawn = match mode {
        Mode::Mapping => render_in(mesh, painted, bitmap, &others, None, camera, size),
        Mode::Shaded => shading::render_shaded(mesh, painted, role, bitmap, &others, camera, size),
    };
    Arc::new(Picture {
        width: drawn.canvas.width,
        height: drawn.canvas.height,
        rgba: drawn.canvas.rgba,
    })
}

/// Said when nothing but the level's own surfaces wears it, or nothing does.
pub(crate) const NONE: &str = "No object of this level wears it";

#[cfg(test)]
mod tests {
    use scenario_edit::MapSource;

    use super::*;
    use crate::app::tag_browse::ShownMap;

    /// Whoever holds a thing may wear the very same model: its faces take no
    /// paint, and what is looked at is the thing.
    #[test]
    fn who_holds_a_thing_is_beside_it_and_not_a_part_of_it() {
        let dir = std::env::temp_dir().join(format!("h2s-ways-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("court.map");
        std::fs::write(&path, crate::api::models::tests::with_first_person()).unwrap();
        let map = || ShownMap::of(MapSource::file(&path));
        let name = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
        let ctx = tags::object::Context::read(&mut map().open().unwrap().0).unwrap();
        let weapons = ctx.catalog.tags.values();
        let mut weapons =
            weapons.filter(|t| t.group.0 == *b"weap" && t.name.as_deref() == Some(name));
        let weapon = weapons.next().unwrap().id;

        let mut seen = seen::read(map(), weapon, name, None).unwrap();
        let at = seen
            .ways
            .iter()
            .position(|(w, _)| *w == Way::Ground)
            .unwrap();
        let ground = seen.ways.remove(at).1.unwrap();
        let Wears::Same(painted) = &ground.wears else {
            panic!("{:?}", ground.wears)
        };
        let (piece, nodes) = &ground.things[0];
        let far = nodes.iter().map(|n| {
            let mut n = *n;
            n.position[2] += 10.0;
            n
        });
        let holder = (piece.clone(), far.collect());
        let alone = Worn::standing(&ground.things, &ground.bases, painted.clone()).unwrap();
        let bases = [ground.bases[0].clone(), ground.bases[0].clone()];
        let both = [ground.things[0].clone(), holder];
        let both = Worn::standing(&both, &bases, painted.clone()).unwrap();
        assert_eq!(both.mesh.triangles.len(), 2 * alone.mesh.triangles.len());
        assert_eq!(both.mesh.bounds(), alone.mesh.bounds());
        let wears = |w: &Worn| {
            let each = w.mesh.triangles.iter();
            each.filter(|(_, m)| m.is_some_and(|m| w.painted.contains(&m)))
                .count()
        };
        assert_eq!(wears(&both), wears(&alone));
        // The game has each stand as it does here.
        let nodes = |w: &Worn| w.stood.iter().map(|s| s.nodes.clone()).collect::<Vec<_>>();
        assert_eq!(nodes(&alone), [Some(ground.things[0].1.clone())]);
        assert_eq!(nodes(&both).len(), 2);
        assert_ne!(nodes(&both)[0], nodes(&both)[1]);
        assert_eq!(both.others.len(), 2 * alone.others.len());
        assert!(!alone.bases.is_empty() && both.bases.len() == 2 * alone.bases.len());
        // It stands ten off, and looks the way it did.
        let n = alone.mesh.positions.len();
        assert!((both.mesh.positions[n][2] - both.mesh.positions[0][2] - 10.0).abs() < 1e-3);
        let turned = geometry::sub(both.mesh.normals[n], both.mesh.normals[0]);
        assert!(geometry::dot(turned, turned) < 1e-3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
