//! An object everywhere the game shows it, still, for the Picture page
//! (docs/apps/studio/design/picture.md, "Everywhere it is seen"): a weapon in
//! your hands, in someone else's, on the ground, and by the copy that is
//! drawn from far away. Each says whether it wears the picture that is
//! painted, or has one of its own.

use assets::ResourceFiles;
use map::{FourCC, TagId};
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use scenario_edit::native_view::rest_nodes;
use scenario_edit::object_collision::resolve;
use tags::object::Context;

use super::held::{self, Standing};
use super::{UNIT_RIGHT_HAND, hold, player_hands, player_unit, string_at, tag_data, tag_ref, weapon_entry};
use super::{FIRST_PERSON_SIZE, WEAP_FIRST_PERSON, elements};
use crate::app::tag_browse::{AnyMap, ShownMap};

/// Where a thing is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Hands,
    Held,
    Ground,
    Far,
}

impl Way {
    pub(crate) const ALL: [Self; 4] = [Self::Hands, Self::Held, Self::Ground, Self::Far];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Hands => "hands",
            Self::Held => "held",
            Self::Ground => "ground",
            Self::Far => "far",
        }
    }

    pub(crate) fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.id() == id)
    }

    /// What its card is called; only a weapon is in anyone's hands.
    pub(crate) fn label(self, weapon: bool) -> &'static str {
        match self {
            Self::Hands => "In your hands",
            Self::Held => "Held by someone else",
            Self::Ground if weapon => "On the ground",
            Self::Ground => "As it stands",
            Self::Far => "From far",
        }
    }
}

/// Which picture a thing has where the one that is painted would be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wears {
    /// That one, on these of its materials.
    Same(Vec<u16>),
    /// One of its own, on these of its materials: its path and its size.
    Other { picture: String, size: [u32; 2], on: Vec<u16> },
    /// None that reads.
    Nothing,
}

/// The picture and which of its images each material has its colours from.
pub(crate) type Bases = Vec<(u16, TagId, usize)>;

/// The [`Bases`] of `piece`; `meta` is of its map.
pub(crate) fn bases(map: &mut AnyMap, meta: Option<&tags::object::Metadata>, piece: &Piece) -> Bases {
    let shaders = tags::model::material_shaders(map, piece.mode, meta).unwrap_or_default();
    let mut known: Vec<(TagId, Option<(TagId, usize)>)> = Vec::new();
    let all = materials(piece).into_iter().filter_map(|m| {
        let shader = *shaders.get(usize::from(m))?;
        let picture = known.iter().find(|(s, _)| *s == shader).map(|(_, p)| *p).unwrap_or_else(|| {
            let picture = preview::base_map_of(map, shader);
            known.push((shader, picture));
            picture
        });
        picture.map(|(picture, image)| (m, picture, image))
    });
    all.collect()
}

fn materials(piece: &Piece) -> Vec<u16> {
    let model = &piece.model.model;
    let mut drawn: Vec<u16> = model.draws.iter().chain(&model.transparents).map(|d| d.material).collect();
    drawn.sort_unstable();
    drawn.dedup();
    drawn
}

/// A thing as it is seen one way.
pub(crate) struct Stance {
    /// The thing itself, then who holds it.
    pub things: Vec<Standing>,
    /// Of each of them.
    pub bases: Vec<Bases>,
    pub wears: Wears,

    /// Why it is not just as in the game.
    pub lacks: Option<String>,
}

impl Stance {
    pub(crate) fn faces(&self) -> usize {
        self.things.first().map_or(0, |(piece, _)| piece.triangles())
    }

    /// The box round it and who holds it.
    pub(crate) fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let boxes = self.things.iter().filter_map(|(piece, nodes)| preview::posed_bounds(piece, nodes));
        boxes.reduce(|(lo, hi), (l, h)| (std::array::from_fn(|k| lo[k].min(l[k])), std::array::from_fn(|k| hi[k].max(h[k]))))
    }
}

