//! What each build answers for the viewport its own way
//! (docs/apps/studio-web/viewport-desk.md, "Shape"): `App` over the files
//! and the running game, the browser's shell over what the page has.
//! [`super::ViewportView::draw`] takes a [`Stage`] and nothing else of the
//! program round it.

use std::cell::RefCell;
use std::sync::Arc;

use ::content::fog_doc::{Drift, Place, Shape as MistShape};
#[cfg(feature = "native")]
use agent_proto_render::PickRecord;
#[cfg(feature = "native")]
use assets::ResourceFiles;
use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Ray, Vec3};
use scenario_edit::{BlockKind, MapSource};
use water_edit::{Body, Shape, Waters};

use super::StageAction;
use super::cloud_marks::CloudSeen;
use super::desk::{Desk, DeskMut};
use super::gizmo_mark::GizmoMark;
use super::left_behind::Own;
use super::live_records::Hit;
use super::mirror::ModelBounds;
use super::placed::Placed;
use crate::app::Refused;
use crate::app::clouds_hands::CloudGrip;
use crate::app::environment::{EnvState, SkyPick};
use crate::app::level_fog::FogView;
use crate::app::mist_places::{Hold, Placing};
use crate::app::pools::Way;
use crate::app::sky_pick::Lights;
#[cfg(feature = "native")]
use crate::app::{
    interact::{Payload, Target},
    tag_browse::AnyMap,
    world_pick::{Picked, Source},
};
use crate::camera::CameraMode;

/// What holds the level the viewport edits. The calls without a body are
/// the ones no viewport works without; a build that has none of the rest
/// takes their answers as they are.
pub(crate) trait Stage {
    fn desk(&self) -> Desk<'_>;
    /// Made for one call or one frame.
    fn desk_mut(&mut self) -> DeskMut<'_>;
    /// Runs one command at once, so a drag shows in the frame that made it.
    fn dispatch(&mut self, action: StageAction);
    /// [`Self::dispatch`], answering why the command did nothing. It never
    /// drops unsaved edits.
    fn perform(&mut self, action: StageAction) -> Result<(), Refused>;
    /// What dropping `payload` on `target` does, or why it does nothing.
    #[cfg(feature = "native")]
    fn drop_check(&self, payload: &Payload, target: &Target) -> Result<String, String>;
    /// The free camera's speed, in world units a second.
    fn fly_speed(&self) -> f32;
    fn set_fly_speed(&mut self, speed: f32);

    /// The model of a tag the level places, asked for the first time it is
    /// wanted.
    fn own_model(&mut self, _tag: map::TagId) -> Own {
        Own::None
    }

    /// The viewport is about to draw over a picture of this aspect.
    fn begin_world(&mut self, _aspect: f32) {}

    /// The running game, while there is one.
    fn live(&self) -> Option<&dyn Live> {
        None
    }
    fn live_mut(&mut self) -> Option<&mut dyn Live> {
        None
    }
    /// The level's time of day and clouds, where they can be changed.
    fn sky(&self) -> Option<&dyn Sky> {
        None
    }
    fn sky_mut(&mut self) -> Option<&mut dyn Sky> {
        None
    }

    /// The water the level has of its own, where it can be changed.
    fn pools(&mut self) -> Option<&mut dyn Pools> {
        None
    }

    /// The level's air and mist, while the Fog tool is in hand.
    fn fogs(&mut self) -> Option<&mut dyn Fogs> {
        None
    }

    /// The mists that stand somewhere, while the Fog tool is in hand and they
    /// are drawn.
    fn mists(&mut self) -> Option<&mut dyn Mists> {
        None
    }

    /// Where the light `id` of the Lighting tool's list stands.
    fn light_position(&mut self, _id: &str) -> Option<Vec3> {
        None
    }
    /// Moves the light `id` to `to`, one undo step.
    fn move_light(&mut self, _id: &str, _to: Vec3) -> Result<(), String> {
        Err("no light can be moved here".into())
    }
    /// Picks the light `id`, or none.
    fn pick_light(&mut self, _id: Option<String>) {}
    /// Puts the Light tool's next light where `ray` met the level, `at`.
    fn lay_light(&mut self, _at: Vec3, _ray: Vec3) -> Result<(), String> {
        Err("no light can be put here".into())
    }

