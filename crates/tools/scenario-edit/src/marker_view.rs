//! The game type markers of an open map (docs/formats/game-markers/gametype-markers.md,
//! "Drawing", "Studio"): the session's placements and trigger volumes
//! turned into the shared `game_markers` shapes, placed in the world, and
//! into the triangle and line lists of the layer each belongs to
//! ([`LayerId::SpawnPoints`], [`LayerId::Flags`], [`LayerId::NetgameItems`],
//! [`LayerId::Volume`]) for `crate::render::Viewport::set_layer_overlay`.
//!
//! A flag of an unread type keeps its glyph. A modelled item spawner
//! keeps its model and draws its pad underneath.
use std::collections::BTreeMap;

use game_markers::form::icon_scale;
use game_markers::{Area, AreaState, Boundary, Form, Item, Kind, Mesh, Palette, Part, Place, Solid, SpawnUse, Volume};

use crate::BlockKind;
use crate::geometry::{Gameplay, Marker, Vec3, cross, normalize, scale, sub};
use crate::layers::LayerId;
use crate::spawn_zones::SpawnZone;
use crate::volumes::{VolumeKind, Volumes};

pub use game_markers;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// Straight alpha, interpolated across overlay faces.
    pub alpha: f32,
    /// The glyph's centre: the vertex is pushed out from it as the glyph
    /// grows with distance ([`crate::geometry::glyph_scale`]). Equal to
    /// `position` for geometry that keeps its size.
    pub center: [f32; 3],
}

/// The colour of a selected marker.
pub const SELECTED: [f32; 3] = [1.0, 1.0, 1.0];

/// One marker, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The placement as `scenario.*` names it (`netgame_flags[3]`; a
    /// hill of corners by its first), or `volume[2]` for a trigger volume.
    pub id: String,
    /// The layer that shows and hides it.
    pub layer: LayerId,
    pub marker: game_markers::Marker,
    /// An item model supplies the body above this marker's pad.
    pub modelled_item: bool,
    pub place: Place,
    /// The placements it stands for: one, or a hill's corners.
    pub members: Vec<(BlockKind, usize)>,
    /// The trigger volume it draws.
    pub volume: Option<usize>,
    /// The spawn zone it draws, by its place in `SpawnZones::zones`.
    pub zone: Option<usize>,
    /// What a flag return or a bomb goal does in Halo 2.
    pub goal: GoalRole,
    /// Where its area came from: `corners` of a hill, the size `flags` of a
    /// goal, the `rules` of Race, the `scenario`'s spawn zone, else `default`.
    pub area_from: Option<&'static str>,
    pub label: Option<String>,
    /// The source flag's identifier. The flag type determines the hill.
    pub number: Option<i64>,
    /// Where the flags of a hill made of flags stand, in block order:
    /// each draws a [`CORNER_MARK`] point in the edit form (hovered or
    /// selected); the rest form stays the area's quiet outline. Empty for
    /// anything else.
    pub corners: Vec<Vec3>,
}

/// What the game makes of a flag return or a bomb goal flag
/// (`0x00243b10`, `0x00243c00`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GoalRole {
    /// A goal of its own, or not a goal flag at all.
    #[default]
    Own,
    /// It sizes a goal's ring and has none.
    Sizes,
    /// No flag or bomb rule reaches it, so the game never makes its ring.
    Unused,
}

/// The half size of the point each flag of a hill made of flags draws
/// ([`Placed::corners`]), in world units.
pub const CORNER_MARK: f32 = 0.12;

impl Placed {
    /// The team the marker is drawn in: its flag's, but none for an area
    /// no team owns (`Kind::area_owned`: a hill, a territory, a siege
    /// zone), which belongs to whoever holds it in a match. The team pips
    /// still show the authored team.
    pub fn drawn_team(&self) -> Option<u8> {
        let kind = &self.marker.kind;
        if kind.area().is_some() && !kind.area_owned() {
            None
        } else {
            self.marker.team
        }
    }

    /// The marker's colour in the edit form: its drawn team's
    /// ([`Placed::drawn_team`]), else its kind's.
    pub fn colour(&self, palette: &Palette) -> [f32; 3] {
        palette.colour(self.marker.kind.tint(), self.drawn_team())
    }

    /// The drawn team's colour, or the kind's colour for an unowned placement.
    pub fn rest_colour(&self, palette: &Palette) -> [f32; 3] {
        let tint = match self.marker.kind.tint() {
            game_markers::Tint::Fixed(c) => game_markers::Tint::TeamOr(c),
            tint => tint,
        };
        palette.colour(tint, self.drawn_team())
    }

    /// The area the marker draws on the floor: its kind's, but none for a
    /// stock return or plant point, whose radius the editor supplies.
    pub fn shown_area(&self) -> Option<&Area> {
        match (&self.marker.kind, self.area_from) {
            (Kind::FlagReturn(_) | Kind::BombGoal(_), Some("default")) => None,
            (kind, _) => kind.area(),
        }
    }

    /// The compact edit glyph in world space, without its interactive detail.
    pub fn rest_mesh(&self, palette: &Palette) -> Mesh {
        // A stock return/plant point has an editor-supplied capture radius.
        // Show its pennant until the author gives it an explicit footprint.
        let kind = match (&self.marker.kind, self.area_from) {
            (Kind::FlagReturn(_) | Kind::BombGoal(_), Some("default")) => &Kind::FlagStand,
            (kind, _) => kind,
        };
        kind.rest_mesh(self.rest_colour(palette)).placed(&self.place)
    }

    /// A [`CORNER_MARK`] point at each of a hill's flags ([`Placed::corners`]).
    fn push_corners(&self, mesh: &mut Mesh, colour: [f32; 3]) {
        for &at in &self.corners {
            game_markers::shapes::diamond(mesh, at, CORNER_MARK, colour);
        }
    }

    /// The area's floor in `state` ([`game_markers::area_look`]) in world
    /// space, in its rest colour, or its live form (the wall and the
    /// active floor) for [`AreaState::Active`]. `None` for a marker with
    /// no shown area ([`Placed::shown_area`]).
    pub fn area_mesh(&self, palette: &Palette, state: AreaState) -> Option<Mesh> {
        let area = self.shown_area()?;
        let colour = self.rest_colour(palette);
        let mesh = match state {
            AreaState::Active => game_markers::area_look::live(area, colour),
            state => game_markers::area_look::floor(area, state, colour),
        };
        Some(mesh.placed(&self.place))
    }

    /// A volume's zone in `state` ([`game_markers::volume_look`]) in world
    /// space, in its kind's tint. `None` for anything but a volume.
    pub fn zone_mesh(
        &self,
        palette: &Palette,
        state: game_markers::ZoneState,
    ) -> Option<game_markers::volume_look::ZoneMesh> {
        let Kind::Volume(volume, solid) = &self.marker.kind else {
            return None;
        };
        let zone = game_markers::Zone::from(*volume);
        let mesh = game_markers::volume_look::zone(zone, *solid, state, self.rest_colour(palette));
        Some(mesh.placed(&self.place))
    }

    /// Where a volume's caption sits: the top centre of its zone. `None`
    /// for anything but a volume.
    pub fn zone_top(&self) -> Option<Vec3> {
        let Kind::Volume(_, solid) = &self.marker.kind else {
            return None;
        };
        Some(self.place.point([0.0, 0.0, game_markers::volume_look::top(*solid)]))
    }

