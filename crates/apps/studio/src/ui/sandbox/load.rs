//! Resolve one local preview through the same level closure as Play.
use super::GAMES;
use crate::App;
use hud_edit::HudSession;
use map::{CacheType, FourCC};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use tags::repo::TagKey;
use vfs::level_map::Mix;
use workspace::level_sandbox as level;
use workspace::sandbox_source::WeaponPictureGap;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Request {
    data: PathBuf,
    store: PathBuf,
    level_path: String,
    name: String,
    mix: String,
    held: Option<String>,
    editor: bool,
    import_stamp: u64,
}

struct Built {
    bytes: Vec<u8>,
    player: String,
    level: String,
    weapon: Option<String>,
    gaps: Vec<WeaponPictureGap>,
}

pub(super) struct Opened {
    pub(super) session: HudSession,
    pub(super) gaps: Vec<WeaponPictureGap>,
}

impl Request {
    pub(super) fn new(app: &App, mix: String, held: Option<String>) -> Result<Self, String> {
        let (name, level_path) = app.session.source_identity().ok_or("Open a level first")?;
        Ok(Self {
            data: app.data_root().to_owned(),
            store: app.tags_root(),
            name: name.into(),
            level_path: level_path.into(),
            mix,
            held,
            editor: true,
            import_stamp: app.sandbox_design.import_stamp,
        })
    }

    pub(super) fn preview(app: &App, mix: String) -> Result<Self, String> {
        let mut request = Self::new(app, mix, None)?;
        request.editor = false;
        Ok(request)
    }

    pub(super) fn already_holding(&self, next: &Self, session: &HudSession) -> bool {
        let Some(path) = &next.held else {
            return false;
        };
        let mut current = self.clone();
        current.held = Some(path.clone());
        current == *next
            && session
                .current
                .into_iter()
                .chain(session.with.iter().copied())
                .filter_map(|id| session.entry(id))
                .flat_map(|entry| &entry.owners)
                .any(|o| o.group.0 == *b"weap" && o.name.eq_ignore_ascii_case(path))
    }

    fn build(&self) -> Result<Built, String> {
        if !self.store.join("repo.txt").exists() {
            return Err("The game's tags are not read yet. Home has it under what is left to do".into());
        }
        let set = crate::app::assets::read_set(&self.data).loaded();
        let resolved = workspace::card::resolved_sandboxes(&self.store, &set)?;
        let map = level::level_ref_of(&self.store, &self.level_path)
            .or_else(|_| level::level_ref(&self.store, &self.name))?;
        let target = level::target_of(&self.mix, &map, &resolved)?;
        let set = resolved.for_cache(map.cache_type);
        let sandbox = set
            .compose(&Mix::parse(&target)?)
            .map_err(|why| why.to_string())?;
        let player = if map.cache_type == CacheType::Campaign {
            &sandbox.player_campaign
        } else {
            &sandbox.player_multiplayer
        };
        let weapon = self.held.clone().or_else(|| {
            sandbox
                .starting
                .iter()
                .find_map(|role| match sandbox.role_row(role)? {
                    workspace::sandbox::Row::Tag(p) => Some(p.key.path.clone()),
                    _ => None,
                })
        });
        let file = match &weapon {
            Some(path) => level::build_hud_file(
                &self.store,
                &resolved,
                &map,
                &target,
                &TagKey::new(FourCC(*b"weap"), path.clone()),
                self.editor,
            )?,
            None => level::build_file(&self.store, &resolved, &map, &target)?,
        };
        let level = match map.game {
            Some(game) if !map.stem.contains('/') => format!("{}/{}", game.dir(), map.stem),
            _ => map.stem,
        };
        Ok(Built {
            bytes: file.bytes,
            player: player.path.clone(),
            level,
            weapon,
            gaps: file.applied.weapon_picture_gaps,
        })
    }

    pub(super) fn hud(&self) -> Option<String> {
        Mix::parse(&self.mix).ok().map(|m| m.hud)
    }

    pub(super) fn open(&self, app: &App) -> Result<Opened, String> {
        self.build()?.open(app)
    }
}

