//! The [`App`] as the viewport's stage
//! (docs/apps/studio-web/viewport-desk.md, "Calls each build answers itself").

use std::sync::Arc;

use agent_proto_render::PickRecord;
use dear_imgui_rs::Ui;
use scenario_edit::{BlockKind, MapSource};
use scenario_edit::geometry::{Camera, Ray, Vec3};
use timeline::host_clock::Instant;

use super::environment::{self as env, CycleKind, EnvState, SkyPick};
use super::interact::{Payload, Target};
use super::lighting::{self, Edit};
use super::sky_pick::{self, Lights};
use super::tag_browse::AnyMap;
use super::{App, Refused, clouds};
use super::world_pick::{Picked, Source, taken};
use super::world_tool::WorldTool;
use crate::play::presence::CameraMode;
use crate::play::presence::gizmo::GizmoMark;
use crate::play::presence::placements::Placed;
use crate::play::select::{self, Hit};
use crate::viewport::StageAction;
use crate::ui::{camera_track, forge_palette};
use crate::viewport::desk::{Desk, DeskMut};
use crate::viewport::mirror::Scene;
use crate::viewport::stage::{Live, LiveScene, MapFiles, Sky, Stage};

impl Stage for App {
    fn desk(&self) -> Desk<'_> {
        App::desk(self)
    }

    fn desk_mut(&mut self) -> DeskMut<'_> {
        App::desk_mut(self)
    }

    fn dispatch(&mut self, action: StageAction) {
        self.stage_dispatch(action);
    }

    fn perform(&mut self, action: StageAction) -> Result<(), Refused> {
        self.stage_perform(action)
    }

    fn drop_check(&self, payload: &Payload, target: &Target) -> Result<String, String> {
        App::drop_check(self, payload, target)
    }

    fn fly_speed(&self) -> f32 {
        App::fly_speed(self)
    }

    fn set_fly_speed(&mut self, speed: f32) {
        App::set_fly_speed(self, speed);
    }

    fn begin_world(&mut self, aspect: f32) {
        self.sync_map_text();
        self.frame.picture_aspect = Some(aspect);
        // The cloud state the game reads is the open map's layer, as the
        // Clouds panels say (`clouds::drawn`), whichever route changed it.
        clouds::sync(self);
    }

    fn live(&self) -> Option<&dyn Live> {
        Some(self)
    }

    fn live_mut(&mut self) -> Option<&mut dyn Live> {
        Some(self)
    }

    fn sky(&self) -> Option<&dyn Sky> {
        Some(self)
    }

    fn sky_mut(&mut self) -> Option<&mut dyn Sky> {
        Some(self)
    }

    fn pools(&mut self) -> Option<&mut dyn crate::viewport::stage::Pools> {
        Some(self)
    }

    fn fogs(&mut self) -> Option<&mut dyn crate::viewport::stage::Fogs> {
        (self.world_tool() == WorldTool::Fog).then_some(self as &mut dyn crate::viewport::stage::Fogs)
    }

    fn mists(&mut self) -> Option<&mut dyn crate::viewport::stage::Mists> {
        let there = self.world_tool() == WorldTool::Fog && self.mist_off().is_none();
        there.then_some(self as &mut dyn crate::viewport::stage::Mists)
    }

    fn light_position(&mut self, id: &str) -> Option<Vec3> {
        lighting::find(self, id)?.position
    }

    fn move_light(&mut self, id: &str, to: Vec3) -> Result<(), String> {
        lighting::edit(self, id, &Edit { position: Some(to), ..Edit::default() }, false).map(drop)
    }

    fn pick_light(&mut self, id: Option<String>) {
        App::light_pick(self, id);
    }

    fn lay_light(&mut self, at: Vec3, ray: Vec3) -> Result<(), String> {
        self.light_lay(at, ray)
    }

    fn brush_laid(&mut self) {
        App::brush_laid(self);
    }

    fn forge_armed(&self) -> bool {
        forge_palette::armed(self)
    }

    fn forge_block(&self) -> Option<BlockKind> {
        forge_palette::armed_block(self)
    }

    fn forge_place(&mut self, hit: Option<Vec3>, repeat: bool) {
        forge_palette::place_at_hit(self, hit, repeat);
    }

    fn forge_disarm(&mut self) {
        self.forge_variants.armed = None;
    }

    fn camera_track_opened(&self) -> Option<String> {
        App::camera_track_opened(self)
    }

    fn camera_track_gesture(&mut self, index: usize, offset: Vec3) {
        App::camera_track_gesture(self, index, offset);
    }

    fn camera_track_end_gesture(&mut self) {
        App::camera_track_end_gesture(self);
    }

    fn camera_track_scrub(&mut self, pitch: f32) {
        crate::api::camera_track::scrub_at(pitch);
    }

    fn camera_track_menu(&mut self, ui: &Ui, asset: &str, id: &str) {
        camera_track::point_menu(ui, self, asset, id);
    }

    fn authored_menu(&mut self, ui: &Ui, id: &str) {
        crate::ui::cinematic_menu(ui, self, id);
    }
}