    /// The boundary it draws as in the game ([`Kind::boundary`]). A flag
    /// return and a bomb goal nobody has shaped have the game's own ring, so
    /// unlike [`Placed::shown_area`] it leaves out only a flag that sizes
    /// another's.
    pub fn boundary(&self) -> Option<Boundary> {
        if self.goal == GoalRole::Sizes { None } else { self.marker.kind.boundary() }
    }

    /// Where its boundary stands: upright at the marker, on its heading, as
    /// the game's does however the flag is tilted.
    pub fn boundary_place(&self) -> Place {
        let [x, y, _] = self.place.forward;
        Place::facing(self.place.at, if x == 0.0 && y == 0.0 { 0.0 } else { y.atan2(x) })
    }

    /// The marker's shape in the world, in `palette`'s colours, or white
    /// when `selected`.
    pub fn mesh(&self, palette: &Palette, selected: bool) -> Mesh {
        self.mesh_toward(palette, selected, Form::Edit, None)
    }

    /// The marker's `form` in the world with its plate turned about the
    /// upright to face `eye` and scaled with the distance
    /// ([`mesh_turned`]); `eye` `None` is the front-facing plate of
    /// [`Placed::mesh`], at its authored size. White when `selected`.
    pub fn mesh_toward(
        &self,
        palette: &Palette,
        selected: bool,
        form: Form,
        eye: Option<Vec3>,
    ) -> Mesh {
        let plate = if selected { Plate::Full } else { Plate::Distance };
        self.placed_mesh(palette, selected, form, eye, plate)
    }

    /// The hover/selection form keeps its plate even beyond the dot tier.
    pub(crate) fn focused_mesh(&self, palette: &Palette, selected: bool, eye: Option<Vec3>) -> Mesh {
        let plate = if selected { Plate::Full } else { Plate::Capped };
        self.placed_mesh(palette, selected, Form::Edit, eye, plate)
    }

    fn placed_mesh(&self, palette: &Palette, selected: bool, form: Form, eye: Option<Vec3>, plate: Plate) -> Mesh {
        let colour = if selected {
            SELECTED
        } else {
            self.colour(palette)
        };
        // The edit form carries the team pips (`Marker::pips`).
        let pips = || self.marker.pips(colour).placed(&self.place);
        if self.modelled_item {
            return match form {
                Form::Edit => {
                    let mut pad = self.marker.kind.item_pad(colour).placed(&self.place);
                    pad.extend(pips());
                    pad
                }
                Form::Play => Mesh::default(),
            };
        }
        let number = self.number.and_then(|n| u32::try_from(n).ok());
        let mut mesh = turned(&self.marker.kind, colour, number, form, &self.place, eye, plate);
        if form == Form::Edit {
            mesh.extend(pips());
            self.push_corners(&mut mesh, colour);
        }
        mesh
    }

    /// What a selected area shows over its boundary as in the game, in
    /// white: the plate on its post, the authored team's pips and a hill's
    /// corners, upright where the boundary stands. No floor and no wall,
    /// which the boundary draws.
    pub(crate) fn sign_mesh(&self, eye: Option<Vec3>) -> Mesh {
        let place = self.boundary_place();
        let kind = &self.marker.kind;
        let number = self.number.and_then(|n| u32::try_from(n).ok());
        let mut mesh = self.marker.pips(SELECTED).placed(&place);
        if let Some(at) = kind.plate_at() {
            let mut post = Mesh::default();
            let top = [at[0], at[1], at[2] - game_markers::form::PLATE];
            game_markers::shapes::line(&mut post, [at[0], at[1], game_markers::LIFT], top, SELECTED);
            mesh.extend(post.placed(&place));
        }
        if let Some(plate) = plate_toward(kind, SELECTED, number, &place, eye, Plate::Full) {
            mesh.extend(plate);
        }
        self.push_corners(&mut mesh, SELECTED);
        mesh
    }

    /// The box round the placed mesh.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.mesh(&Palette::default(), false).bounds()
    }
}

/// A kind's `form` at `place` in `colour`, with its plate (where the form
/// has one) in the plane through the plate's centre that faces `eye`: the
/// plate is turned about the upright, and scaled by
/// [`game_markers::form::icon_scale`] of its distance from the eye so
/// the icon keeps its size on screen (docs/formats/game-markers/gametype-marker-forms.md,
/// "The parts of a marker"). A plate exactly under or over the eye keeps
/// the marker's front. Without an eye the plate keeps its authored size and orientation.
pub fn mesh_turned(
    kind: &Kind,
    colour: [f32; 3],
    number: Option<u32>,
    form: Form,
    place: &Place,
    eye: impl Into<Option<Vec3>>,
) -> Mesh {
    turned(kind, colour, number, form, place, eye, Plate::Distance)
}

/// [`mesh_turned`] with the plate always drawn at its full on-screen
/// size, however far the eye (a reference sheet of every kind).
pub fn mesh_turned_always(
    kind: &Kind,
    colour: [f32; 3],
    number: Option<u32>,
    form: Form,
    place: &Place,
    eye: impl Into<Option<Vec3>>,
) -> Mesh {
    turned(kind, colour, number, form, place, eye, Plate::Full)
}

/// The largest scale a plate takes (constant on screen out to 16 units,
/// then shrinking), so the overview's plates stay small marks and do not
/// pile into discs.
pub const PLATE_MAX_SCALE: f32 = 2.0;
/// Past this distance from the eye a plate is not drawn (the pad ring is);
/// a selected marker keeps its plate at any distance.
pub const PLATE_HIDE: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Plate {
    Distance,
    Capped,
    Full,
}

fn turned(
    kind: &Kind,
    colour: [f32; 3],
    number: Option<u32>,
    form: Form,
    place: &Place,
    eye: impl Into<Option<Vec3>>,
    policy: Plate,
) -> Mesh {
    let mut mesh = kind.mesh_in(form, colour).placed(place);
    if kind.parts(form).has(Part::Plate)
        && let Some(plate) = plate_toward(kind, colour, number, place, eye.into(), policy)
    {
        mesh.extend(plate);
    }
    mesh
}

/// A kind's plate over `place`, turned to `eye` and sized by `policy`;
/// `None` for a kind with no plate, or one too far for the policy.
fn plate_toward(
    kind: &Kind,
    colour: [f32; 3],
    number: Option<u32>,
    place: &Place,
    eye: Option<Vec3>,
    policy: Plate,
) -> Option<Mesh> {
    let at = place.point(kind.plate_at()?);
    let plate = kind.plate(number, colour)?;
    let mut face = Place { at, ..*place };
    let mut size = 1.0;
    if let Some(eye) = eye {
        let to = sub(eye, at);
        if to[0] != 0.0 || to[1] != 0.0 {
            face = Place::facing(at, to[1].atan2(to[0]));
        }
        let d = to.iter().map(|c| c * c).sum::<f32>().sqrt();
        if d > PLATE_HIDE && policy == Plate::Distance {
            return None;
        }
        size = icon_scale(d);
        if policy != Plate::Full {
            size = size.min(PLATE_MAX_SCALE);
        }
    }
    Some(plate.scaled(size).placed(&face))
}