impl Built {
    fn open(self, app: &App) -> Result<Opened, String> {
        let mut source = app.session.source().cloned().ok_or("Open a level first")?;
        source.store = None;
        source.bytes = Some(Arc::from(self.bytes));
        let source = app.hud_source(source);
        let mut session = HudSession::open(source, &self.level).map_err(|e| e.to_string())?;
        let owners = |group: [u8; 4], path: &str| {
            session
                .huds
                .iter()
                .filter(|h| {
                    h.owners
                        .iter()
                        .any(|o| o.group.0 == group && o.name.eq_ignore_ascii_case(path))
                })
                .map(|h| h.id)
                .collect::<Vec<_>>()
        };
        let mut ids = owners(*b"bipd", &self.player);
        if ids.is_empty() {
            return Err(format!("No player HUD for {}", self.player));
        }
        if let Some(path) = self.weapon {
            let held = owners(*b"weap", &path);
            if held.is_empty() && !self.gaps.iter().any(|gap| gap.weapon.path.eq_ignore_ascii_case(&path) && gap.panel.is_none()) {
                return Err(format!("No panel for {path}"));
            }
            ids.extend(held);
        }
        session.select(ids[0]).map_err(|e| e.to_string())?;
        for id in ids.into_iter().skip(1) {
            session.set_with(id, true).map_err(|e| e.to_string())?;
        }
        Ok(Opened { session, gaps: self.gaps })
    }
}

/// A single background build at a time. Discard a superseded result before
/// opening the map so a fast drag cannot show another mix under the new rows.
#[derive(Default)]
pub(super) struct Live {
    pending: Option<(Request, mpsc::Receiver<Result<Built, String>>)>,
    shown: Option<(Request, Result<Opened, String>)>,
}

impl Live {
    pub(super) fn session(&self, wanted: &Request) -> Option<&HudSession> {
        Some(&self.result(wanted)?.as_ref().ok()?.session)
    }

    pub(super) fn result(&self, wanted: &Request) -> Option<&Result<Opened, String>> {
        let (request, result) = self.shown.as_ref()?;
        (request == wanted).then_some(result)
    }

    pub(super) fn update(
        &mut self,
        app: &mut App,
        want: Request,
    ) -> Option<&mut Result<Opened, String>> {
        if let Some((request, rx)) = self.pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.pending = Some((request, rx)),
                result if request == want => {
                    let next = result
                        .unwrap_or_else(|_| Err("The picture could not be built".into()))
                        .and_then(|b| b.open(app));
                    self.shown = Some((request, next));
                }
                _ => {}
            }
        }
        if self.shown.as_ref().is_some_and(|(key, _)| key == &want) {
            let (_, result) = self.shown.as_ref().expect("checked above");
            let gaps = result.as_ref().map_or(&[][..], |opened| opened.gaps.as_slice());
            app.problems.set_weapon_picture_gaps(gaps);
            return self.shown.as_mut().map(|(_, result)| result);
        }
        self.shown = None;
        app.problems.set_weapon_picture_gaps(&[]);
        if self.pending.is_none() {
            let (tx, rx) = mpsc::channel();
            let work = want.clone();
            std::thread::spawn(move || {
                let _ = tx.send(work.build());
            });
            self.pending = Some((want, rx));
        }
        crate::perf::keep_drawing("sandbox preview");
        None
    }
}

pub(super) fn design_mix(hud: usize, weapon: usize) -> Result<String, String> {
    let source = *GAMES.get(hud).ok_or("Choose a HUD")?;
    let gun = *GAMES.get(weapon).ok_or("Choose a weapon")?;
    let mut m = Mix::uniform(source);
    m.weapons = gun.into();
    m.campaign_overrides.weapons = Some(gun.into());
    Ok(m.id())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn held_game_and_hud_are_independent_in_both_modes() {
        for (i, hud) in GAMES.iter().enumerate() {
            for (j, weapon) in GAMES.iter().enumerate() {
                let mix = Mix::parse(&design_mix(i, j).unwrap()).unwrap();
                for mode in [mix.for_campaign(), mix.for_multiplayer()] {
                    assert_eq!(&mode.hud, hud);
                    assert_eq!(&mode.weapons, weapon);
                }
            }
        }
    }
}
