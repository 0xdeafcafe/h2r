//! What a mirror does with the flocks, the trigger volumes and the squads
//! (docs/apps/studio/ground.md, "Mirror"). Each is named by its place, by one
//! another and by scripts, so a copy takes the place of the one the last
//! mirror left there when it has the name for it.
use content::creatures_doc::{self, Flock, Sink, Source};
use scenario_core::halves::{free_partner, partner_name};

use super::*;
use crate::volumes::{self, Frame, VolumeKind};

/// The longest name of a flock, and the longest a copied volume gets.
const NAME: usize = 31;

impl Across<'_> {
    /// `frame` on the other half: a box is the same turned over, so it stands
    /// there turned.
    fn frame(&self, frame: &Frame) -> Option<Frame> {
        let turned = |v: Vec3| {
            let [x, y] = self.plane.way([v[0], v[1]]);
            [x, y, v[2]]
        };
        Frame::around(self.over(frame.center()?), turned(frame.forward), turned(frame.up), frame.size)
    }

    fn box_side(&self, frame: &Frame) -> Side {
        let Some(c) = frame.corners() else { return Side::Stays };
        // Once round its floor.
        self.covers(&[c[0], c[1], c[3], c[2]].map(|p| [p[0], p[1]]))
    }

    fn flock(&self, flock: &Flock, name: String) -> Flock {
        let from = |s: &Source| Source { at: self.over(s.at), yaw: self.plane.yaw(s.yaw), ..*s };
        let to = |s: &Sink| Sink { at: self.over(s.at), ..*s };
        Flock {
            name,
            sources: flock.sources.iter().map(from).collect(),
            sinks: flock.sinks.iter().map(to).collect(),
            ..flock.clone()
        }
    }
}

/// The middle of where `flock` comes from and goes to.
fn middle(flock: &Flock) -> Option<[f32; 2]> {
    let ends: Vec<Vec3> = flock.sources.iter().map(|s| s.at).chain(flock.sinks.iter().map(|s| s.at)).collect();
    let n = ends.len() as f32;
    (!ends.is_empty()).then(|| [0, 1].map(|a| ends.iter().map(|p| p[a]).sum::<f32>() / n))
}