/// The marker of a netgame flag's type: the types the game reads
/// (`flag_type_name`), a kind with an area with its default area: the
/// plate for a flag return and a bomb goal, the rules' ball for a race
/// checkpoint, `Area::default` for a hill and a territory.
pub fn flag_kind(flag_type: i64) -> Option<Kind> {
    Some(match flag_type {
        0 => Kind::FlagStand,
        1 => Kind::FlagReturn(Area::plate()),
        2 => Kind::BombSpawn,
        3 => Kind::BombGoal(Area::plate()),
        4 => Kind::BallSpawn,
        6 => Kind::Checkpoint(Area::sphere(game_markers::area::RACE_CHECKPOINT_RADIUS)),
        7 => Kind::TeleporterSender,
        8 => Kind::TeleporterReceiver,
        10 => Kind::Territory(Area::default()),
        11..=18 => Kind::Hill(Area::default()),
        _ => return None,
    })
}

/// What an item spawner makes, from the group of the tag it names: a
/// weapon or an item collection (netgame collections hold weapons), a
/// vehicle, else equipment.
pub fn item_of_group(group: [u8; 4]) -> Item {
    match &group {
        b"weap" | b"itmc" => Item::Weapon,
        b"vehi" | b"vehc" => Item::Vehicle,
        _ => Item::Equipment,
    }
}

/// A trigger volume's marker colour by what draws it.
pub fn volume_of(kind: VolumeKind) -> Volume {
    match kind {
        VolumeKind::Trigger => Volume::Trigger,
        VolumeKind::Kill => Volume::Kill,
        VolumeKind::BspSwitch => Volume::BspSwitch,
    }
}

/// The zone a trigger volume draws as in the level view
/// ([`game_markers::volume_look`]): its kind, tint and caption title.
pub fn zone_of(kind: VolumeKind) -> game_markers::Zone {
    volume_of(kind).into()
}

fn team(raw: Option<i64>) -> Option<u8> {
    raw.filter(|t| (0..8).contains(t)).map(|t| t as u8)
}

fn place_of(m: &Marker) -> Place {
    Place {
        at: m.position,
        forward: m.axes[0],
        left: m.axes[1],
        up: m.axes[2],
    }
}

/// The fill of a sphere's walls, as a fraction of a full wall's opacity
/// kept: 0.04 of the colour over the picture, outlined by its rings.
const SPHERE_FILL: f32 = 0.04;
/// Maximum wall opacity for a focused trigger volume.
const VOLUME_FILL: f32 = 0.03;

/// Keep focused walls faint enough to see the scene through them.
/// Opaque glyph faces (including team pips) retain their colour and opacity.
pub(crate) fn soften(p: &Placed, faces: &mut [Vertex]) {
    let fill = match &p.marker.kind {
        Kind::Volume(_, Solid::Sphere { .. }) => SPHERE_FILL,
        Kind::Volume(..) => VOLUME_FILL,
        k if matches!(k.area(), Some(a) if matches!(a.shape, game_markers::Shape::Sphere(_))) => {
            SPHERE_FILL
        }
        _ => return,
    };
    let full = game_markers::form::WALL_LOW;
    for v in faces {
        if v.alpha < game_markers::look::GLYPH_ALPHA {
            v.alpha = (v.alpha * fill / full).min(fill);
        }
    }
}

/// The flag returns and bomb goals of a map and the flags that size them, as
/// Halo 2 pairs them. For each team `0x00243b10` takes the first eight flags
/// of the goal's type and team with identifier 0 and keeps, in block order,
/// the first two the rule being played admits: the team's goal and its
/// second goal (`0x002401b3`, `0x002401c9`). `0x00243c00` sizes the first by
/// the flags with identifier 1 and the second by those with identifier 2,
/// the rule admitting each. The rule is the variant's, so a flag takes its
/// part in the first rule that uses it (`layout::flag_rules`).
#[derive(Default)]
struct Goals {
    /// Each goal's size flags' positions, in block order.
    flags: BTreeMap<usize, Vec<Vec3>>,
    roles: BTreeMap<usize, GoalRole>,
}

/// The flag and bomb rules of a variant (`+0x240`): several, one, a neutral
/// one. Rule `n` uses the flags with bit `n` of [`Gameplay::rules`].
const GOAL_RULES: u16 = 3;

impl Goals {
    fn of(markers: &[Marker], data: &[Gameplay], unshaped: impl Fn(&Marker) -> bool) -> Self {
        let mut out = Self::default();
        let mut groups = BTreeMap::<(Option<i64>, Option<i64>), Vec<usize>>::new();
        for (i, (m, d)) in markers.iter().zip(data).enumerate() {
            if m.block == BlockKind::NetgameFlags && matches!(d.flag_type, Some(1 | 3)) && unshaped(m) {
                groups.entry((d.flag_type, d.team)).or_default().push(i);
                out.roles.insert(i, GoalRole::Unused);
            }
        }
        for group in groups.values() {
            for rule in 0..GOAL_RULES {
                let admitted = |identifier: i64| -> Vec<usize> {
                    group
                        .iter()
                        .copied()
                        .filter(|&i| data[i].identifier == Some(identifier))
                        .take(game_markers::area::MAX_GOAL_FLAGS)
                        .filter(|&i| data[i].rules.is_none_or(|bits| bits & (1 << rule) != 0))
                        .collect()
                };
                for (goal, identifier) in admitted(0).into_iter().zip([1, 2]) {
                    out.roles.insert(goal, GoalRole::Own);
                    let sizes = admitted(identifier);
                    out.roles.extend(sizes.iter().map(|&i| (i, GoalRole::Sizes)));
                    if !sizes.is_empty() {
                        out.flags
                            .entry(goal)
                            .or_insert_with(|| sizes.iter().map(|&i| markers[i].position).collect());
                    }
                }
            }
        }
        out
    }

    /// The flags that size the goal at marker `i`; none for anything else.
    fn flags_of(&self, i: usize) -> &[Vec3] {
        self.flags.get(&i).map_or(&[], Vec::as_slice)
    }

    fn role(&self, i: usize) -> GoalRole {
        self.roles.get(&i).copied().unwrap_or_default()
    }
}

/// The spawn zones' markers, on the spawn points' layer: each at its
/// position, its outer radius the area. A zone that covers no ground is left
/// out.
pub fn placed_zones(zones: &[SpawnZone]) -> Vec<Placed> {
    zones
        .iter()
        .enumerate()
        .filter_map(|(i, z)| {
            Some(Placed {
                id: z.id(),
                layer: LayerId::SpawnPoints,
                marker: game_markers::Marker::new(Kind::SpawnZone(z.spawn, z.area()?, z.inner), z.team()),
                modelled_item: false,
                place: Place::facing(z.position, 0.0),
                members: Vec::new(),
                volume: None,
                zone: Some(i),
                goal: GoalRole::Own,
                area_from: Some("scenario"),
                label: z.name.clone(),
                number: None,
                corners: Vec::new(),
            })
        })
        .collect()
}

/// Every marker of the placements and volumes, in block order, then the
/// volumes'. `item` says what an item spawner makes and `modelled`
/// whether its model draws over the pad.
/// Three or more flags of one hill (flag type 11 through 18) are one `Hill`
/// with the area `Area::of_hill` makes of them in block order: Halo 2's
/// ring through four or more, the hull of three.
pub fn placed(
    markers: &[Marker],
    gameplay: impl Fn(&Marker) -> Gameplay,
    item: impl Fn(&Marker) -> Item,
    modelled: impl Fn(&Marker) -> bool,
    volumes: Option<&Volumes>,
) -> Vec<Placed> {
    placed_with(markers, gameplay, item, modelled, volumes, |_| None)
}

