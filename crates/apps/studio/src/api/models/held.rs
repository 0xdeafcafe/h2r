//! A weapon as the game holds it in the first person: the gun and the hands
//! round it, still, for the VR page's Hold view
//! (docs/apps/studio/design/vr.md, "Hold").

use assets::ResourceFiles;
use map::FourCC;
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use scenario_edit::native_view::{invert, rest_nodes};
use tags::object::Context;

use super::{FIRST_PERSON_SIZE, WEAP_FIRST_PERSON, elements, fp_pose, player_count, player_hands, tag_data, tag_ref, weapon_entry};
use crate::app::tag_browse::{AnyMap, ShownMap};

/// The clips a weapon rests in, the first of them the graph has.
const IDLE: [&str; 3] = ["first_person:idle", "first_person:idle:var0", "first_person:idle:var1"];
/// The players whose hands are drawn, the first the map has: a
/// multiplayer's Chief, then the campaign's.
const PLAYERS: [usize; 2] = [2, 0];
const LEFT_HAND: &str = "l_hand";

/// A model and its nodes, where it stands.
pub type Standing = (Piece, Vec<Matrix>);

/// The gun and the hands on it.
pub struct Held {
    pub gun: Standing,
    pub hands: Option<Standing>,
    /// The gun's root: what a grip's points are measured from.
    pub root: Matrix,
    from_root: Matrix,
    pub bounds: ([f32; 3], [f32; 3]),
    /// What it does without: hands the map has none of, or a rest clip.
    pub lacks: Option<String>,
}

impl Held {
    fn new(gun: Standing, hands: Option<Standing>, lacks: Option<String>) -> Result<Self, String> {
        let root = *gun.1.first().ok_or("its first-person model has no nodes")?;
        // The gun fills the picture; the arms run out of it.
        let bounds = preview::posed_bounds(&gun.0, &gun.1).ok_or("its first-person model has no shape")?;
        Ok(Self { gun, hands, from_root: invert(&root), root, bounds, lacks })
    }

    /// `p` of the gun's own frame, where the models stand.
    pub fn stands(&self, p: [f32; 3]) -> [f32; 3] {
        self.root.point(p)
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
        let model = &self.gun.0.model.model;
        let ahead = model.vertices.iter().map(|v| self.on_gun(model.skin(v, &self.gun.1))).max_by(|a, b| a[0].total_cmp(&b[0]));
        ahead.unwrap_or_default()
    }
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
    let hands = player_hands(ctx, player).ok_or_else(|| "This level has no first-person hands".to_owned());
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
    match hands {
        Ok(hands) => {
            let pieces = [(gun, Matrix::IDENTITY), (hands, Matrix::IDENTITY)];
            let posed = still(&pieces, files);
            let [(gun, _), (hands, _)] = pieces;
            match posed.map(<[Vec<Matrix>; 2]>::try_from) {
                Ok(Ok([g, h])) => Held::new((gun, g), Some((hands, h)), None),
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
    }
}