/// An object, every way it is seen.
pub(crate) struct Seen {
    pub object: TagId,
    pub path: String,
    pub weapon: bool,
    /// Each way it can be seen, or why it cannot.
    pub ways: Vec<(Way, Result<Stance, String>)>,
    /// It has no model for whoever holds it: the one on the ground stands in.
    pub bare: bool,
    /// Who can hold it, by number and name, and who does.
    pub players: Vec<(usize, String)>,
    pub player: Option<usize>,
}

impl Seen {
    #[cfg(test)]
    pub(crate) fn way(&self, way: Way) -> Option<&Result<Stance, String>> {
        self.ways.iter().find(|(w, _)| *w == way).map(|(_, s)| s)
    }

    /// How many models and how many pictures it has among all of them.
    pub(crate) fn counts(&self) -> [usize; 2] {
        let there = || self.ways.iter().filter_map(|(_, s)| s.as_ref().ok());
        let mut models: Vec<TagId> = there().filter_map(|s| s.things.first()).map(|(piece, _)| piece.mode).collect();
        models.sort_unstable_by_key(|m| m.0);
        models.dedup();
        let mut others: Vec<&str> = there()
            .filter_map(|s| match &s.wears {
                Wears::Other { picture, .. } => Some(picture.as_str()),
                _ => None,
            })
            .collect();
        others.sort_unstable();
        others.dedup();
        let same = there().any(|s| matches!(s.wears, Wears::Same(_)));
        [models.len(), others.len() + usize::from(same)]
    }
}

/// A player's unit in words.
fn player_words(path: &str) -> String {
    let leaf = path.rsplit('\\').next().unwrap_or(path);
    let known = [("masterchief", "Spartan"), ("dervish", "Arbiter"), ("elite", "Elite")];
    let name = known.iter().find(|(part, _)| leaf.contains(part)).map(|(_, name)| (*name).to_owned());
    name.unwrap_or_else(|| leaf.replace('_', " "))
}

/// Whoever of a level's own holds a weapon is numbered from here on, after
/// the players.
pub(crate) const OTHERS: usize = 100;
const CHAR_UNIT: usize = 0xc;
const CHAR_WEAPONS: usize = 0xcc;
const CHAR_WEAPON_SIZE: usize = 0xcc;
const UNIT_WEAPONS: usize = 0x1c0;

/// A unit that is no player, in words.
fn unit_words(path: &str) -> String {
    let leaf = path.rsplit('\\').next().unwrap_or(path);
    let known = [("tartarus", "Tartarus"), ("masterchief", "Spartan"), ("dervish", "Arbiter")];
    let known = known.iter().find(|(part, _)| leaf.contains(part)).map(|(_, name)| (*name).to_owned());
    known.unwrap_or_else(|| {
        let words = leaf.replace('_', " ");
        let mut letters = words.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    })
}

/// The units of the level that are given `weapon`: its characters by what
/// they fight with, and bodies that carry it. Each of a name once.
fn others(ctx: &Context, weapon: TagId) -> Vec<(TagId, String)> {
    let gives = |data: &[u8], at: usize, stride: usize, tag: usize| elements(ctx, data, at, stride).iter().any(|e| tag_ref(e, tag) == Some(weapon));
    let mut all: Vec<(TagId, String)> = Vec::new();
    for tag in ctx.catalog.tags.values() {
        let Some(data) = tag_data(ctx, tag.id) else { continue };
        let unit = match &tag.group.0 {
            b"char" if gives(data, CHAR_WEAPONS, CHAR_WEAPON_SIZE, 4) => tag_ref(data, CHAR_UNIT),
            b"bipd" if gives(data, UNIT_WEAPONS, 8, 0) => Some(tag.id),
            _ => None,
        };
        let Some(unit) = unit.and_then(|id| ctx.catalog.get(id)).filter(|t| t.group == FourCC(*b"bipd")) else { continue };
        all.push((unit.id, unit_words(unit.name.as_deref().unwrap_or("Someone"))));
    }
    all.sort_by(|(a, x), (b, y)| (x, a.0).cmp(&(y, b.0)));
    all.dedup_by(|a, b| a.1 == b.1);
    all
}