impl Session {
    /// The flocks with their areas, and the other trigger volumes when `half`
    /// takes them.
    pub(super) fn areas_over(&self, half: &HalfCopy, across: &Across<'_>, done: &mut Halved) -> Result<Vec<Op>> {
        let s = self.scenario_or_closed()?;
        let (flocks, all) = (s.flocks(), &s.volumes);
        let count = all.triggers.len();
        let boxes: Vec<Side> = all.triggers.iter().map(|v| if v.in_world() { across.box_side(&v.frame) } else { Side::Stays }).collect();
        let area = |f: &Flock| usize::try_from(f.area).ok().filter(|a| *a < count);
        let side = |f: &Flock| match area(f) {
            Some(a) if all.triggers[a].in_world() => boxes[a],
            _ => middle(f).map_or(Side::Stays, |at| across.side(at)),
        };
        let sides: Vec<Side> = flocks.iter().map(side).collect();

        // The flocks first: a volume goes with those that go.
        let mut next: Vec<Flock> = flocks.iter().zip(&sides).filter(|(_, side)| **side != Side::Gone).map(|(f, _)| f.clone()).collect();
        done.taken += flocks.len() - next.len();
        let mut copies: Vec<(usize, usize)> = Vec::new();
        for (f, _) in flocks.iter().zip(&sides).filter(|(_, side)| **side == Side::Copied) {
            let name = if f.name.is_empty() {
                String::new()
            } else {
                free_partner(&f.name, NAME, |n| next.iter().any(|o| o.name.eq_ignore_ascii_case(n)))
            };
            next.push(across.flock(f, name));
            if creatures_doc::problem(&next).is_some() {
                next.pop();
                done.flocks_out += 1;
                continue;
            }
            done.copied += 1;
            copies.extend(area(f).filter(|a| boxes[*a] == Side::Copied).map(|a| (next.len() - 1, a)));
        }

        let wanted = |i: usize| boxes[i] == Side::Copied && (half.volumes || copies.iter().any(|(_, a)| *a == i));
        let of_gone_flock = |i: usize| flocks.iter().zip(&sides).any(|(f, side)| *side == Side::Gone && area(f) == Some(i));
        let goes = |i: usize| boxes[i] == Side::Gone && (half.volumes || (of_gone_flock(i) && all.holders(i).is_empty()));
        let kills = |i: usize| all.kills.iter().any(|v| usize::try_from(*v) == Ok(i));

        let mut ops = Vec::new();
        let (mut added, mut added_kills) = (0, Vec::new());
        let mut filled = vec![false; count];
        let mut names: BTreeSet<String> = BTreeSet::new();
        let mut there: BTreeMap<usize, usize> = BTreeMap::new();
        for i in (0..count).filter(|&i| wanted(i)) {
            let v = &all.triggers[i];
            let frame = across.frame(&v.frame).ok_or_else(|| Error::Declined(format!("{} is no box", all.label(i))))?;
            let name = v.name.as_deref().map(|n| partner_name(n, NAME));
            let has = |k: usize, name: &str| all.triggers[k].name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name));
            let old = name.as_deref().and_then(|name| (0..count).find(|&k| !filled[k] && goes(k) && has(k, name)));
            let at = match old {
                Some(k) => {
                    let was = s.volume_block(VolumeKind::Trigger).entry(k);
                    let entry = volumes::trigger_entry(was, &frame);
                    if was != Some(&entry[..]) {
                        ops.push(Op::VolumeSet { kind: VolumeKind::Trigger, index: k, entry });
                    }
                    filled[k] = true;
                    done.taken += usize::from(half.volumes);
                    k
                }
                None => {
                    if let Some(why) = self.volume_add_refusal(VolumeKind::Trigger) {
                        return Err(Error::Declined(why));
                    }
                    let index = count + added;
                    added += 1;
                    ops.push(Op::VolumeAdd { kind: VolumeKind::Trigger, entry: volumes::trigger_entry(None, &frame) });
                    // With its name taken a copy has none, as one without.
                    if let Some(name) = name.filter(|n| !(0..count).any(|k| has(k, n)) && names.insert(n.to_ascii_lowercase())) {
                        ops.push(Op::VolumeName { index, name: Some(name) });
                    }
                    index
                }
            };
            there.insert(i, at);
            done.copied += usize::from(half.volumes);
            if kills(i) && !(at < count && kills(at)) {
                let volume = i16::try_from(at).map_err(|_| Error::Declined("the trigger volume block is full".into()))?;
                added_kills.push(Op::VolumeAdd { kind: VolumeKind::Kill, entry: volumes::kill_entry(volume) });
            }
        }
        if !added_kills.is_empty()
            && let Some(why) = self.volume_add_refusal(VolumeKind::Kill)
        {
            return Err(Error::Declined(why));
        }
        ops.append(&mut added_kills);
        for (flock, a) in copies {
            next[flock].area = i16::try_from(there[&a]).map_err(|_| Error::Declined("the trigger volume block is full".into()))?;
        }
        if next != flocks {
            ops.push(Op::Flocks(next));
        }

        // What stands in which slot: each that goes has the last one put in
        // its place, so the highest goes first.
        let mut slots: Vec<usize> = (0..count + added).collect();
        let (mut gone, mut gone_kills) = (Vec::new(), Vec::new());
        for i in (0..count).rev().filter(|&i| goes(i) && !filled[i]) {
            let switched = all.switches.iter().any(|b| usize::try_from(b.volume) == Ok(i));
            if switched || s.volume_named(i) || slots.last().is_none_or(|last| s.volume_named(*last)) {
                done.kept += usize::from(half.volumes);
                continue;
            }
            slots.swap_remove(i);
            gone.push(Op::VolumeRemove { kind: VolumeKind::Trigger, index: i });
            gone_kills.extend((0..all.kills.len()).filter(|&k| usize::try_from(all.kills[k]) == Ok(i)));
            done.taken += usize::from(half.volumes);
        }
        gone_kills.sort_unstable_by(|a, b| b.cmp(a));
        ops.extend(gone_kills.into_iter().map(|index| Op::VolumeRemove { kind: VolumeKind::Kill, index }));
        ops.append(&mut gone);
        Ok(ops)
    }

    /// The squads, their starting locations and their firing positions
    /// ([`crate::encounters::EncounterState::over_half`]).
    pub(super) fn squads_over(&self, across: &Across<'_>, done: &mut Halved) -> Result<Option<Op>> {
        let state = self.scenario_or_closed()?.encounters();
        if state.is_empty() && state.error.is_none() {
            return Ok(None);
        }
        let (next, squads) = state.over_half(&across.plane, &|at| across.side([at[0], at[1]]), &|at| across.over(at))?;
        done.taken += squads.taken;
        done.copied += squads.copied;
        done.kept += squads.kept;
        if next == state.now {
            return Ok(None);
        }
        if !self.allow_growth && state.grows(&next) && !state.grows(&state.now) {
            return Err(Error::Refused(GROWTH_OFF));
        }
        Ok(Some(Op::Encounters(Box::new(next))))
    }
}

#[cfg(test)]
mod tests {
    use content::creatures_doc::MANNERS;

    use super::*;
    use crate::fixture::fixture_with_volumes;

