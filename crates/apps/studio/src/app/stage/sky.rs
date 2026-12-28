//! The level's time of day as the viewport's sun and moon handles change
//! it (`viewport::daylight`), in both builds.

use timeline::host_clock::Instant;

use crate::app::App;
use crate::app::clouds;
use crate::app::environment::{self as env, EnvState, SkyPick};
use crate::app::clouds_hands::CloudGrip;
use crate::app::sky_list::{Press, SkyTab};
use crate::app::sky_pick::{self, Lights};
use crate::app::world_tool::WorldTool;
use crate::viewport::cloud_marks::{self, CloudSeen};
use crate::viewport::stage::Sky;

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

    fn has_clouds(&self) -> bool {
        sky_pick::has_clouds(self)
    }

    fn set_sun(&mut self, yaw: f32, pitch: f32) -> Result<(), String> {
        env::set_sun(self, yaw, pitch).map(drop)
    }

    fn pick(&mut self, pick: Option<SkyPick>) {
        self.pairing.environment.picked = pick;
    }

    fn click(&mut self, way: [f32; 3], more: bool, run: bool) {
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
        if let Err(why) = clouds::open_editor(self) {
            self.say(why);
        }
    }

    fn cloud_marks(&mut self, eye: [f32; 3], way: [f32; 3]) -> Option<CloudSeen> {
        if self.world_tool() != WorldTool::Sky || self.sky_list.tab != SkyTab::Clouds {
            return None;
        }
        cloud_marks::seen(self, eye, way)
    }

    fn clouds_hold(&mut self, grip: CloudGrip, eye: [f32; 3], from: [f32; 3], way: [f32; 3]) -> Result<(), String> {
        App::clouds_hold(self, grip, eye, from, way)
    }

    fn clouds_pull(&mut self, to: [f32; 3], level: bool) -> Result<(), String> {
        App::clouds_pull(self, to, level)
    }

    fn clouds_let_go(&mut self, put_back: bool) {
        App::clouds_let_go(self, put_back);
    }
}