/// The render models that weapons of `ctx` have in their holder's hands,
/// each once, with its weapon.
pub(crate) fn in_hands(ctx: &Context) -> Vec<(TagId, TagId)> {
    let mut all = Vec::new();
    for tag in ctx.catalog.tags.values().filter(|t| t.group == FourCC(*b"weap")) {
        let Some(data) = tag_data(ctx, tag.id) else { continue };
        let models = elements(ctx, data, WEAP_FIRST_PERSON, FIRST_PERSON_SIZE);
        all.extend(models.iter().filter_map(|e| Some((tag_ref(e, 0)?, tag.id))));
    }
    all.sort_unstable_by_key(|(mode, weapon)| (mode.0, weapon.0));
    all.dedup_by_key(|(mode, _)| mode.0);
    all
}

/// The weapon of `ctx` that has the render model `mode` in its holder's
/// hands.
fn weapon_with(ctx: &Context, mode: TagId) -> Option<TagId> {
    in_hands(ctx).into_iter().find(|(held, _)| *held == mode).map(|(_, weapon)| weapon)
}

/// Said of a weapon that is made for nobody's hands.
const BARE: &str = "No arms or pose";

struct Reader<'a> {
    map: &'a mut AnyMap,
    files: &'a mut ResourceFiles,
    ctx: &'a Context,
    /// The picture that is painted.
    picture: TagId,
}