    /// The Scatter tool's brush may have laid a stroke of the palettes'
    /// things: they count as used.
    fn brush_laid(&mut self) {}

    /// An item of the Forge palette waits for a click on the level.
    fn forge_armed(&self) -> bool {
        false
    }
    /// The block the armed item is placed in.
    fn forge_block(&self) -> Option<BlockKind> {
        None
    }
    /// Places the armed item at `hit`, and keeps it armed for `repeat`.
    fn forge_place(&mut self, _hit: Option<Vec3>, _repeat: bool) {}
    fn forge_disarm(&mut self) {}
    fn forge_dragging(&self) -> bool { false }
    fn forge_drop(&mut self, _ui: &Ui, _bounds: [[f32; 2]; 2], _hit: Option<Vec3>) -> bool { false }

    /// The asset of the camera track open in its editor.
    fn camera_track_opened(&self) -> Option<String> {
        None
    }
    /// One frame of a drag: the track's point `index` at `offset`.
    fn camera_track_gesture(&mut self, _index: usize, _offset: Vec3) {}
    fn camera_track_end_gesture(&mut self) {}
    /// Looks along the track at `pitch` degrees.
    fn camera_track_scrub(&mut self, _pitch: f32) {}

    /// The menu of the camera track `asset`'s points, as the popup `id`.
    fn camera_track_menu(&mut self, _ui: &Ui, _asset: &str, _id: &str) {}
    /// The menu of a package cinematic's handles, as the popup `id`.
    fn authored_menu(&mut self, _ui: &Ui, _id: &str) {}
}

/// The water a level has of its own. What cannot be done is said, and
/// changes nothing.
pub(crate) trait Pools {
    fn waters(&self) -> Option<&Waters>;
    fn picked(&self) -> Option<&Body>;
    /// `at` on the ground water runs over; `None` where there is none.
    fn on_ground(&self, at: [f32; 2]) -> Option<Vec3>;
    /// The body `ray` meets before the ground at `ground`.
    fn at(&mut self, ray: &Ray, ground: Option<Vec3>) -> Option<String>;
    /// The heights at which water at `at` would run over.
    fn holds(&self, at: [f32; 2]) -> Vec<f32>;

    fn pick(&mut self, id: Option<String>);
    /// Changes a body.
    fn put(&mut self, body: Body);
    /// All changes of one numbered drag are one step of Undo.
    fn put_drag(&mut self, body: Body, gesture: u64);
    /// New water of a shape, which is picked.
    fn lay(&mut self, shape: Shape);
    /// Takes a tool of the bar in hand.
    fn take(&mut self, way: Way);
    /// A copy of the picked body on the other side of the line from `a` to `b`.
    fn mirror(&mut self, a: [f32; 2], b: [f32; 2]);
    /// The picked body, or the next one made, looks like the body `id`.
    fn take_look(&mut self, id: &str);
    /// New water that fills the ground round `at`.
    fn fill(&mut self, at: Vec3);
    /// The stream that was drawn is laid.
    fn run(&mut self);
    /// Takes the picked corner out, or the picked body.
    fn remove(&mut self);
}

/// The level's air and mist, by the two handles in the picture. What cannot be
/// done is said, and changes nothing.
pub(crate) trait Fogs {
    /// The height the mist lies to; `None` with none.
    fn mist_height(&self) -> Option<f32>;
    fn set_mist_height(&mut self, z: f32);
    /// How far one sees; `None` in clear air.
    fn sight(&self) -> Option<f32>;
    fn set_sight(&mut self, far: f32);
    /// A distance the Fog pane's curve is pointed at.
    fn ringed(&self) -> Option<f32>;
    /// How far one sees in the mist in hand while that is pointed at, and the
    /// place the pointer last was on the ground, else the mist's middle.
    fn within(&self) -> Option<(Option<Vec3>, f32)>;
    /// How the patches of the mist in hand go by, and where in it that is
    /// shown; `None` for the mist over all of the level, and all of it `None`
    /// for mist that is even.
    fn drift(&self) -> Option<(Option<Vec3>, Drift)>;
    fn set_drift(&mut self, drift: Drift);
    /// The line in which the mist's top meets the ground and the walls, as
    /// far as an eye sees it.
    fn shore(&mut self, eye: Vec3) -> Arc<Vec<[Vec3; 2]>>;
    /// The ground under a place of the map, nearest to a height.
    fn under(&mut self, at: [f32; 2], near: f32) -> Option<f32>;
    fn held(&self) -> Option<super::fog_tool::Drag>;
    /// Holds a handle, or lets go: the drag is one step of Undo.
    fn hold(&mut self, drag: Option<super::fog_tool::Drag>);
}