impl Sky for App {
    fn ensure(&mut self) -> bool {
        env::ensure(self).is_ok()
    }

    fn state(&self) -> &EnvState {
        &self.pairing.environment
    }

    fn lights(&mut self) -> Option<Lights> {
        sky_pick::lights(self, Instant::now())
    }

    fn scripted_by(&mut self) -> Option<String> {
        env::scripted_by(self)
    }

    fn speeds(&mut self) -> [(&'static str, f32); 5] {
        env::speeds(self)
    }

    fn has_clouds(&self) -> bool {
        sky_pick::has_clouds(self)
    }

    fn cover(&mut self) -> Option<(f32, bool)> {
        clouds::cover(self)
    }

    fn set_hour(&mut self, hour: f32) -> Result<(), String> {
        env::set_hour(self, hour).map(drop)
    }

    fn set_kind(&mut self, kind: CycleKind) -> Result<(), String> {
        env::set_kind(self, kind).map(drop)
    }

    fn set_playing(&mut self, on: bool) -> Result<(), String> {
        env::set_playing(self, on).map(drop)
    }

    fn set_speed(&mut self, minutes: f32) -> Result<(), String> {
        env::set_speed(self, minutes).map(drop)
    }

    fn set_sun(&mut self, yaw: f32, pitch: f32) -> Result<(), String> {
        env::set_sun(self, yaw, pitch).map(drop)
    }

    fn reset_sun(&mut self) -> Result<(), String> {
        env::reset_sun(self).map(drop)
    }

    fn set_cover(&mut self, cover: Option<f32>, begin: bool) -> Result<(), String> {
        clouds::set_cover(self, cover, begin).map(drop)
    }

    fn pick(&mut self, pick: Option<SkyPick>) {
        self.pairing.environment.picked = pick;
    }

    fn click(&mut self, way: [f32; 3], more: bool, run: bool) {
        use super::sky_list::Press;
        self.sky_click(way, if more { Press::More } else if run { Press::Run } else { Press::One });
    }

    fn turn_begin(&mut self, from: [f32; 3]) -> Result<(), String> {
        self.sky_turn_begin(from)
    }

    fn turn_to(&mut self, to: [f32; 3], level: bool) -> Result<(), String> {
        self.sky_turn_to(to, level)
    }

    fn turn_end(&mut self, put_back: bool) -> Result<(), String> {
        self.sky_turn_end(put_back)
    }

    fn say(&mut self, why: String) {
        self.pairing.environment.said = Some(why);
    }

    fn open_clouds(&mut self) {
        clouds::open_editor(self);
    }
}

impl MapFiles for App {
    fn shown_name(&self) -> Option<&str> {
        self.shown_map_name()
    }

    fn open_shown(&self) -> Result<AnyMap, String> {
        self.open_shown_map()
    }

