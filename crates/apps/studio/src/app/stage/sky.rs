//! The level's time of day as the viewport's bar and the sun's handle change
//! it (`viewport::daylight`), in both builds.

use timeline::host_clock::Instant;

use crate::app::App;
#[cfg(feature = "native")]
use crate::app::clouds;
use crate::app::environment::{self as env, CycleKind, EnvState, SkyPick};
use crate::app::sky_list::Press;
use crate::app::sky_pick::{self, Lights};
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

    fn scripted_by(&mut self) -> Option<String> {
        #[cfg(feature = "native")]
        return env::scripted_by(self);
        // The browser reads no scripts of a map.
        #[cfg(not(feature = "native"))]
        None
    }

    fn speeds(&mut self) -> [(&'static str, f32); 5] {
        env::speeds(self)
    }

    fn has_clouds(&self) -> bool {
        sky_pick::has_clouds(self)
    }

    fn cover(&mut self) -> Option<(f32, bool)> {
        #[cfg(feature = "native")]
        return clouds::cover(self);
        #[cfg(not(feature = "native"))]
        None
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

    #[cfg(feature = "native")]
    fn set_cover(&mut self, cover: Option<f32>, begin: bool) -> Result<(), String> {
        clouds::set_cover(self, cover, begin).map(drop)
    }

    #[cfg(not(feature = "native"))]
    fn set_cover(&mut self, _cover: Option<f32>, _begin: bool) -> Result<(), String> {
        Err("Not in the browser: the cloud cover is a tag of the running game's".into())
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
        #[cfg(feature = "native")]
        if let Err(why) = clouds::open_editor(self) {
            self.say(why);
        }
    }
}