/// The mists that stand somewhere on a level. What cannot be done is said, and
/// changes nothing.
pub(crate) trait Mists {
    fn placing(&self) -> &Placing;
    fn placing_mut(&mut self) -> &mut Placing;
    fn mists(&self) -> &[Place];
    fn picked(&self) -> Option<&Place>;
    /// The hour they are shown and changed at.
    fn hour(&self) -> f32;
    /// Where `ray` meets the level.
    fn ground(&self, ray: &Ray) -> Option<Vec3>;
    /// The mist `ray` goes into before the ground at `ground`.
    fn at(&self, ray: &Ray, ground: Option<Vec3>) -> Option<String>;

    /// Holds something of a mist, or lets go: the drag is one step of Undo.
    fn hold(&mut self, hold: Option<Hold>);
    /// Changes a mist.
    fn put(&mut self, place: Place);
    /// The floor of the picked one, or its ceiling, at the hour.
    fn set_end(&mut self, floor: bool, z: f32);
    /// New mist of a shape on ground near a height, which is picked.
    fn lay(&mut self, shape: MistShape, near: f32);
    /// New mist that fills the low place round `at`.
    fn fill(&mut self, at: Vec3);
    /// The brush went over these places, on ground near `z`.
    fn dab(&mut self, dabs: &[[f32; 2]], z: f32, thin: bool);
    /// The outline that was drawn is mist.
    fn close(&mut self);
    /// The picked ceiling goes up by so much, or the level's own mist does.
    fn lift(&mut self, by: f32);
    /// Only the picked one shows, or they all do again.
    fn only(&mut self);
    /// What changed of the picked one has a key at the hour.
    fn key_here(&mut self);
    /// The day goes so many quarters of an hour on, or back.
    fn hour_by(&mut self, quarters: f32);
    /// The picture has so much of the fog, or all of it again.
    fn look(&mut self, view: FogView);
}

/// The level's time of day, its sun and its clouds.
pub(crate) trait Sky {
    /// Reads the open level's; false with none open.
    fn ensure(&mut self) -> bool;
    fn state(&self) -> &EnvState;
    /// Where the sun and the moon stand now; `None` with no sky sun.
    fn lights(&mut self) -> Option<Lights>;
    fn has_clouds(&self) -> bool;
    /// Stands the sun at `yaw` and `pitch`, in degrees.
    fn set_sun(&mut self, yaw: f32, pitch: f32) -> Result<(), String>;

    /// What of the sky a click picked.
    fn pick(&mut self, pick: Option<SkyPick>);
    /// The Sky tool pressed the open sky towards `way`, with Command (`more`)
    /// or with Shift (`run`).
    fn click(&mut self, way: [f32; 3], more: bool, run: bool);
    /// A drag over the open sky, which turns what the Sky tool says: it
    /// begins towards a way, is at another (`level`: it goes round and no
    /// higher), and is let go of or put back.
    fn turn_begin(&mut self, from: [f32; 3]) -> Result<(), String>;
    fn turn_to(&mut self, to: [f32; 3], level: bool) -> Result<(), String>;
    fn turn_end(&mut self, put_back: bool) -> Result<(), String>;
    /// Shows why a change did nothing.
    fn say(&mut self, why: String);
    fn open_clouds(&mut self);
    /// The marks of the clouds from `eye`, in a picture that looks `way`,
    /// while the Clouds tab is worked in.
    fn cloud_marks(&mut self, eye: [f32; 3], way: [f32; 3]) -> Option<CloudSeen>;
    /// One of them is taken hold of, goes to where the pointer is, and is let
    /// go of or put back.
    fn clouds_hold(&mut self, grip: CloudGrip, eye: [f32; 3], from: [f32; 3], way: [f32; 3]) -> Result<(), String>;
    fn clouds_pull(&mut self, to: [f32; 3], level: bool) -> Result<(), String>;
    fn clouds_let_go(&mut self, put_back: bool);
}

