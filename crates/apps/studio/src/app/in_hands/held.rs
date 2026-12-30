//! A weapon as the game holds it in the first person: the gun and the hands
//! round it, still, for the VR page's Hold view
//! (docs/apps/studio/design/vr.md, "Weapons").

use assets::ResourceFiles;
use map::FourCC;
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use scenario_edit::native_view::{invert, rest_nodes};
use tags::object::Context;

use super::fp_pose::Frame;
use super::{FIRST_PERSON_SIZE, WEAP_FIRST_PERSON, elements, fp_pose, player_count, player_hands, tag_data, tag_ref, weapon_entry};
use crate::app::tag_browse::{AnyMap, ShownMap};

/// The clips a weapon rests in, the first of them the graph has.
const IDLE: [&str; 3] = ["first_person:idle", "first_person:idle:var0", "first_person:idle:var1"];
/// The players whose hands are drawn, the first the map has: a
/// multiplayer's Chief, then the campaign's.
const PLAYERS: [usize; 2] = [2, 0];
const LEFT_HAND: &str = "l_hand";
/// The movements that are played, each with the clips that may be it.
const MOVES: [&[&str]; 3] = [&["reload_full", "reload"], &["melee"], &["throw_grenade", "throw"]];

/// One of the original's movements: the gun's nodes and the hands' in each
/// frame, thirty of them a second.
#[derive(Default)]
pub struct Moves {
    pub clip: String,
    pub frames: Vec<[Vec<Matrix>; 2]>,
}

/// A model and its nodes, where it stands.
pub type Standing = (Piece, Vec<Matrix>);

/// The gun and the hands on it.
pub struct Held {
    /// Its `weap` tag, by its id in the map it was read from.
    pub tag: u32,
    /// The render models of the gun and of the hands, by their ids there.
    pub models: [Option<u32>; 2],
    pub gun: Standing,
    pub hands: Option<Standing>,
    /// The gun's root: what a grip's points are measured from.
    pub root: Matrix,
    from_root: Matrix,
    pub bounds: ([f32; 3], [f32; 3]),
    /// What it does without: hands the map has none of, or a rest clip.
    pub lacks: Option<String>,
    /// The reload, the melee and the throw, or why there is none.
    pub moves: [Result<Moves, String>; 3],
}

/// Every frame has the nodes of the two pieces.
fn pairs((clip, frames): (String, Vec<Frame>)) -> Result<Moves, String> {
    let frames = frames.into_iter().map(|f| <[Vec<Matrix>; 2]>::try_from(f).map_err(|_| "The hands could not be posed".to_owned())).collect::<Result<_, _>>()?;
    Ok(Moves { clip, frames })
}

impl Held {
    fn new(gun: Standing, hands: Option<Standing>, lacks: Option<String>) -> Result<Self, String> {
        let root = *gun.1.first().ok_or("its first-person model has no nodes")?;
        // The gun fills the picture; the arms run out of it.
        let bounds = preview::posed_bounds(&gun.0, &gun.1).ok_or("its first-person model has no shape")?;
        let none = || Err("Its hands are not here to move".to_owned());
        Ok(Self { tag: u32::MAX, models: [None; 2], gun, hands, from_root: invert(&root), root, bounds, lacks, moves: std::array::from_fn(|_| none()) })
    }

    /// `p` of the gun's own frame, where the models stand.
    pub fn stands(&self, p: [f32; 3]) -> [f32; 3] {
        self.root.point(p)
    }

    /// The gun and the hands by their render models, each with its nodes, when
    /// the gun's root is `at`.
    pub fn held_at(&self, at: Matrix) -> impl Iterator<Item = (u32, Vec<Matrix>)> {
        let to = at.compose(&self.from_root);
        let pieces = self.models.into_iter().zip([Some(&self.gun), self.hands.as_ref()]);
        pieces.filter_map(move |(model, piece)| Some((model?, piece?.1.iter().map(|n| to.compose(n)).collect())))
    }

    /// A place among the models, in the gun's own frame.
    pub fn on_gun(&self, p: [f32; 3]) -> [f32; 3] {
        self.from_root.point(p)
    }

    /// Where the left hand rests, in the gun's own frame.
    pub fn left_palm(&self) -> Option<[f32; 3]> {
        let (piece, nodes) = self.hands.as_ref()?;
        let at = piece.node_names.iter().position(|n| n.as_deref() == Some(LEFT_HAND))?;
        nodes.get(at).map(|n| self.on_gun(n.position))
    }

    /// The gun's front end, on its own axis.
    pub fn front(&self) -> [f32; 3] {
        self.end(1.0)
    }

    /// The gun's back end, where its stock is if it has one.
    pub fn back(&self) -> [f32; 3] {
        self.end(-1.0)
    }

    fn end(&self, way: f32) -> [f32; 3] {
        let model = &self.gun.0.model.model;
        let end = model.vertices.iter().map(|v| self.on_gun(model.skin(v, &self.gun.1))).max_by(|a, b| (a[0] * way).total_cmp(&(b[0] * way)));
        end.unwrap_or_default()
    }
}

