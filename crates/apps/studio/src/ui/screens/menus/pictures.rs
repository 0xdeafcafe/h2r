//! The small pictures of the menus and the HUDs, on the graphics card: what
//! the shelf beside the large one shows, and each node of the flow. One is
//! drawn when it is first asked for, a few a frame ([`Pictures::end`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use dear_imgui_rs::TextureId;

use crate::app::Pick;
use crate::app::map_pack::Picture;
use crate::app::menus::huds::half;
use crate::app::menus::pick_for;
use crate::app::pieces::Front;
use crate::app::ui_screens::gallery::KEEP;
use crate::ui::shell::Cx;

/// What a frame may spend drawing them.
const BUDGET: Duration = Duration::from_millis(12);
/// What the GPU has them as.
const KEY: &str = "menus/";

/// A small picture, or why there is none.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui::screens) enum Small {
    /// It, and how large it is in its own pixels.
    Ready(TextureId, [u32; 2]),
    /// It is drawn in a frame to come.
    Coming,
    Failed(String),
}

#[derive(Default)]
pub(in crate::ui::screens) struct Pictures {
    /// Those on the GPU.
    sent: HashSet<String>,
    /// Those asked for this frame that are not drawn, the first first.
    wanted: Vec<Front>,
    /// What each is shown as.
    picks: HashMap<Front, Option<Pick>>,
    /// Those of packages, by their name.
    packages: BTreeMap<String, Result<Arc<Picture>, String>>,
    /// The number of each of `packages`: another for every drawing.
    count: BTreeMap<String, u64>,
}

impl Pictures {
    /// The picture of `front`. One that is not drawn is drawn after this
    /// frame, so ask for those in view alone.
    pub(in crate::ui::screens) fn get(&mut self, cx: &mut Cx<'_, '_>, front: &Front) -> Small {
        let got: Option<(String, Result<Arc<Picture>, String>)> = match front {
            Front::Menu(_) | Front::Ours(_) => {
                let Some(pick) = self.pick(front) else { return Small::Failed("There is no such screen".to_owned()) };
                cx.app.ui_screens.gallery.thumb(&pick).map(|thumb| {
                    let why = || thumb.error.clone().unwrap_or_else(|| "It could not be drawn".to_owned());
                    (format!("{KEY}{}", thumb.id), thumb.canvas.clone().ok_or_else(why))
                })
            }
            Front::Hud(name) => cx.app.menus_hud_small(name).map(|drawn| (format!("{KEY}hud-{}", drawn.id), drawn.picture)),
            Front::Package(name) => self.packages.get(name).map(|drawn| (format!("{KEY}package-{name}-{}", self.count.get(name).copied().unwrap_or(0)), drawn.clone())),
            Front::Parts => return Small::Failed("It has no picture of its own".to_owned()),
        };
        match got {
            None => {
                crate::perf::keep_drawing("menus");
                self.wanted.push(front.clone());
                Small::Coming
            }
            Some((_, Err(why))) => Small::Failed(why),
            Some((key, Ok(picture))) => {
                let size = [picture.width, picture.height];
                match cx.studio.map_list.picture(cx.gpu, &key, &picture) {
                    Some(texture) => {
                        self.sent.insert(key);
                        Small::Ready(texture, size)
                    }
                    None => Small::Failed("The graphics card has no room for it".to_owned()),
                }
            }
        }
    }

    /// What the checks found on `front`, once it is drawn.
    pub(in crate::ui::screens) fn found(&mut self, cx: &Cx<'_, '_>, front: &Front) -> Vec<String> {
        let pick = self.pick(front);
        pick.and_then(|pick| cx.app.ui_screens.gallery.thumb(&pick)).map(|thumb| thumb.found.clone()).unwrap_or_default()
    }

    fn pick(&mut self, front: &Front) -> Option<Pick> {
        self.picks.entry(front.clone()).or_insert_with(|| pick_for(front)).clone()
    }

    /// A HUD of a package was changed.
    pub(in crate::ui::screens) fn forget_packages(&mut self) {
        self.packages.clear();
    }

    /// Before anything of a frame is drawn with them: those that are no
    /// longer shown leave the graphics card.
    pub(in crate::ui::screens) fn begin(&mut self, cx: &mut Cx<'_, '_>) {
        // Properties can ask for a destination after the document was
        // painted. Only end() drains the queue, including those requests.
        if self.sent.len() > KEEP {
            cx.studio.map_list.forget(cx.gpu, KEY);
            self.sent.clear();
        }
    }

    /// Draws some of those that were asked for.
    pub(in crate::ui::screens) fn end(&mut self, cx: &mut Cx<'_, '_>) {
        let wanted = std::mem::take(&mut self.wanted);
        if wanted.is_empty() {
            return;
        }
        crate::perf::keep_drawing("menus");
        let menus: Vec<Pick> = wanted.iter().filter(|front| front.is_menu()).filter_map(|front| self.pick(front)).collect();
        if !menus.is_empty() {
            cx.app.ui_screens.draw_thumbs(&menus, BUDGET);
        }
        // One of these a frame: each reads its art from the disc.
        match wanted.iter().find(|front| front.is_hud()) {
            Some(Front::Hud(name)) => cx.app.menus_hud_draw(name),
            Some(Front::Package(name)) => {
                let drawn = match cx.app.package_draw(name, false) {
                    Some(_) => cx.app.package_huds.drawn(false).and_then(Result::ok).map(|d| Arc::new(half(&d.shot.canvas))),
                    None => None,
                };
                let why = || cx.app.package_why().unwrap_or("It has nothing to draw").to_owned();
                let drawn = drawn.ok_or_else(why);
                *self.count.entry(name.clone()).or_default() += 1;
                self.packages.insert(name.clone(), drawn);
            }
            _ => {}
        }
    }
}