impl Reader<'_> {
    fn wears(&mut self, piece: &Piece, bases: &Bases) -> Wears {
        let Ok(shaders) = tags::model::material_shaders(self.map, piece.mode, Some(&self.ctx.meta)) else { return Wears::Nothing };
        let shaders: Vec<(u16, TagId)> = materials(piece).into_iter().filter_map(|m| Some((m, *shaders.get(usize::from(m))?))).collect();
        let ours: Vec<u16> = shaders
            .iter()
            .filter(|(_, shader)| native_render::load::shader_bitmaps(self.map, *shader).is_ok_and(|(_, all)| all.contains(&self.picture)))
            .map(|(m, _)| *m)
            .collect();
        if !ours.is_empty() {
            return Wears::Same(ours);
        }
        let own = bases.iter().find_map(|(_, picture, image)| {
            let name = self.ctx.catalog.get(*picture)?.name.clone()?;
            let is = tags::Image::read(self.map, *picture, *image).ok()?;
            let on = bases.iter().filter(|(_, p, i)| (p, i) == (picture, image)).map(|(m, ..)| *m);
            Some(Wears::Other { picture: name, size: [u32::from(is.dimensions[0]), u32::from(is.dimensions[1])], on: on.collect() })
        });
        own.unwrap_or(Wears::Nothing)
    }

    fn stance(&mut self, things: Vec<Standing>, lacks: Option<String>) -> Stance {
        let bases: Vec<Bases> = things.iter().map(|(piece, _)| bases(self.map, Some(&self.ctx.meta), piece)).collect();
        let first = things.first().zip(bases.first());
        let wears = first.map_or(Wears::Nothing, |((piece, _), bases)| self.wears(piece, bases));
        Stance { things, bases, wears, lacks }
    }

    /// `gun` where a first-person model would be, nobody's arms round it.
    fn bare(&mut self, gun: &Piece) -> Stance {
        let nodes = rest_nodes(&gun.model.model, &Matrix::IDENTITY);
        self.stance(vec![(gun.clone(), nodes)], Some(BARE.to_owned()))
    }

    /// The first-person model, in the hands of `player`.
    fn hands(&mut self, path: &str, player: Option<usize>) -> Result<Stance, String> {
        let held = held::read_as(self.map, self.files, self.ctx, path, player)?;
        let lacks = held.lacks;
        let things = std::iter::once(held.gun).chain(held.hands).collect();
        Ok(self.stance(things, lacks))
    }

    /// `gun` in the hand of `unit`.
    fn held(&mut self, weapon: TagId, gun: &Piece, unit: Option<TagId>) -> Result<Stance, String> {
        let ctx = self.ctx;
        let unit = unit.ok_or("This level has no one to hold it")?;
        let body = preview::object(self.map, ctx, self.files, unit, None).map_err(|e| format!("Who holds it does not read: {e}"))?;
        let (definition, model) = resolve(ctx, unit).map_err(|e| e.to_string())?;
        let hand = tag_data(ctx, definition).and_then(|d| string_at(ctx, d, UNIT_RIGHT_HAND));
        let markers = preview::markers(ctx, body.mode)?;
        let marker = markers.iter().find(|m| hand.as_ref() == Some(&m.name)).ok_or("Who holds it has no hand for a weapon")?;
        let graph = model.and_then(|m| m.animation.map(|a| a.id)).filter(|id| *id != TagId::NULL);
        let files = &mut *self.files;
        let posed = hold::labels(ctx, weapon).and_then(|(class, kind)| {
            let graph = graph.ok_or("who holds it has no animations")?;
            hold::sample(ctx, files, graph, &class, &kind, &body).map_err(|r| match r {
                hold::Refused::NoClip(why) | hold::Refused::Fails(why) => why,
            })
        });
        let (nodes, lacks) = match posed {
            Ok(posed) => (posed.nodes, None),
            Err(why) => (rest_nodes(&body.model.model, &Matrix::IDENTITY), Some(format!("It is not held as in the game: {why}"))),
        };
        let at = preview::posed_marker_frame(marker, &nodes);
        let gun_nodes = rest_nodes(&gun.model.model, &at);
        Ok(self.stance(vec![(gun.clone(), gun_nodes), (body, nodes)], lacks))
    }

    fn far(&mut self, near: &Piece) -> Result<Stance, String> {
        let far = preview::from_far(self.map, self.files, near.mode, &near.picked)?;
        let mut piece = far.ok_or("It is drawn from near and from far by the same model")?;
        // It is drawn as the object that wears it.
        piece.model.object = near.model.object;
        let nodes = rest_nodes(&piece.model.model, &Matrix::IDENTITY);
        Ok(self.stance(vec![(piece, nodes)], None))
    }
}

