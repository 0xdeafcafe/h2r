//! The timeline's markers (docs/apps/studio/cinematics.md, "Markers"):
//! named ticks a person puts on a cutscene's ruler (M at the playhead, or
//! `cinematic.marker.add`) to find a beat again. They are Studio's own, per
//! cutscene, for the session: the script never holds them.

/// One marker: where it is and what it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub tick: u32,
    pub name: String,
}

/// The name a new marker gets: `Marker N`, the first N no marker has.
pub fn next_name(markers: &[Marker]) -> String {
    (1..)
        .map(|n| format!("Marker {n}"))
        .find(|name| !markers.iter().any(|m| m.name.eq_ignore_ascii_case(name)))
        .unwrap_or_default()
}

/// Add a marker at `tick` (held to `ticks`), named `name` or the next
/// free name, keeping them in tick order. A marker already at that tick
/// is renamed instead when a name is given. The new marker's index.
pub fn add(markers: &mut Vec<Marker>, tick: u32, name: Option<&str>, ticks: u32) -> usize {
    let tick = tick.min(ticks);
    if let Some(i) = markers.iter().position(|m| m.tick == tick) {
        if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
            markers[i].name = n.to_owned();
        }
        return i;
    }
    let name = name.map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| next_name(markers), str::to_owned);
    let at = markers.partition_point(|m| m.tick < tick);
    markers.insert(at, Marker { tick, name });
    at
}

/// Move or rename marker `index`; its new index (the list stays in tick
/// order), or why not.
pub fn set(markers: &mut Vec<Marker>, index: usize, tick: Option<u32>, name: Option<&str>, ticks: u32) -> Result<usize, String> {
    let Some(m) = markers.get(index).cloned() else {
        return Err(format!("no marker {index}: the cutscene has {}", markers.len()));
    };
    let name = match name.map(str::trim) {
        Some("") => return Err("a marker needs a name".into()),
        Some(n) => n.to_owned(),
        None => m.name,
    };
    let tick = tick.map_or(m.tick, |t| t.min(ticks));
    markers.remove(index);
    let at = markers.partition_point(|k| k.tick < tick || (k.tick == tick && k.name < name));
    markers.insert(at, Marker { tick, name });
    Ok(at)
}

/// Take marker `index` away, or say there is none.
pub fn remove(markers: &mut Vec<Marker>, index: usize) -> Result<Marker, String> {
    if index < markers.len() { Ok(markers.remove(index)) } else { Err(format!("no marker {index}: the cutscene has {}", markers.len())) }
}

#[cfg_attr(test, heard_macro::heard)]
impl crate::app::App {
    /// The shown cutscene's name in lower case and its length: what a
    /// marker belongs to and is held to.
    fn marker_scene(&mut self) -> Result<(String, u32), super::Refusal> {
        self.sync_cinematics();
        let tool = &self.cinematics;
        let row = tool.row().ok_or_else(|| super::Refusal::refused("no cutscene is shown"))?;
        Ok((row.name.to_ascii_lowercase(), row.timeline.ticks.max(tool.observed_end).max(1)))
    }

    /// Add a marker to the shown cutscene: its index and the marker.
    pub fn cinematic_marker_add(&mut self, tick: u32, name: Option<&str>) -> Result<(usize, Marker), super::Refusal> {
        let (scene, ticks) = self.marker_scene()?;
        let list = self.cinematics.markers.entry(scene).or_default();
        let i = add(list, tick, name, ticks);
        Ok((i, list[i].clone()))
    }

    /// Move or rename marker `index` of the shown cutscene: its new index.
    pub fn cinematic_marker_set(&mut self, index: usize, tick: Option<u32>, name: Option<&str>) -> Result<usize, super::Refusal> {
        let (scene, ticks) = self.marker_scene()?;
        let list = self.cinematics.markers.entry(scene).or_default();
        set(list, index, tick, name, ticks).map_err(super::Refusal::Params)
    }

    /// Take marker `index` of the shown cutscene away.
    pub fn cinematic_marker_remove(&mut self, index: usize) -> Result<Marker, super::Refusal> {
        let (scene, _) = self.marker_scene()?;
        let list = self.cinematics.markers.entry(scene).or_default();
        remove(list, index).map_err(super::Refusal::Params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_named_in_turn_and_kept_in_tick_order() {
        let mut m = Vec::new();
        assert_eq!(add(&mut m, 60, None, 300), 0);
        assert_eq!(add(&mut m, 30, None, 300), 0);
        assert_eq!(add(&mut m, 900, Some(" door opens "), 300), 2);
        let names: Vec<_> = m.iter().map(|k| (k.tick, k.name.as_str())).collect();
        assert_eq!(names, [(30, "Marker 2"), (60, "Marker 1"), (300, "door opens")]);
        // A marker at a tick that has one names it, and adds none.
        assert_eq!(add(&mut m, 60, Some("cut"), 300), 1);
        assert_eq!(m.len(), 3);
        assert_eq!(m[1].name, "cut");
        assert_eq!(next_name(&m), "Marker 1");
    }

    #[test]
    fn a_marker_moves_renames_and_goes() {
        let mut m = vec![Marker { tick: 10, name: "a".into() }, Marker { tick: 20, name: "b".into() }];
        assert_eq!(set(&mut m, 0, Some(40), None, 300), Ok(1));
        assert_eq!(m[1], Marker { tick: 40, name: "a".into() });
        assert_eq!(set(&mut m, 0, None, Some("beat"), 300), Ok(0));
        assert_eq!(m[0].name, "beat");
        assert!(set(&mut m, 0, None, Some("  "), 300).is_err());
        assert!(set(&mut m, 5, Some(1), None, 300).is_err());
        assert_eq!(remove(&mut m, 0).map(|k| k.name), Ok("beat".to_owned()));
        assert!(remove(&mut m, 3).is_err());
        assert_eq!(m.len(), 1);
    }
}