/// The maps of the open source.
pub(crate) trait MapFiles {
    /// The map the tags on show are of.
    fn shown_name(&self) -> Option<&str>;
    #[cfg(feature = "native")]
    fn open_shown(&self) -> Result<AnyMap, String>;
    /// The bitmaps' and models' bytes of the map on show, with the shared
    /// maps'.
    #[cfg(feature = "native")]
    fn shown_raw(&self) -> Result<ResourceFiles, String>;
    /// The map named `name`, ignoring case, under the name the source has.
    fn map(&self, name: &str) -> Option<(String, MapSource)>;
}

/// The running game's objects, players and views on this picture.
pub(crate) struct LiveScene<'a> {
    pub(crate) sample: &'a live_mirror::Sample,
    /// The live object picked, while the pick stands.
    pub(crate) selected: Option<u32>,
    /// The object types (a bit each) whose placements still have the index
    /// the game loaded them under.
    pub(crate) linked_kinds: u32,
    /// Draw the game views' frustums.
    pub(crate) frustums: bool,
    /// The interpolator's revision; `None` for a sample with no stamp.
    pub(crate) revision: Option<u64>,
    /// The path a played recording's unit has taken.
    pub(crate) path: &'a [Vec3],
    pub(crate) bounds: &'a RefCell<ModelBounds>,
}

/// A running game beside the level. Its map can be another than the open
/// one: [`Self::scene`] and the picks then answer nothing.
pub(crate) trait Live {
    /// What the game shows now, when it runs the open map.
    fn scene(&self) -> Option<LiveScene<'_>>;
    /// The live object along `ray`, in front of the shown level.
    fn pick(&self, ray: &Ray) -> Option<Hit>;
    /// The action that selects what `hit` is on.
    fn pick_action(&self, hit: Hit, extend: bool) -> StageAction;

    fn camera_mode(&self) -> CameraMode;
    /// The camera is flying out of the player's head.
    fn in_flight(&self) -> bool;
    /// Ends the flight and answers the camera to go on from.
    fn leave_flight(&mut self) -> Option<Camera>;
    /// The ray under the pointer and the world revision it is for.
    fn point_ray(&mut self, at: Option<(Ray, u64)>);

    /// Gives the game the marks to draw.
    fn show_marks(&mut self, marks: &Arc<Placed>);
    /// Gives the game the gizmo to draw.
    fn show_gizmo(&mut self, mark: GizmoMark);

    /// What of the game's a press at the picture point `uv` takes, but the
    /// sky.
    #[cfg(feature = "native")]
    fn seen_at(&self, uv: [f32; 2]) -> Option<&PickRecord>;
    /// All that a press at `uv` can take, first to last. `None` before the
    /// game has answered for it.
    #[cfg(feature = "native")]
    fn taken_at(&self, uv: [f32; 2]) -> Option<Vec<PickRecord>>;
    /// Whether the game drew anything but the sky at `uv`.
    #[cfg(feature = "native")]
    fn covered_at(&self, uv: [f32; 2]) -> bool;
    /// Asks the game what it draws at `uv`; `None` stops asking.
    #[cfg(feature = "native")]
    fn hover(&mut self, uv: Option<[f32; 2]>);
    /// Whether the hover is asking.
    #[cfg(feature = "native")]
    fn hovering(&self) -> bool;
    /// Selects what the game answers for `uv` once it does.
    #[cfg(feature = "native")]
    fn click_at(&mut self, uv: [f32; 2]);
    /// What Studio opens for `record`.
    #[cfg(feature = "native")]
    fn source_of(&mut self, record: &PickRecord) -> Source;
    /// The record picked, while the selection is still it.
    #[cfg(feature = "native")]
    fn picked(&self) -> Option<&Picked>;
    #[cfg(feature = "native")]
    fn pick_record(&mut self, record: PickRecord, under: Vec<PickRecord>);
    #[cfg(feature = "native")]
    fn drop_pick(&mut self);
}