/// The object `of` of `map` every way it is seen, with `picture` (a `bitm`
/// tag's path) as what is painted; `of` is a render model too, which stands
/// for the weapon that has it in its holder's hands. It opens the map, so it
/// is for a worker.
pub(crate) fn read(map: ShownMap, of: TagId, picture: &str, player: Option<usize>) -> Result<Seen, String> {
    let (mut map, mut files) = map.open()?;
    let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
    let group = |id: TagId| ctx.catalog.get(id).map(|t| t.group);
    let object = if group(of) == Some(FourCC(*b"mode")) { weapon_with(&ctx, of).ok_or("No object of this level has this model")? } else { of };
    let path = ctx.catalog.get(object).and_then(|t| t.name.clone()).ok_or("This level has it no more")?;
    let same = |name: &str| name.eq_ignore_ascii_case(picture);
    let found = ctx.catalog.tags.values().find(|t| t.group == FourCC(*b"bitm") && t.name.as_deref().is_some_and(same));
    let picture = found.ok_or("This level has no such picture")?.id;
    let weapon = group(object) == Some(FourCC(*b"weap"));

    let mut players: Vec<(usize, String)> = Vec::new();
    if weapon {
        let has = tag_data(&ctx, object).map_or_else(Vec::new, |data| held::players(&ctx, data));
        for p in has {
            let unit = player_unit(&ctx, p).or(player_hands(&ctx, p)).and_then(|id| ctx.catalog.get(id)?.name.as_deref());
            let words = unit.map_or_else(|| format!("Player {}", weapon_entry(p) + 1), player_words);
            if !players.iter().any(|(_, w)| *w == words) {
                players.push((p, words));
            }
        }
    }
    // Only a player has hands of its own to see it in.
    let bare = weapon && players.is_empty();
    let hands = players.first().map(|(n, _)| *n);
    let others = if weapon { others(&ctx, object) } else { Vec::new() };
    let named: Vec<String> = players.iter().map(|(_, w)| w.clone()).collect();
    let more = others.iter().enumerate().filter(|(_, (_, words))| !named.contains(words));
    players.extend(more.map(|(n, (_, words))| (OTHERS + n, words.clone())));
    let known = |p: &usize| players.iter().any(|(n, _)| n == p);
    let player = player.filter(known).or(players.first().map(|(n, _)| *n));
    let hands = player.filter(|p| *p < OTHERS).or(hands);
    let unit = match player.unwrap_or_default() {
        p if p >= OTHERS => others.get(p - OTHERS).map(|(unit, _)| *unit),
        p => player_unit(&ctx, p),
    };

    let near = preview::object(&mut map, &ctx, &mut files, object, None);
    let mut reader = Reader { map: &mut map, files: &mut files, ctx: &ctx, picture };
    let mut ways = Vec::new();
    if weapon {
        let gun = near.as_ref().map_err(Clone::clone);
        let seen = if bare { gun.clone().map(|gun| reader.bare(gun)) } else { reader.hands(&path, hands) };
        ways.push((Way::Hands, seen));
        ways.push((Way::Held, gun.and_then(|gun| reader.held(object, gun, unit))));
    }
    let far = near.as_ref().map_err(Clone::clone).and_then(|near| reader.far(near));
    let ground = near.map(|piece| {
        let nodes = rest_nodes(&piece.model.model, &Matrix::IDENTITY);
        reader.stance(vec![(piece, nodes)], None)
    });
    ways.push((Way::Ground, ground));
    ways.push((Way::Far, far));
    Ok(Seen { object, path, weapon, ways, bare, players, player })
}

#[cfg(test)]
mod tests {
    use scenario_edit::MapSource;

    use super::*;