/// [`placed`] with the areas the document gives netgame flags: a hill,
/// territory or site flag with an area is one marker at the flag with that
/// area, and is no corner of a hull.
pub fn placed_with(
    markers: &[Marker],
    gameplay: impl FnMut(&Marker) -> Gameplay,
    item: impl Fn(&Marker) -> Item,
    modelled: impl Fn(&Marker) -> bool,
    volumes: Option<&Volumes>,
    area_of: impl Fn(&Marker) -> Option<Area>,
) -> Vec<Placed> {
    let data: Vec<Gameplay> = markers.iter().map(gameplay).collect();
    let id_of = |m: &Marker| format!("{}[{}]", block_name(m.block), m.index);
    let mut groups = BTreeMap::<i64, Vec<usize>>::new();
    for (i, m) in markers.iter().enumerate() {
        if let (BlockKind::NetgameFlags, Some(t @ 11..=18)) = (m.block, data[i].flag_type)
            && area_of(m).is_none()
        {
            groups.entry(t).or_default().push(i);
        }
    }
    // The groups that make one hill: three or more flags with a ring.
    let hulls: BTreeMap<i64, ([f32; 3], Area)> = groups
        .iter()
        .filter(|(_, g)| g.len() >= 3)
        .filter_map(|(k, g)| {
            let corners: Vec<Vec3> = g.iter().map(|&i| markers[i].position).collect();
            Some((*k, Area::of_hill(&corners)?))
        })
        .collect();

    let goals = Goals::of(markers, &data, |m| area_of(m).is_none());
    let mut out = Vec::new();
    for (i, m) in markers.iter().enumerate() {
        let d = data[i];
        match m.block {
            BlockKind::StartingLocations => out.push(Placed {
                id: id_of(m),
                layer: LayerId::SpawnPoints,
                modelled_item: false,
                marker: game_markers::Marker::new(Kind::Spawn(SpawnUse::Respawn), team(d.team)),
                place: place_of(m),
                members: vec![(m.block, m.index)],
                volume: None,
                zone: None,
                goal: GoalRole::Own,
                area_from: None,
                label: d.label(),
                number: None,
                corners: Vec::new(),
            }),
            BlockKind::NetgameEquipment => out.push(Placed {
                id: id_of(m),
                layer: LayerId::NetgameItems,
                modelled_item: modelled(m),
                marker: game_markers::Marker::new(Kind::Item(item(m)), team(d.team)),
                place: place_of(m),
                members: vec![(m.block, m.index)],
                volume: None,
                zone: None,
                goal: GoalRole::Own,
                area_from: None,
                label: d.label(),
                number: None,
                corners: Vec::new(),
            }),
            BlockKind::NetgameFlags => {
                let key = d.flag_type;
                if let Some(area) = area_of(m)
                    && let Some(kind) = d.flag_type.and_then(flag_kind)
                    && kind.area().is_some()
                {
                    let kind = kind.with_area(area);
                    out.push(Placed {
                        id: id_of(m),
                        layer: LayerId::Flags,
                        modelled_item: false,
                        marker: game_markers::Marker::new(kind, team(d.team)),
                        place: place_of(m),
                        members: vec![(m.block, m.index)],
                        volume: None,
                        zone: None,
                        goal: GoalRole::Own,
                        area_from: None,
                        label: d.label(),
                        number: d.identifier,
                        corners: Vec::new(),
                    });
                    continue;
                }
                if let Some(k) = key
                    && let Some((centre, area)) = hulls.get(&k)
                {
                    let group = &groups[&k];
                    // The hill is made once, at its first corner.
                    if group[0] == i {
                        out.push(Placed {
                            id: id_of(m),
                            layer: LayerId::Flags,
                            modelled_item: false,
                            marker: game_markers::Marker::new(
                                Kind::Hill(area.clone()),
                                team(d.team),
                            ),
                            place: Place::facing(*centre, 0.0),
                            members: group
                                .iter()
                                .map(|&j| (markers[j].block, markers[j].index))
                                .collect(),
                            volume: None,
                            zone: None,
                            goal: GoalRole::Own,
                            area_from: Some("corners"),
                            label: d.label(),
                            number: d.identifier,
                            corners: group.iter().map(|&j| markers[j].position).collect(),
                        });
                    }
                    continue;
                }
                let Some(kind) = d.flag_type.and_then(flag_kind) else {
                    continue;
                };
                let sizes = goals.flags_of(i);
                // A checkpoint's team field is its place in the lap.
                let lap = matches!(kind, Kind::Checkpoint(_));
                let area_from = if lap {
                    Some("rules")
                } else if sizes.is_empty() {
                    kind.area().map(|_| "default")
                } else {
                    Some("flags")
                };
                let kind = if sizes.is_empty() {
                    kind
                } else {
                    kind.with_area(Area::of_goal(m.position, sizes))
                };
                out.push(Placed {
                    id: id_of(m),
                    layer: LayerId::Flags,
                    modelled_item: false,
                    marker: game_markers::Marker::new(kind, team(d.team).filter(|_| !lap)),
                    place: place_of(m),
                    members: vec![(m.block, m.index)],
                    volume: None,
                    zone: None,
                    goal: goals.role(i),
                    area_from,
                    label: d.label(),
                    number: if lap { d.team } else { d.identifier },
                    corners: Vec::new(),
                });
            }
            _ => {}
        }
    }
    if let Some(volumes) = volumes {
        for (i, v) in volumes.triggers.iter().enumerate() {
            if !v.in_world() {
                continue;
            }
            // A box the game could not draw has no axes: left out.
            let (Some([forward, left, up]), Some(centre)) = (v.frame.axes(), v.frame.center())
            else {
                continue;
            };
            let place = Place {
                at: centre,
                forward,
                left,
                up,
            };
            let half = scale(v.frame.size, 0.5);
            for kind in volumes.kinds(i) {
                out.push(Placed {
                    id: format!("volume[{i}]"),
                    layer: LayerId::Volume(kind),
                    modelled_item: false,
                    marker: game_markers::Marker::new(
                        Kind::Volume(volume_of(kind), Solid::Box { half }),
                        None,
                    ),
                    place,
                    members: Vec::new(),
                    volume: Some(i),
                    zone: None,
                    goal: GoalRole::Own,
                    area_from: None,
                    label: Some(volumes.label(i)),
                    number: None,
                    corners: Vec::new(),
                });
            }
        }
    }
    out
}