    fn shown_raw(&self) -> Result<assets::ResourceFiles, String> {
        self.shown_raw_files()
    }

    fn map(&self, name: &str) -> Option<(String, MapSource)> {
        let source = self.source()?;
        let name = source.map_names().into_iter().find(|n| n.eq_ignore_ascii_case(name))?;
        let (path, region) = source.location(&name).ok()?;
        Some((name, MapSource::region(path, region)))
    }
}

/// Only placements whose block still has the game's index layout can link.
fn linked_kinds(app: &App) -> u32 {
    scenario_edit::layout::BLOCKS
        .iter()
        .filter_map(|def| {
            let kind = u32::try_from(def.object_type?).ok()?;
            app.pairing.placement_matches(&app.session, def.kind).then_some(1 << kind)
        })
        .fold(0, |a, b| a | b)
}

impl Live for App {
    fn scene(&self) -> Option<LiveScene<'_>> {
        let pairing = &self.pairing;
        let sample = pairing.shown.as_ref().filter(|_| select::matching(self))?;
        Some(LiveScene {
            sample,
            selected: select::selected_object(self),
            linked_kinds: linked_kinds(self),
            // They show in every camera mode but Game camera.
            frustums: pairing.camera.mode != CameraMode::Game,
            revision: pairing.display.segment().map(|_| pairing.display.revision()),
            path: &pairing.path.points,
            bounds: &pairing.selection.bounds,
        })
    }

    fn pick(&self, ray: &Ray) -> Option<Hit> {
        select::viewport_pick(self, ray)
    }

    fn pick_action(&self, hit: Hit, extend: bool) -> StageAction {
        select::apply(self, hit, extend)
    }

    fn camera_mode(&self) -> CameraMode {
        self.pairing.camera.mode
    }

    fn in_flight(&self) -> bool {
        self.pairing.flight.is_some()
    }

    fn leave_flight(&mut self) -> Option<Camera> {
        self.pairing.flight.take().map(|flight| flight.leave())
    }

    fn point_ray(&mut self, at: Option<(Ray, u64)>) {
        self.pairing.camera.cursor = at;
    }

    fn show_marks(&mut self, marks: &Arc<Placed>) {
        self.pairing.placements.show(marks, Instant::now());
    }

    fn show_gizmo(&mut self, mark: GizmoMark) {
        self.pairing.gizmo.show(mark, Instant::now());
    }

    fn seen_at(&self, uv: [f32; 2]) -> Option<&PickRecord> {
        self.pairing.world_pick.seen_at(uv, self.world.structure)
    }

    fn taken_at(&self, uv: [f32; 2]) -> Option<Vec<PickRecord>> {
        let answer = self.pairing.world_pick.hover_at(uv)?;
        Some(taken(answer, self.world.structure).into_iter().cloned().collect())
    }

    fn covered_at(&self, uv: [f32; 2]) -> bool {
        self.pairing.world_pick.covered_at(uv)
    }

    fn hover(&mut self, uv: Option<[f32; 2]>) {
        self.pairing.world_pick.point(uv);
    }

    fn hovering(&self) -> bool {
        self.pairing.world_pick.pointer.is_some()
    }

    fn click_at(&mut self, uv: [f32; 2]) {
        self.pairing.world_pick.click = Some(uv);
    }

    fn source_of(&mut self, record: &PickRecord) -> Source {
        self.hover_source(record)
    }

    fn picked(&self) -> Option<&Picked> {
        self.world_picked()
    }

    fn pick_record(&mut self, record: PickRecord, under: Vec<PickRecord>) {
        self.select_world_pick(record, under);
    }

    fn drop_pick(&mut self) {
        self.drop_world_pick();
    }
}

impl Scene {
    /// The paired game's scene as the Live layer shows it.
    pub(crate) fn shown(app: &App) -> Self {
        Live::scene(app).map_or_else(Self::default, |live| Self::of(&app.desk(), &live))
    }
}
