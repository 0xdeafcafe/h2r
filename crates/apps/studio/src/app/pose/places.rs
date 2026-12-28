//! The maps whose sky or level a posed character stands in
//! (docs/apps/studio/pose-studio.md, "Background").

use crate::app::App;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The map whose sky the Sky background draws: the one picked
    /// (`PoseStudio::sky`), else the character's own, else the shown map.
    pub fn pose_sky_map(&self) -> Option<String> {
        self.pose
            .sky
            .clone()
            .or_else(|| self.pose.character.as_ref().and_then(|c| c.map.clone()))
            .or_else(|| self.shown_map_name().map(str::to_owned))
    }

    /// The source's maps the Sky background offers, each with its title:
    /// the name the level lists give it (the map's card, as the Open level
    /// picker shows it), else a menu or shared map's own
    /// (`map_cards::shared_map_name`), else its file name.
    pub fn pose_sky_maps(&self) -> Vec<(String, String)> {
        self.halo2_map_entries()
            .into_iter()
            .map(|e| {
                let title = match crate::app::map_cards::shared_map_name(e.stem) {
                    Some(own) if e.label.eq_ignore_ascii_case(e.stem) => own.to_owned(),
                    _ => e.label.into_owned(),
                };
                (e.stem.to_owned(), title)
            })
            .collect()
    }

    /// The title of map `stem` as [`Self::pose_sky_maps`] gives it.
    pub fn pose_sky_title(&self, stem: &str) -> String {
        self.pose_sky_maps().into_iter().find(|(s, _)| s.eq_ignore_ascii_case(stem)).map_or_else(|| stem.to_owned(), |(_, t)| t)
    }

    /// Picks `map`'s sky for the Sky background (`None`: the character's
    /// own map's). A map the source has not is refused.
    pub fn pose_sky_pick(&mut self, map: Option<&str>) -> Result<(), String> {
        let Some(map) = map else {
            self.pose.sky = None;
            return Ok(());
        };
        let found = self.maps().iter().find(|m| m.eq_ignore_ascii_case(map)).cloned();
        let found = found.ok_or_else(|| {
            let maps = self.pose_sky_maps();
            let groups = crate::app::pose_background::sky_groups(&maps, "");
            let names: Vec<&str> = groups.iter().flat_map(|g| g.1.iter().map(|(stem, _)| *stem)).collect();
            format!("{map:?} is no map of the source (one of {})", names.join(", "))
        })?;
        self.pose.sky = Some(found);
        Ok(())
    }

    /// The map whose level the Level background draws: the one picked
    /// (`PoseStudio::level`), else the character's own, else the shown map.
    pub fn pose_level_map(&self) -> Option<String> {
        self.pose
            .level
            .clone()
            .or_else(|| self.pose.character.as_ref().and_then(|c| c.map.clone()))
            .or_else(|| self.shown_map_name().map(str::to_owned))
    }

    /// Picks `map`'s level for the Level background (`None`: the
    /// character's own map's), refused as [`Self::pose_sky_pick`] refuses.
    /// Another map forgets the spot.
    pub fn pose_level_pick(&mut self, map: Option<&str>) -> Result<(), String> {
        let sky = self.pose.sky.clone();
        self.pose_sky_pick(map)?;
        let picked = std::mem::replace(&mut self.pose.sky, sky);
        let before = self.pose_level_map().map(|m| m.to_lowercase());
        self.pose.level = picked;
        if self.pose_level_map().map(|m| m.to_lowercase()) != before {
            self.pose.spot = None;
        }
        Ok(())
    }
}