/// The tag path of every weapon a player holds in the first person.
pub(crate) fn weapons(ctx: &Context) -> Vec<String> {
    let weapons = ctx.catalog.tags.values().filter(|t| t.group == FourCC(*b"weap"));
    weapons.filter(|t| tag_data(ctx, t.id).is_some_and(|data| !players(ctx, data).is_empty())).filter_map(|t| t.name.clone()).collect()
}

/// `weapon` (a `weap` tag's path) of `map`. It opens the map, so it is for a
/// worker.
pub(crate) fn read(map: ShownMap, weapon: &str) -> Result<Held, String> {
    let (mut map, mut files) = map.open()?;
    let ctx = Context::read(&mut map).map_err(|e| e.to_string())?;
    read_as(&mut map, &mut files, &ctx, weapon, None)
}

/// The players that have a first-person model of the weapon whose tag data is
/// `data`, the ones [`read`] looks at first before the rest.
pub(super) fn players(ctx: &Context, data: &[u8]) -> Vec<usize> {
    let entries = elements(ctx, data, WEAP_FIRST_PERSON, FIRST_PERSON_SIZE);
    let mut all = PLAYERS.to_vec();
    all.extend((0..player_count(ctx)).filter(|p| !PLAYERS.contains(p)));
    all.retain(|&p| entries.get(weapon_entry(p)).is_some_and(|e| tag_ref(e, 0).is_some()));
    all
}

/// [`read`] of a map that is open, as `player` holds it.
pub(super) fn read_as(map: &mut AnyMap, files: &mut ResourceFiles, ctx: &Context, weapon: &str, player: Option<usize>) -> Result<Held, String> {
    let same = |name: &str| name.eq_ignore_ascii_case(weapon);
    let found = ctx.catalog.tags.values().find(|t| t.group == FourCC(*b"weap") && t.name.as_deref().is_some_and(same));
    let called = weapon.rsplit('\\').next().unwrap_or(weapon);
    let id = found.ok_or_else(|| format!("This level has no {called}. Open one that has it to see it held"))?.id;
    let data = tag_data(ctx, id).ok_or("the weapon has no tag data")?;
    let entries = elements(ctx, data, WEAP_FIRST_PERSON, FIRST_PERSON_SIZE);
    let has = players(ctx, data);
    let player = has.iter().copied().find(|p| player.is_none_or(|asked| asked == *p));
    let player = player.ok_or_else(|| format!("The {called} has no first-person model to show"))?;
    let entry = entries[weapon_entry(player)];
    let mode = tag_ref(entry, 0).ok_or("the weapon has no first-person model")?;
    let gun = preview::render_model(map, files, mode)?;
    let hands = player_hands(ctx, player);
    let models = [Some(mode.0), hands.map(|id| id.0)];
    let hands = hands.ok_or_else(|| "This level has no first-person hands".to_owned());
    let hands = hands.and_then(|id| preview::render_model(map, files, id).map_err(|e| format!("The hands do not read: {e}")));

    let still = |pieces: &[(Piece, Matrix)], files: &mut ResourceFiles| -> Result<Vec<Vec<Matrix>>, String> {
        let graph = tag_ref(entry, 8).ok_or("The weapon has no first-person animations")?;
        let mut why = String::new();
        for clip in IDLE {
            match fp_pose::sample(ctx, files, graph, clip, 0, pieces) {
                Ok(nodes) => return Ok(nodes),
                Err(e) if why.is_empty() => why = e,
                Err(_) => {}
            }
        }
        Err(format!("It is not held as in the game: {why}"))
    };
    let at_rest = |piece: Piece| {
        let nodes = rest_nodes(&piece.model.model, &Matrix::IDENTITY);
        (piece, nodes)
    };
    let held = match hands {
        Ok(hands) => {
            let pieces = [(gun, Matrix::IDENTITY), (hands, Matrix::IDENTITY)];
            let posed = still(&pieces, files);
            let [(gun, _), (hands, _)] = pieces;
            match posed.map(<[Vec<Matrix>; 2]>::try_from) {
                Ok(Ok([g, h])) => {
                    let pieces = [(gun, Matrix::IDENTITY), (hands, Matrix::IDENTITY)];
                    let moves = MOVES.map(|names| {
                        let graph = tag_ref(entry, 8).ok_or("The weapon has no first-person animations")?;
                        fp_pose::play(ctx, files, graph, names, &pieces).and_then(pairs)
                    });
                    let [(gun, _), (hands, _)] = pieces;
                    Ok(Held { moves, ..Held::new((gun, g), Some((hands, h)), None)? })
                }
                Ok(Err(_)) => Held::new(at_rest(gun), None, Some("The hands could not be posed".into())),
                // Hands at rest hang beside the gun and say nothing.
                Err(why) => Held::new(at_rest(gun), None, Some(why)),
            }
        }
        Err(why) => {
            let pieces = [(gun, Matrix::IDENTITY)];
            let posed = still(&pieces, files).ok().and_then(|mut n| n.pop());
            let [(gun, _)] = pieces;
            let gun = match posed {
                Some(nodes) => (gun, nodes),
                None => at_rest(gun),
            };
            Held::new(gun, None, Some(why))
        }
    };
    held.map(|held| Held { tag: id.0, models, ..held })
}