    fn open(tag: &str) -> (PathBuf, Session) {
        let dir = std::env::temp_dir().join(format!("scenario-edit-halves-areas-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture_with_volumes()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        (dir, ed)
    }

    /// Where the invented map has nothing: north and south of y = 500, the
    /// north kept.
    fn north(volumes: bool) -> HalfCopy {
        HalfCopy { line: [[0.0, 500.0], [40.0, 500.0]], turned: false, swap_teams: false, volumes, squads: false }
    }

    fn cube(x: f32, y: f32) -> Frame {
        Frame::around([x, y, 4.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [8.0, 6.0, 4.0]).unwrap()
    }

    fn gulls(name: &str, y: f32) -> Flock {
        let from = Source { at: [10.0, y, 4.0], yaw: 0.5, radius: 1.0, ..Source::default() };
        let mut f = Flock { name: name.into(), creature: r"crea:life\gull".into(), count: [2, 5], sources: vec![from], ..Flock::default() };
        f.go_about(&MANNERS[0]);
        f
    }

    /// North of y = 560 there is no ground, so what the invented map has of its
    /// own stays.
    fn ground([_, y]: [f32; 2]) -> Option<f32> {
        (y < 560.0).then_some(0.0)
    }

    /// The boxes north of y = 450, their names and how far north they are.
    fn far(ed: &Session) -> Vec<(Option<String>, i32)> {
        let all = &ed.volumes().unwrap().triggers;
        all.iter().map(|v| (v.name.clone(), v.frame.center().unwrap()[1].round() as i32)).filter(|(_, y)| *y > 450).collect()
    }

    #[test]
    fn a_flock_goes_along_with_its_area_and_once_more_is_no_other_one() {
        let (dir, mut ed) = open("flock");
        ed.add_flock(gulls("gulls", 520.0), Some(&cube(10.0, 520.0))).unwrap();
        ed.add_flock(gulls("crows", 470.0), Some(&cube(10.0, 470.0))).unwrap();
        ed.add_volume(Some(cube(30.0, 530.0))).unwrap();
        let (was, boxes) = (ed.flocks().to_vec(), far(&ed).len());
        assert_eq!(boxes, 3);
        let mut steps = BTreeSet::new();
        for _ in 0..2 {
            let done = ed.copy_half(&north(false), &[], &ground).unwrap();
            assert_eq!((done.taken, done.flocks_out, done.kept), (1, 0, 0));
            let [first, copy] = ed.flocks() else { panic!("{:?}", ed.flocks()) };
            assert_eq!((first, copy.name.as_str()), (&was[0], "gulls_b"));
            assert!((copy.sources[0].at[1] - 480.0).abs() < 1e-3 && (copy.sources[0].yaw + 0.5).abs() < 1e-4);
            let area = &ed.volumes().unwrap().triggers[copy.area as usize];
            assert_eq!(area.name.as_deref(), Some("gulls_area_b"));
            assert!((area.frame.center().unwrap()[1] - 480.0).abs() < 1e-3);
            // The volume of no flock stays where it is, and alone.
            assert_eq!(far(&ed).len(), 3);
            steps.insert(ed.step_serial());
        }
        assert_eq!(steps.len(), 1, "what is the same already is no step");
        assert!(ed.undo());
        assert_eq!((ed.flocks(), far(&ed).len()), (&was[..], boxes));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn volumes_go_when_they_are_asked_for_and_a_kill_volume_kills_there_too() {
        let (dir, mut ed) = open("volumes");
        ed.make_kill_volume(Some(cube(10.0, 520.0))).unwrap();
        let old = ed.make_kill_volume(Some(cube(30.0, 470.0))).unwrap();
        let named = ed.add_volume(Some(cube(50.0, 530.0))).unwrap();
        ed.apply(Command { label: "name".into(), ops: vec![Op::VolumeName { index: named, name: Some("gate".into()) }], merge: None }).unwrap();
        // Over the line.
        ed.add_volume(Some(cube(70.0, 501.0))).unwrap();
        let before = ed.volumes().unwrap().clone();
        let done = ed.copy_half(&north(true), &[], &ground).unwrap();
        assert_eq!((done.taken, done.copied, done.kept), (1, 2, 0));
        let all = ed.volumes().unwrap();
        let mut there: Vec<(i32, bool)> = (0..all.triggers.len())
            .map(|i| (all.triggers[i].frame.center().unwrap()[1].round() as i32, all.kinds(i).contains(&VolumeKind::Kill)))
            .filter(|(y, _)| *y > 450)
            .collect();
        there.sort_unstable();
        assert_eq!(there, [(470, false), (480, true), (501, false), (520, true), (530, false)]);
        assert_eq!(all.kills.len(), before.kills.len());
        assert!(all.triggers.iter().any(|v| v.name.as_deref() == Some("gate_b")));
        assert_ne!(all.triggers.get(old).map(|v| v.frame), Some(before.triggers[old].frame));

        // Once more they are the same, and the named one kept its place.
        let at = |ed: &Session| ed.volumes().unwrap().triggers.iter().position(|v| v.name.as_deref() == Some("gate_b"));
        let (slot, count) = (at(&ed), ed.volumes().unwrap().triggers.len());
        ed.copy_half(&north(true), &[], &ground).unwrap();
        assert_eq!((at(&ed), ed.volumes().unwrap().triggers.len()), (slot, count));
        assert!(ed.undo() && ed.undo());
        assert_eq!(*ed.volumes().unwrap(), before);
        let _ = std::fs::remove_dir_all(dir);
    }
}