    /// The kit's weapon held in its own model, in a level with nobody in it.
    #[test]
    fn a_weapon_is_read_every_way_it_is_seen_and_what_is_missing_is_said() {
        let dir = std::env::temp_dir().join(format!("h2s-seen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("court.map");
        std::fs::write(&path, crate::api::models::tests::with_first_person()).unwrap();
        let map = || ShownMap::of(MapSource::file(&path));
        let ctx = {
            let (mut map, _) = map().open().unwrap();
            Context::read(&mut map).unwrap()
        };
        let tag = |group: &[u8; 4], end: &str| {
            let all = ctx.catalog.tags.values().filter(|t| t.group == FourCC(*group));
            all.filter(|t| t.name.as_deref().is_some_and(|n| n.ends_with(end))).map(|t| (t.id, t.name.clone().unwrap())).next().unwrap()
        };
        let (weapon, name) = tag(b"weap", "pogo_unsc");
        // Its own picture is one its material names.
        let near = {
            let (mut map, mut files) = map().open().unwrap();
            preview::object(&mut map, &ctx, &mut files, weapon, None).unwrap()
        };
        let own = {
            let (mut map, _) = map().open().unwrap();
            let shaders = tags::model::material_shaders(&mut map, near.mode, Some(&ctx.meta)).unwrap();
            let (picture, _) = shaders.iter().find_map(|s| preview::base_map_of(&mut map, *s)).unwrap();
            ctx.catalog.get(picture).unwrap().name.clone().unwrap()
        };
        let seen = read(map(), weapon, &own, None).unwrap();
        assert_eq!((seen.path.as_str(), seen.weapon), (name.as_str(), true));
        assert_eq!(seen.ways.iter().map(|(w, _)| *w).collect::<Vec<_>>(), Way::ALL);
        let ground = seen.way(Way::Ground).unwrap().as_ref().unwrap();
        assert!(matches!(&ground.wears, Wears::Same(on) if !on.is_empty()), "{:?}", ground.wears);
        assert_eq!(ground.faces(), near.triangles());
        assert!(ground.bounds().is_some());
        let hands = seen.way(Way::Hands).unwrap().as_ref().unwrap();
        assert!(matches!(hands.wears, Wears::Same(_)));
        assert!(hands.lacks.is_some(), "the level has no hands");
        // Nobody is here to hold it, and it has one model for near and far.
        assert!(seen.way(Way::Held).unwrap().is_err());
        assert!(seen.way(Way::Far).unwrap().is_err());
        assert_eq!(seen.counts(), [1, 1]);

        // Its first-person model stands for it, and with another picture
        // painted it wears its own.
        let other = ctx.catalog.tags.values().filter(|t| t.group == FourCC(*b"bitm"));
        let other = other.filter_map(|t| t.name.clone()).find(|n| n.contains("linear_corner_fade")).unwrap();
        let seen = read(map(), near.mode, &other, Some(9)).unwrap();
        assert_eq!(seen.object, weapon);
        let ground = seen.way(Way::Ground).unwrap().as_ref().unwrap();
        assert!(matches!(&ground.wears, Wears::Other { picture, .. } if *picture == own), "{:?}", ground.wears);
        assert!(read(map(), weapon, "no such", None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A weapon the level gives to one of its own, made for nobody's hands.
    #[test]
    fn a_weapon_with_no_arms_is_seen_as_it_lies_and_held_by_who_has_it() {
        let dir = std::env::temp_dir().join(format!("h2s-seen-bare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("court.map");
        std::fs::write(&path, crate::api::models::tests::with_a_holder()).unwrap();
        let map = || ShownMap::of(MapSource::file(&path));
        let ctx = Context::read(&mut map().open().unwrap().0).unwrap();
        let name = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
        let weapon = ctx.catalog.tags.values().find(|t| t.group == FourCC(*b"weap") && t.name.as_deref() == Some(name)).unwrap().id;
        let units = others(&ctx, weapon);
        assert_eq!(units.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>(), ["Tartarus"], "a character and a body of one name are one");

        let seen = read(map(), weapon, name, None).unwrap();
        assert!(seen.bare);
        assert_eq!((seen.players.clone(), seen.player), (vec![(OTHERS, "Tartarus".to_owned())], Some(OTHERS)));
        let [hands, ground] = [Way::Hands, Way::Ground].map(|w| seen.way(w).unwrap().as_ref().unwrap());
        assert_eq!((hands.lacks.as_deref(), hands.faces()), (Some(BARE), ground.faces()));
        assert_eq!((&hands.wears, hands.things.len()), (&ground.wears, 1));
        // He is there, but nothing of him reads.
        let why = seen.way(Way::Held).unwrap().as_ref().err().unwrap();
        assert!(why.starts_with("Who holds it"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn who_holds_it_is_named_in_words() {
        assert_eq!(unit_words(r"objects\characters\brute\brute_tartarus"), "Tartarus");
        assert_eq!(unit_words(r"objects\characters\elite\elite_honor_guard"), "Elite honor guard");
        assert_eq!(player_words(r"objects\characters\masterchief\masterchief_mp"), "Spartan");
        assert_eq!(player_words(r"objects\characters\dervish\dervish"), "Arbiter");
        assert_eq!(player_words(r"objects\characters\marine\marine_female"), "marine female");
    }
}