/// A block's API name: `netgame_flags`.
pub fn block_name(kind: BlockKind) -> String {
    let mut out = String::new();
    for (i, c) in format!("{kind:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Every layer a marker is drawn in, so a drawer can clear the ones with
/// no marker.
pub fn layers() -> impl Iterator<Item = LayerId> {
    [LayerId::SpawnPoints, LayerId::Flags, LayerId::NetgameItems]
        .into_iter()
        .chain(VolumeKind::ALL.map(LayerId::Volume))
}

/// The triangle vertices of a marker, preserving each corner's straight alpha.
pub(crate) fn face_vertices(mesh: &Mesh) -> Vec<Vertex> {
    let mut faces = Vec::with_capacity(mesh.tris.len() * 3);
    for t in &mesh.tris {
        let n = cross(sub(t.points[1], t.points[0]), sub(t.points[2], t.points[0]));
        let n = if n.iter().all(|x| x.is_finite()) && n != [0.0; 3] {
            normalize(n)
        } else {
            [0.0, 0.0, 1.0]
        };
        for (p, c) in t.points.into_iter().zip(t.colours) {
            faces.push(Vertex {
                position: p,
                normal: n,
                color: [c[0], c[1], c[2]],
                alpha: c[3],
                center: p,
            });
        }
    }
    faces
}

/// The faces and lines in the layout used by viewport overlays.
pub fn vertices(mesh: &Mesh) -> (Vec<Vertex>, Vec<Vertex>) {
    let faces = face_vertices(mesh);
    let mut lines = Vec::with_capacity(mesh.lines.len() * 2);
    for l in &mesh.lines {
        let [r, g, b, alpha] = l.colour;
        for p in [l.a, l.b] {
            lines.push(Vertex {
                position: p,
                normal: [0.0, 0.0, 1.0],
                color: [r, g, b],
                alpha,
                center: p,
            });
        }
    }
    (faces, lines)
}

/// Each layer's faces and lines. A layer with no marker is absent.
pub fn overlays(
    placed: &[Placed],
    palette: &Palette,
    selected: impl Fn(&Placed) -> bool,
) -> BTreeMap<LayerId, (Vec<Vertex>, Vec<Vertex>)> {
    overlays_toward(placed, palette, None, selected)
}

/// [`overlays`] with every plate turned to `eye` ([`mesh_turned`]), in the
/// edit form.
pub fn overlays_toward(
    placed: &[Placed],
    palette: &Palette,
    eye: Option<Vec3>,
    selected: impl Fn(&Placed) -> bool,
) -> BTreeMap<LayerId, (Vec<Vertex>, Vec<Vertex>)> {
    let mut out = BTreeMap::<LayerId, (Vec<Vertex>, Vec<Vertex>)>::new();
    for p in placed {
        let picked = selected(p);
        let (faces, lines) = if picked {
            let mesh = p.mesh_toward(palette, true, Form::Edit, eye);
            let (mut faces, lines) = vertices(&mesh);
            soften(p, &mut faces);
            (faces, lines)
        } else {
            vertices(&p.rest_mesh(palette))
        };
        let layer = out.entry(p.layer).or_default();
        layer.0.extend(faces);
        layer.1.extend(lines);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rotation;
    use crate::{Scenario, fixture};
    use std::io::Cursor;

    fn flag(index: usize, at: Vec3) -> Marker {
        Marker {
            block: BlockKind::NetgameFlags,
            index,
            position: at,
            axes: rotation([0.0; 3]),
            scale: 1.0,
            object: None,
        }
    }

    fn open(bytes: Vec<u8>) -> Scenario {
        Scenario::read(&mut map::Map::from_reader(Cursor::new(bytes)).unwrap()).unwrap()
    }

    fn of(scenario: &Scenario, with_volumes: bool) -> Vec<Placed> {
        let markers = crate::geometry::markers(scenario);
        placed(
            &markers,
            |m| Gameplay::of(Some(scenario), m),
            |m| {
                scenario
                    .object_tag(m.block, m.index)
                    .map_or(Item::Equipment, |r| item_of_group(r.group.0))
            },
            |_| false,
            with_volumes.then_some(&scenario.volumes),
        )
    }

    /// Each placement block of the invented cache gives its kind and team.
    #[test]
    fn each_placement_block_gives_its_kind_and_team() {
        let scenario = open(fixture::fixture());
        let all = of(&scenario, false);
        let mut kinds: Vec<(&str, Option<u8>, LayerId)> = all
            .iter()
            .map(|p| (p.marker.kind.name(), p.marker.team, p.layer))
            .collect();
        kinds.sort();
        let mut want = vec![
            ("spawn", Some(1), LayerId::SpawnPoints),
            ("spawn", Some(1), LayerId::SpawnPoints),
            // The flag is of type 2, a bomb spawn, on team 1.
            ("bomb_spawn", Some(1), LayerId::Flags),
            // The netgame item names an item collection.
            ("weapon_spawn", None, LayerId::NetgameItems),
        ];
        want.sort();
        assert_eq!(kinds, want);
        let flag = all.iter().find(|p| p.layer == LayerId::Flags).unwrap();
        assert_eq!(flag.id, "netgame_flags[0]");
        assert_eq!(flag.members, [(BlockKind::NetgameFlags, 0)]);
    }

    /// A spawn faces where its placement does.
    #[test]
    fn a_spawn_faces_its_authored_yaw() {
        let scenario = open(fixture::fixture());
        let all = of(&scenario, false);
        let spawn = all.iter().find(|p| p.layer == LayerId::SpawnPoints).unwrap();
        let want = [0.5_f32.cos(), 0.5_f32.sin(), 0.0];
        for k in 0..3 {
            assert!((spawn.place.forward[k] - want[k]).abs() < 1e-5);
        }
    }

    /// A modelled item spawner keeps its floor pad, and a flag of a type the
    /// game does not read is left to the glyph path.
    #[test]
    fn a_modelled_item_keeps_its_pad_and_an_unread_flag_keeps_its_glyph() {
        let scenario = open(fixture::fixture());
        let markers = crate::geometry::markers(&scenario);
        let placed_items = placed(
            &markers,
            |m| Gameplay::of(Some(&scenario), m),
            |_| Item::Weapon,
            |m| m.block == BlockKind::NetgameEquipment,
            None,
        );
        let item = placed_items.iter().find(|p| p.layer == LayerId::NetgameItems).unwrap();
        assert!(item.modelled_item);
        let pad = item.mesh(&Palette::default(), false);
        assert!(!pad.is_empty());
        let colour = item.marker.colour(&Palette::default());
        let mut want = item.marker.kind.item_pad(colour).placed(&item.place);
        want.extend(item.marker.pips(colour).placed(&item.place));
        assert_eq!(pad, want);
        let unread = placed(
            &[flag(0, [0.0; 3])],
            |_| Gameplay {
                flag_type: Some(5),
                ..Gameplay::default()
            },
            |_| Item::Weapon,
            |_| false,
            None,
        );
        assert!(unread.is_empty());
    }

    /// A default capture radius describes gameplay. Only an authored boundary
    /// replaces the return point's pennant in the resting view.
    #[test]
    fn authoring_a_return_boundary_replaces_its_resting_pennant() {
        let flag = [flag(0, [0.0; 3])];
        let palette = Palette::default();
        for ty in [1, 3] {
            for authored in [false, true] {
                let placed = placed_with(
                    &flag,
                    |_| Gameplay { flag_type: Some(ty), team: Some(2), ..Default::default() },
                    |_| Item::Equipment,
                    |_| false,
                    None,
                    |_| authored.then(Area::plate),
                );
                let mesh = placed[0].rest_mesh(&palette);
                let counts = if authored { (game_markers::area::SEGMENTS, 0) } else { (0, 1) };
                assert_eq!((mesh.lines.len(), mesh.tris.len()), counts);
            }
        }
    }

    /// Three corners of a hill are one `Hill` at the hull's centre; two
    /// are two. Like the rules host, group by flag type even when identifiers differ.
    #[test]
    fn a_hills_corners_give_one_hill() {
        let corners = [
            flag(0, [0.0, 0.0, 1.0]),
            flag(1, [4.0, 0.0, 1.0]),
            flag(2, [4.0, 4.0, 1.0]),
            flag(3, [0.0, 4.0, 1.0]),
            flag(4, [50.0, 0.0, 0.0]),
            flag(5, [52.0, 0.0, 0.0]),
        ];
        let fields = [(11, 0), (11, 0), (11, 1), (11, 1), (12, 1), (12, 1)];
        let out = placed(
            &corners,
            |m| Gameplay {
                flag_type: Some(fields[m.index].0),
                identifier: Some(fields[m.index].1),
                team: Some(2),
                ..Gameplay::default()
            },
            |_| Item::Weapon,
            |_| false,
            None,
        );
        // One hill of four corners, then two lone corners of hill 2.
        assert_eq!(out.len(), 3);
        let hill = &out[0];
        assert_eq!(hill.marker.kind.name(), "hill");
        assert_eq!(hill.members.len(), 4);
        assert_eq!(hill.id, "netgame_flags[0]");
        assert_eq!(hill.area_from, Some("corners"));
        assert_eq!(hill.place.at, [2.0, 2.0, 1.0]);
        assert_eq!(hill.marker.team, Some(2));
        assert!(matches!(&hill.marker.kind, Kind::Hill(a) if matches!(a.shape, game_markers::Shape::Path(_))));
        for lone in &out[1..] {
            assert_eq!(lone.members.len(), 1);
            assert_eq!(lone.area_from, Some("default"));
            assert!(matches!(&lone.marker.kind, Kind::Hill(a) if *a == Area::default()));
        }
    }

    /// Lockout's second hill, eight flags of type 12 and identifier 0 on
    /// the disc, is one hill on Halo 2's ring through them
    /// (`Area::of_hill`), with a point at each flag and its strip on the
    /// ring.
    #[test]
    fn lockouts_eight_hill_flags_are_one_hill_on_the_retail_ring() {
        let at = [
            [6.53, 0.24, -5.84],
            [8.75, 0.23, -5.84],
            [8.85, 0.15, -5.84],
            [8.85, -2.98, -5.84],
            [8.78, -3.06, -5.84],
            [6.5, -3.06, -5.84],
            [6.43, -3.0, -5.84],
            [6.44, 0.13, -5.84],
        ];
        let flags: Vec<_> = at.iter().enumerate().map(|(i, p)| flag(i, *p)).collect();
        let out = placed(
            &flags,
            |_| Gameplay {
                flag_type: Some(12),
                identifier: Some(0),
                team: Some(0),
                ..Gameplay::default()
            },
            |_| Item::Weapon,
            |_| false,
            None,
        );
        assert_eq!(out.len(), 1);
        let hill = &out[0];
        let (centre, area) = Area::of_hill(&at).unwrap();
        assert_eq!(hill.place.at, centre);
        assert!(matches!(&hill.marker.kind, Kind::Hill(a) if *a == area));
        assert!(matches!(&area.shape, game_markers::Shape::Path(p) if p.len() == 32));
        assert_eq!(hill.members.len(), 8);
        assert_eq!(hill.corners, at.to_vec());
        // A point at each flag in the edit form, an octahedron's eight
        // faces each; the rest form is the outline alone.
        let palette = Palette::default();
        let mut bare = hill.clone();
        bare.corners.clear();
        assert_eq!(
            hill.mesh(&palette, false).tris.len(),
            bare.mesh(&palette, false).tris.len() + 8 * 8
        );
        assert_eq!(hill.rest_mesh(&palette), bare.rest_mesh(&palette));
        let strip = hill.boundary().unwrap().strip(&hill.boundary_place(), palette.neutral, AreaState::Rest);
        assert_eq!(strip.len(), 3 * (2 * 33 - 2));
    }

    /// A flag with an area is one hill at the flag with that area, and
    /// is no corner of a hull; its neighbours' corners still pair up.
    #[test]
    fn a_flag_with_an_area_is_one_hill_at_the_flag() {
        let flags = [
            flag(0, [10.0, 0.0, 0.0]),
            flag(1, [20.0, 0.0, 0.0]),
            flag(2, [24.0, 0.0, 0.0]),
        ];
        let l = Area::radius(5.0);
        let out = placed_with(
            &flags,
            |_| Gameplay {
                flag_type: Some(11),
                identifier: Some(0),
                ..Gameplay::default()
            },
            |_| Item::Weapon,
            |_| false,
            None,
            |m| (m.index == 0).then(|| l.clone()),
        );
        // The shaped flag, then the two lone corners (no hull of two).
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].place.at, [10.0, 0.0, 0.0]);
        assert_eq!(out[0].area_from, None);
        assert!(matches!(&out[0].marker.kind, Kind::Hill(a) if *a == l));
        assert!(out[1..].iter().all(|p| p.area_from == Some("default")));
    }

    fn flags(at: &[Vec3], fields: &[(i64, i64, i64)]) -> Vec<Placed> {
        let markers: Vec<_> = at.iter().enumerate().map(|(i, p)| flag(i, *p)).collect();
        placed(
            &markers,
            |m| Gameplay {
                flag_type: Some(fields[m.index].0),
                team: Some(fields[m.index].1),
                identifier: Some(fields[m.index].2),
                ..Gameplay::default()
            },
            |_| Item::Weapon,
            |_| false,
            None,
        )
    }

    /// A goal's ring reaches the farthest of its size flags, which draw none
    /// of their own; another team's flags do not count, and a goal alone
    /// keeps the plate.
    #[test]
    fn a_goal_takes_its_ring_from_its_size_flags() {
        let out = flags(
            &[[0.0; 3], [3.0, 0.0, 0.5], [0.0, 2.0, 0.0], [9.0, 0.0, 0.0], [50.0, 0.0, 0.0], [51.0, 0.0, 0.0]],
            &[(3, 0, 0), (3, 0, 1), (3, 0, 1), (3, 0, 2), (3, 1, 0), (1, 1, 1)],
        );
        assert_eq!(out.len(), 6);
        assert_eq!(out[0].area_from, Some("flags"));
        let area = out[0].marker.kind.area().unwrap();
        assert_eq!(area.shape, game_markers::Shape::Radius(3.0));
        assert!((area.above - 1.4).abs() < 1e-6);
        assert!((out[0].boundary().unwrap().radius() - 3.0).abs() < 1e-4);
        for size in &out[1..3] {
            assert!(size.goal == GoalRole::Sizes && size.boundary().is_none(), "{}", size.id);
        }
        // Identifier 2 sizes a second goal, and team 0 has none.
        assert_eq!(out[3].goal, GoalRole::Unused);
        // Team 1's goal has no size flag: the plate, still a ring in play.
        assert_eq!(out[4].area_from, Some("default"));
        assert!(out[4].shown_area().is_none() && out[4].boundary().is_some());
        // A lone return with identifier 1 sizes nothing.
        assert!(out[5].goal == GoalRole::Unused && out[5].boundary().is_some());
    }

    /// A team's second goal is its second flag with identifier 0, sized by
    /// identifier 2; a third is never used, nor a flag no rule names.
    #[test]
    fn a_teams_second_goal_is_its_second_flag_and_takes_identifier_two() {
        let at = [[0.0; 3], [20.0, 0.0, 0.0], [40.0, 0.0, 0.0], [3.0, 0.0, 0.0], [20.0, 5.0, 0.0]];
        let out = flags(&at, &[(3, 0, 0), (3, 0, 0), (3, 0, 0), (3, 0, 1), (3, 0, 2)]);
        let radius = |p: &Placed| p.boundary().map(|b| b.radius());
        assert!((radius(&out[0]).unwrap() - 3.0).abs() < 1e-4);
        assert!((radius(&out[1]).unwrap() - 5.0).abs() < 1e-4);
        use GoalRole::{Own, Sizes, Unused};
        assert_eq!(out.iter().map(|p| p.goal).collect::<Vec<_>>(), [Own, Own, Unused, Sizes, Sizes]);
    }

    /// Each rule picks its own goals: a goal for a neutral bomb is not the
    /// second goal of the goals for several.
    #[test]
    fn a_goal_counts_only_in_the_rules_its_bits_name() {
        let at = [[0.0; 3], [20.0, 0.0, 0.0], [40.0, 0.0, 0.0], [24.0, 0.0, 0.0]];
        let markers: Vec<_> = at.iter().enumerate().map(|(i, p)| flag(i, *p)).collect();
        let (bits, ids) = ([1, 4, 0, 4], [0, 0, 0, 1]);
        let out = placed(
            &markers,
            |m| Gameplay {
                flag_type: Some(3),
                team: Some(0),
                identifier: Some(ids[m.index]),
                rules: Some(bits[m.index]),
                ..Gameplay::default()
            },
            |_| Item::Weapon,
            |_| false,
            None,
        );
        use GoalRole::{Own, Sizes, Unused};
        assert_eq!(out.iter().map(|p| p.goal).collect::<Vec<_>>(), [Own, Own, Unused, Sizes]);
        assert!((out[0].boundary().unwrap().radius() - 0.5).abs() < 1e-4, "no size flag for several bombs");
        assert!((out[1].boundary().unwrap().radius() - 4.0).abs() < 1e-4);
    }

    /// A race checkpoint is the rules' ball, numbered by its team field and
    /// in no team's colour.
    #[test]
    fn a_race_checkpoint_is_numbered_by_its_team_field() {
        let out = flags(&[[1.0, 2.0, 3.0]], &[(6, 4, 0)]);
        let p = &out[0];
        assert_eq!(p.marker.kind, Kind::Checkpoint(Area::sphere(1.5)));
        assert_eq!((p.marker.team, p.number, p.area_from), (None, Some(4), Some("rules")));
        assert_eq!(p.boundary().unwrap().height, 0.6);
    }

    /// A tilted flag's boundary stands upright on its heading.
    #[test]
    fn a_boundary_stands_upright_whatever_its_flags_tilt() {
        let mut m = flag(0, [1.0, 2.0, 3.0]);
        m.axes = rotation([0.7, 0.4, 0.2]);
        let out = placed(
            &[m],
            |_| Gameplay { flag_type: Some(10), ..Gameplay::default() },
            |_| Item::Weapon,
            |_| false,
            None,
        );
        let place = out[0].boundary_place();
        assert_eq!((place.at, place.up), ([1.0, 2.0, 3.0], [0.0, 0.0, 1.0]));
        let [x, y, _] = out[0].place.forward;
        assert!((place.forward[0] * y - place.forward[1] * x).abs() < 1e-5);
    }

    /// The scenario's spawn zones are markers of their own on the spawn
    /// layer, in their one team's colour.
    #[test]
    fn a_spawn_zone_is_a_marker_at_its_outer_radius() {
        let scenario = open(fixture::fixture_with_spawn_zones());
        let out = placed_zones(&scenario.spawn_zones().zones);
        assert_eq!(out.len(), 3);
        let p = &out[0];
        assert_eq!((p.id.as_str(), p.layer, p.zone), ("respawn_zones[0]", LayerId::SpawnPoints, Some(0)));
        assert_eq!((p.marker.kind.name(), p.marker.team), ("respawn_zone", Some(1)));
        assert_eq!(p.boundary().unwrap().inner, Some(2.0));
        assert_eq!(p.rest_colour(&Palette::default()), Palette::default().teams[1]);
        assert_eq!(out[1].marker.team, None);
        assert_eq!(out[2].marker.kind.name(), "initial_spawn_zone");
    }

    /// The invented volumes draw a box a layer each kind they are, at
    /// their middle and on their axes.
    #[test]
    fn a_volume_is_a_box_at_its_middle_in_each_layer_it_is() {
        let scenario = open(fixture::fixture_with_volumes());
        let all = of(&scenario, true);
        let boxes: Vec<_> = all.iter().filter(|p| p.volume.is_some()).collect();
        // Volume 0 is a trigger and a BSP switch, volume 1 a trigger and a
        // kill trigger.
        assert_eq!(boxes.len(), 4);
        let layers: Vec<_> = boxes.iter().map(|p| (p.volume.unwrap(), p.layer)).collect();
        for want in [
            (0, LayerId::Volume(VolumeKind::Trigger)),
            (0, LayerId::Volume(VolumeKind::BspSwitch)),
            (1, LayerId::Volume(VolumeKind::Trigger)),
            (1, LayerId::Volume(VolumeKind::Kill)),
        ] {
            assert!(layers.contains(&want), "{want:?}");
        }
        let first = boxes.iter().find(|p| p.volume == Some(0)).unwrap();
        assert_eq!(first.place.at, [102.0, 102.0, 2.0]);
        assert!(matches!(
            &first.marker.kind,
            Kind::Volume(_, Solid::Box { half }) if *half == [2.0, 2.0, 2.0]
        ));
        // The second is turned a quarter: its marker's x is the world's y.
        let second = boxes.iter().find(|p| p.volume == Some(1)).unwrap();
        assert!(second.place.forward[1] > 0.99);
        let (lo, hi) = second.bounds().unwrap();
        assert!((hi[1] - lo[1] - 6.0).abs() < 1e-4, "{lo:?} {hi:?}");
    }

    /// A volume's floor grid draws only while it is selected: unselected,
    /// its floor has just the four edges of its footprint.
    #[test]
    fn an_unselected_volume_draws_no_floor_grid() {
        let scenario = open(fixture::fixture_with_volumes());
        let all = of(&scenario, true);
        let palette = Palette::default();
        let kill = LayerId::Volume(VolumeKind::Kill);
        let grid = |lines: &[Vertex], alpha: f32| lines.iter().filter(|v| v.alpha == alpha).count();
        let picked = overlays(&all, &palette, |p| p.layer == kill);
        assert!(
            grid(&picked[&kill].1, game_markers::look::GRID_ALPHA) > 0,
            "selected, the box has its floor grid"
        );
        let plain = overlays(&all, &palette, |_| false);
        let lines = &plain[&kill].1;
        assert_eq!(lines.len(), 8, "two endpoints on each of four floor edges");
        assert!(plain[&kill].0.is_empty());
        assert_eq!(grid(lines, game_markers::look::GRID_ALPHA), 0);
    }

    #[test]
    fn overlay_vertices_keep_the_wall_gradient_and_line_opacity() {
        let mesh = Kind::wall(&Area::default(), [0.2, 0.5, 1.0]);
        let (faces, lines) = vertices(&mesh);
        let alphas: Vec<_> = faces.iter().map(|v| v.alpha).collect();
        assert!(alphas.contains(&game_markers::form::WALL_LOW));
        assert!(alphas.contains(&game_markers::form::WALL_HIGH));
        assert_eq!(
            alphas,
            mesh.tris.iter().flat_map(|t| t.colours.map(|c| c[3])).collect::<Vec<_>>()
        );
        for (pair, line) in lines.chunks_exact(2).zip(&mesh.lines) {
            assert!(pair.iter().all(|v| v.alpha == line.colour[3]));
        }
    }

    /// The overlays hold each marker's own lines and faces in its layer,
    /// and a selected marker is white.
    #[test]
    fn overlays_split_by_layer_and_a_selected_marker_is_white() {
        let scenario = open(fixture::fixture());
        let all = of(&scenario, false);
        let palette = Palette::default();
        let overlays = overlays(&all, &palette, |p| p.layer == LayerId::Flags);
        assert_eq!(overlays.len(), 3);
        let (faces, lines) = &overlays[&LayerId::Flags];
        let flag = all.iter().find(|p| p.layer == LayerId::Flags).unwrap();
        let mesh = flag.mesh(&palette, true);
        assert_eq!(lines.len(), mesh.lines.len() * 2);
        assert_eq!(faces.len(), mesh.tris.len() * 3);
        assert!(lines.iter().chain(faces).all(|v| v.color == SELECTED));
        let (_, spawn_lines) = &overlays[&LayerId::SpawnPoints];
        assert!(spawn_lines.iter().all(|v| v.color != SELECTED));
        let tint = palette.teams[1];
        assert!(spawn_lines.iter().all(|v| v.color == tint));
        assert_eq!(layers().count(), 6);
    }

    /// The extra lines `mesh_turned` adds past the form's own: the plate.
    fn plate_points(kind: &Kind, form: Form, place: &Place, eye: Vec3) -> Vec<Vec3> {
        let base = kind.mesh_in(form, [1.0; 3]).placed(place);
        let turned = mesh_turned(kind, [1.0; 3], None, form, place, eye);
        assert_eq!(&turned.lines[..base.lines.len()], &base.lines[..]);
        turned.lines[base.lines.len()..]
            .iter()
            .flat_map(|l| [l.a, l.b])
            .collect()
    }

    /// A plate stands in the upright plane that faces the eye, and its
    /// size doubles from 8 to 16 world units away.
    #[test]
    fn a_plate_faces_the_eye_and_doubles_from_eight_to_sixteen_units() {
        let kind = Kind::Spawn(SpawnUse::Respawn);
        let place = Place::facing([1.0, 2.0, 0.0], 0.0);
        let at = place.point(kind.plate_at().unwrap());
        let across = |eye: Vec3, d: [f32; 2]| {
            // How far the plate's points are from the plane through its
            // centre that faces `eye`, and how wide it is along it.
            let points = plate_points(&kind, Form::Edit, &place, eye);
            assert!(!points.is_empty());
            let off = points
                .iter()
                .map(|p| ((p[0] - at[0]) * d[0] + (p[1] - at[1]) * d[1]).abs())
                .fold(0.0_f32, f32::max);
            let wide = points
                .iter()
                .map(|p| ((p[0] - at[0]) * -d[1] + (p[1] - at[1]) * d[0]).abs())
                .fold(0.0_f32, f32::max);
            (off, wide)
        };
        // From the north, then from the east, at the plate's height.
        for d in [[0.0, 1.0], [1.0, 0.0]] {
            let eye = [at[0] + 8.0 * d[0], at[1] + 8.0 * d[1], at[2]];
            let (off, wide) = across(eye, d);
            // The icon stands a hair in front of its plate, no more.
            assert!(off < 0.01, "{d:?}: {off}");
            assert!(wide > game_markers::form::PLATE * 0.9, "{d:?}: {wide}");
        }
        let (_, at8) = across([at[0], at[1] + 8.0, at[2]], [0.0, 1.0]);
        let (_, at16) = across([at[0], at[1] + 16.0, at[2]], [0.0, 1.0]);
        assert!((at16 / at8 - 2.0).abs() < 0.01, "{at8} {at16}");
        // Nearer than eight units it keeps its size in the world.
        let (_, at4) = across([at[0], at[1] + 4.0, at[2]], [0.0, 1.0]);
        assert!((at4 / at8 - 1.0).abs() < 0.01, "{at4} {at8}");
    }

    /// An eye straight over the plate gives it the marker's front, not a
    /// broken turn.
    #[test]
    fn a_plate_under_the_eye_keeps_the_markers_front() {
        let kind = Kind::Spawn(SpawnUse::Respawn);
        let place = Place::facing([0.0; 3], 0.0);
        let at = place.point(kind.plate_at().unwrap());
        let points = plate_points(&kind, Form::Edit, &place, [at[0], at[1], at[2] + 20.0]);
        assert!(points.iter().all(|p| p.iter().all(|c| c.is_finite())));
    }

    /// The play form has a plate where the table says: none for a spawn,
    /// the capture plate alone for a flag return, the plate too for a
    /// territory; the edit form has one for each.
    #[test]
    fn the_play_form_turns_a_plate_only_where_it_has_one() {
        let place = Place::facing([0.0; 3], 0.0);
        let eye = [10.0, 0.0, 5.0];
        let spawn = Kind::Spawn(SpawnUse::Respawn);
        assert!(mesh_turned(&spawn, [1.0; 3], None, Form::Play, &place, eye).is_empty());
        let plate = Kind::FlagReturn(Area::plate());
        assert!(plate_points(&plate, Form::Play, &place, eye).is_empty());
        assert!(!mesh_turned(&plate, [1.0; 3], None, Form::Play, &place, eye).is_empty());
        assert!(!plate_points(&plate, Form::Edit, &place, eye).is_empty());
        let territory = Kind::Territory(Area::default());
        assert!(!plate_points(&territory, Form::Play, &place, eye).is_empty());
    }

    #[test]
    fn play_with_no_eye_filters_the_pad_but_keeps_the_objective_boundary() {
        let scenario = open(fixture::fixture());
        let entries = of(&scenario, false);
        let palette = Palette::default();
        for mut p in entries {
            if matches!(p.marker.kind, Kind::Item(_)) {
                assert!(p.mesh_toward(&palette, false, Form::Play, None).is_empty());
                p.modelled_item = true;
                assert!(p.mesh_toward(&palette, false, Form::Play, None).is_empty());
                assert!(!p.mesh_toward(&palette, false, Form::Edit, None).is_empty());
            } else if matches!(p.marker.kind, Kind::Spawn(_)) {
                assert!(p.mesh_toward(&palette, false, Form::Play, None).is_empty());
                p.marker.kind = Kind::FlagReturn(Area::plate());
                let capture = p.marker.kind.mesh_in(Form::Play, p.marker.colour(&palette));
                assert!(!capture.is_empty());
                assert_eq!(p.mesh_toward(&palette, false, Form::Play, None), capture.placed(&p.place));
            }
        }
    }

    /// A placed marker with no eye is the front-facing mesh, and with a
    /// near one it has the same pieces turned.
    #[test]
    fn a_placed_marker_without_an_eye_is_its_front_facing_mesh() {
        let scenario = open(fixture::fixture());
        let all = of(&scenario, false);
        let palette = Palette::default();
        for p in &all {
            assert_eq!(p.mesh_toward(&palette, false, Form::Edit, None), p.mesh(&palette, false));
            // Near enough that the plate is drawn (inside PLATE_HIDE).
            let at = p.place.at;
            let toward = p.mesh_toward(&palette, false, Form::Edit, Some([at[0] + 6.0, at[1] + 6.0, at[2] + 2.0]));
            assert_eq!(toward.lines.len(), p.mesh(&palette, false).lines.len());
            assert_eq!(toward.tris.len(), p.mesh(&palette, false).tris.len());
        }
    }
}
