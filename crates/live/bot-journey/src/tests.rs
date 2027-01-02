//! Situations a campaign level puts a player in, played on a small grid:
//! one cell is 2 units, `.` is ground, `D` a door, `L` a lift, a space
//! nothing. The body walks to the goal by the shortest way that is open.

use super::*;

const SIZE: f32 = 2.0;

struct Grid {
    wide: usize,
    cells: Vec<u8>,
    /// The x of a panel on a door's frame and the cell past the door that
    /// the ground takes it to be over.
    frame: Option<(f32, u32)>,
}

impl Grid {
    fn new(rows: &[&str]) -> Self {
        let wide = rows.iter().map(|r| r.len()).max().unwrap();
        let cells = rows
            .iter()
            .flat_map(|r| r.bytes().chain(std::iter::repeat(b' ')).take(wide))
            .collect();
        Self { wide, cells, frame: None }
    }

    fn find(&self, c: u8) -> Vec3 {
        self.middle(self.cells.iter().position(|&x| x == c).unwrap() as u32)
    }
}

impl Ground for Grid {
    fn ready(&self) -> bool {
        true
    }

    fn on(&self, p: Vec3) -> Option<u32> {
        if let Some((_, far)) = self.frame.filter(|f| (f.0 - p[0]).abs() < 0.05 && p[2] > 0.1) {
            return Some(far);
        }
        let (x, y) = ((p[0] / SIZE).floor(), (p[1] / SIZE).floor());
        if x < 0.0 || y < 0.0 || x as usize >= self.wide || p[2] < -1.0 {
            return None;
        }
        let i = y as usize * self.wide + x as usize;
        (self.cells.get(i).copied().unwrap_or(b' ') != b' ').then_some(i as u32)
    }

    fn beside(&self, p: Vec3) -> Vec<(u32, Vec3)> {
        let Some((frame, far)) = self.frame.filter(|f| (f.0 - p[0]).abs() < 0.05) else {
            return self.on(p).map(|c| (c, p)).into_iter().collect();
        };
        let near = [frame - 0.3, p[1], 0.0];
        self.on(near).map(|c| (c, near)).into_iter().chain([(far, self.middle(far))]).collect()
    }

    fn near(&self, p: Vec3) -> Option<u32> {
        (0..self.count())
            .filter(|&c| self.cells[c as usize] != b' ')
            .min_by(|&a, &b| apart(self.middle(a), p).total_cmp(&apart(self.middle(b), p)))
    }

    fn next(&self, cell: u32, out: &mut Vec<u32>) {
        let m = self.middle(cell);
        for (x, y) in [(SIZE, 0.0), (-SIZE, 0.0), (0.0, SIZE), (0.0, -SIZE)] {
            out.extend(self.on([m[0] + x, m[1] + y, 0.0]));
        }
    }

    fn middle(&self, cell: u32) -> Vec3 {
        let (x, y) = (cell as usize % self.wide, cell as usize / self.wide);
        [(x as f32 + 0.5) * SIZE, (y as f32 + 0.5) * SIZE, 0.0]
    }

    fn count(&self) -> u32 {
        self.cells.len() as u32
    }
}

/// A level being played: the grid, the brain, and the body.
struct Play {
    grid: Grid,
    brain: Journey,
    s: Sight,
    presses: u32,
    /// The legs take the shortest way, whatever is shut on it, as the game's
    /// do.
    blind: bool,
}

impl Play {
    fn new(rows: &[&str], hints: bool) -> Self {
        let grid = Grid::new(rows);
        let at = grid.find(b'S');
        let s = Sight {
            alive: true,
            at,
            ..Sight::default()
        };
        Self {
            grid,
            brain: Journey::new(hints),
            s,
            presses: 0,
            blind: false,
        }
    }

    fn door(&mut self, id: &str) -> &mut Self {
        let at = self.grid.find(b'D');
        self.s.doors.push(Door {
            id: id.into(),
            at,
            open: 0.0,
            moving: false,
            locked: false,
        });
        self
    }

    /// Plays until `done` or for `seconds`, with `world` run each tick.
    fn play(
        &mut self,
        seconds: u32,
        mut world: impl FnMut(&mut Sight, u32),
        done: impl Fn(&Self) -> bool,
    ) -> bool {
        for _ in 0..seconds * SECOND {
            if done(self) {
                return true;
            }
            self.s.tick += 1;
            let act = self.brain.step(&self.s, &self.grid);
            self.presses += u32::from(act.press);
            if let Some(goal) = act.goal {
                self.walk(goal);
            }
            world(&mut self.s, self.presses);
        }
        done(self)
    }

    fn walk(&mut self, goal: Vec3) {
        let shut: Vec<u32> = self
            .s
            .doors
            .iter()
            .filter(|d| d.shut())
            .filter_map(|d| self.grid.on(d.at))
            .collect();
        let to = if self.s.riding.is_some() {
            goal
        } else {
            // Back from the goal: the neighbour nearest it.
            let Some(end) = self.grid.on(goal) else {
                return;
            };
            let back = Reach::from(&self.grid, goal, &|c| !self.blind && shut.contains(&c));
            let Some(here) = self.grid.on(self.s.at) else {
                return;
            };
            if here == end {
                goal
            } else {
                let mut around = Vec::new();
                self.grid.next(here, &mut around);
                around.retain(|c| self.blind || !shut.contains(c));
                let Some(next) = around
                    .into_iter()
                    .filter_map(|c| back.to(&self.grid, self.grid.middle(c)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                else {
                    return;
                };
                if self.grid.on(next.0).is_some_and(|c| shut.contains(&c)) {
                    return;
                }
                next.0
            }
        };
        let d = apart(self.s.at, to);
        let step = (0.1 / d.max(0.001)).min(1.0);
        for i in 0..3 {
            self.s.at[i] += (to[i] - self.s.at[i]) * step;
        }
    }

    fn at(&self, mark: u8) -> bool {
        apart(self.s.at, self.grid.find(mark)) < 1.5
    }

    fn did(&self, kind: Kind, outcome: Outcome) -> bool {
        self.brain
            .steps
            .iter()
            .any(|s| s.kind == kind && s.outcome == outcome)
    }
}

#[test]
fn it_finds_the_end_of_an_empty_way_by_itself() {
    let mut p = Play::new(&["S.....", "     .", "E....."], false);
    assert!(p.play(120, |_, _| {}, |p| p.at(b'E')));
    let r = p.brain.report();
    assert!(r.stuck.is_none());
    assert_eq!(r.by_hint, 0);
    assert!(r.by_itself > 0);
}

#[test]
fn a_door_that_opens_after_a_fight_is_gone_through() {
    let mut p = Play::new(&["S....D...E"], false);
    p.door("blast door");
    p.s.enemies.push(Thing {
        id: "grunt".into(),
        at: p.grid.find(b'.'),
    });
    let world = |s: &mut Sight, _| {
        // The seat shoots what it stands near; the door opens a while later.
        if s.enemies.first().is_some_and(|e| apart(e.at, s.at) < 3.0) && s.tick > 900 {
            s.enemies.clear();
        }
        if s.enemies.is_empty() && s.tick > 1500 {
            s.doors[0].open = 1.0;
        }
    };
    assert!(
        p.play(300, world, |p| p.at(b'E')),
        "{:#?}",
        p.brain.report()
    );
    assert!(p.did(Kind::Fight, Outcome::Done));
    assert!(p.brain.report().stuck.is_none());
}

#[test]
fn a_door_that_opens_with_time_is_waited_for() {
    let mut p = Play::new(&["S....D...E"], false);
    p.door("blast door");
    let world = |s: &mut Sight, _| s.doors[0].open = if s.tick > 1200 { 1.0 } else { 0.0 };
    assert!(
        p.play(300, world, |p| p.at(b'E')),
        "{:#?}",
        p.brain.report()
    );
    assert!(p.did(Kind::Door, Outcome::Done));
}

#[test]
fn a_door_that_never_opens_is_named_with_what_it_tried() {
    let mut p = Play::new(&["S....D...E"], false);
    p.door("blast door");
    assert!(
        p.play(400, |_, _| {}, |p| p.brain.report().stuck.is_some()),
        "{:#?}",
        p.brain.report()
    );
    let stuck = p.brain.report().stuck.unwrap();
    assert_eq!(stuck.cause, Cause::Blocked);
    assert!(stuck.why.contains("blast door"));
    assert!(
        stuck.tried.iter().any(|t| t == "waited at blast door"),
        "{:?}",
        stuck.tried
    );
}

#[test]
fn a_door_that_opens_and_shuts_does_not_count_as_getting_anywhere() {
    let mut p = Play::new(&["S....D...."], false);
    p.door("door");
    let world = |s: &mut Sight, _| s.doors[0].open = f32::from(u8::from(s.tick / 60 % 2 == 0));
    assert!(p.play(700, world, |p| p.brain.report().stuck.is_some()));
}

#[test]
fn a_loop_is_walked_round_and_then_said_to_lead_nowhere() {
    let mut p = Play::new(&["S....", ".   .", "....."], false);
    // Two scripts that take turns to wait must not look like progress.
    let world =
        |s: &mut Sight, _| s.waits = vec![format!("(> (list_count group{}) 0)", s.tick / 40 % 2)];
    assert!(p.play(700, world, |p| p.brain.report().stuck.is_some()));
    let r = p.brain.report();
    assert_eq!(r.ground_seen, 12);
    assert_eq!(r.stuck.unwrap().cause, Cause::Script);
}

#[test]
fn an_aim_it_gets_no_nearer_to_ends_even_while_it_fires() {
    let mut p = Play::new(&["S.....E"], false);
    p.s.firing = true;
    // It fires and never moves: four times the usual wait, and the aim ends.
    for _ in 0..70 * SECOND {
        p.s.tick += 1;
        p.brain.step(&p.s, &p.grid);
    }
    assert!(p.did(Kind::Explore, Outcome::Failed));
}

#[test]
fn it_turns_back_from_a_dead_end() {
    let mut p = Play::new(&["  S...", "  .   ", "  .   ", "  ....E"], false);
    assert!(p.play(200, |_, _| {}, |p| p.at(b'E')));
}

#[test]
fn a_gap_is_crossed_in_a_vehicle() {
    let mut p = Play::new(&["S..V.      ....E"], false);
    p.s.vehicles.push(Thing {
        id: "warthog".into(),
        at: p.grid.find(b'V'),
    });
    let world = |s: &mut Sight, presses| {
        if presses >= 30 && s.riding.is_none() {
            s.riding = Some("warthog".into());
            s.vehicles.clear();
        }
    };
    assert!(
        p.play(300, world, |p| p.at(b'E')),
        "{:#?}",
        p.brain.report()
    );
    assert!(p.did(Kind::Board, Outcome::Done));
}

#[test]
fn it_stands_still_on_a_lift_that_moves() {
    let mut p = Play::new(&["S...L"], false);
    p.s.nav_points.push(Thing {
        id: "lift".into(),
        at: p.grid.find(b'L'),
    });
    assert!(p.play(60, |_, _| {}, |p| p.at(b'L')));
    p.s.doors.push(Door {
        id: "lift".into(),
        at: p.s.at,
        open: 0.1,
        moving: true,
        locked: false,
    });
    p.s.climbing = true;
    p.s.tick += 1;
    assert_eq!(p.brain.step(&p.s, &p.grid), Do::default());
    assert_eq!(p.brain.report().aim.unwrap().kind, Kind::Lift);
    p.s.climbing = false;
    p.s.doors[0].moving = false;
    p.s.tick += 1;
    p.brain.step(&p.s, &p.grid);
    assert!(p.did(Kind::Lift, Outcome::Done));
}

#[test]
fn a_switch_is_pressed_and_the_door_it_opens_is_used() {
    let mut p = Play::new(&["S...X", ".    ", "D    ", "E    "], false);
    p.door("door");
    p.s.switches.push(Thing {
        id: "panel".into(),
        at: p.grid.find(b'X'),
    });
    let world = |s: &mut Sight, presses| {
        if presses >= 30 {
            s.doors[0].open = 1.0;
        }
    };
    assert!(
        p.play(300, world, |p| p.at(b'E')),
        "{:#?}",
        p.brain.report()
    );
}

/// The panel is on the door's frame, over ground on the far side: it stands
/// on its own side of it to press.
#[test]
fn a_switch_over_the_far_side_of_its_door_is_pressed_from_this_side() {
    let mut p = Play::new(&["S..D..E"], false);
    p.door("door");
    // It has learnt the door stays shut: nothing past it has a way.
    p.brain.barred.insert("door".into());
    let panel = [5.9, 1.0, 0.5];
    p.s.switches.push(Thing { id: "panel".into(), at: panel });
    p.grid.frame = Some((panel[0], 4));
    let world = |s: &mut Sight, presses| {
        if presses >= 30 {
            s.doors[0].open = 1.0;
        }
    };
    assert!(p.play(400, world, |p| p.at(b'E')), "{:#?}", p.brain.report());
}

#[test]
fn hints_are_weighed_only_when_they_are_on() {
    for hints in [true, false] {
        let mut p = Play::new(&["......S........T"], hints);
        let at = p.grid.find(b'T');
        p.s.hints.push(Hint {
            name: "ambush".into(),
            at,
            spots: Vec::new(),
            inside: false,
            order: None,
        });
        let world = |s: &mut Sight, _| s.hints.retain(|h| apart(h.at, s.at) > REACHED);
        assert!(p.play(200, world, |p| p.s.hints.is_empty()));
        p.play(1, |_, _| {}, |_| false);
        assert_eq!(p.brain.report().by_hint, u32::from(hints));
    }
}

#[test]
fn a_cutscene_has_the_player_to_itself() {
    let mut p = Play::new(&["S...."], false);
    p.s.cinematic = true;
    p.s.tick = 1;
    assert_eq!(p.brain.step(&p.s, &p.grid), Do::default());
    assert_eq!(p.brain.report().quiet_ticks, 0);
}

#[test]
fn falling_with_no_ground_is_said() {
    let mut p = Play::new(&["S...."], false);
    p.s.at = [-50.0, -50.0, -200.0];
    p.s.falling = true;
    assert!(p.play(120, |_, _| {}, |p| p.brain.report().stuck.is_some()));
    assert_eq!(p.brain.report().stuck.unwrap().cause, Cause::Fell);
}

#[test]
fn being_moved_on_starts_it_again() {
    let mut p = Play::new(&["S....D...E..............."], false);
    p.door("door");
    assert!(p.play(400, |_, _| {}, |p| p.brain.report().stuck.is_some()));
    p.s.at = [40.0, 1.0, 0.0];
    p.s.tick += 1;
    p.brain.step(&p.s, &p.grid);
    assert!(p.brain.report().stuck.is_none());
}

#[test]
fn the_report_reads_back() {
    let mut p = Play::new(&["S....."], true);
    p.play(20, |_, _| {}, |_| false);
    let text = serde_json::to_string(&p.brain.report()).unwrap();
    assert_eq!(
        serde_json::from_str::<Report>(&text).unwrap(),
        p.brain.report()
    );
}

#[test]
fn another_structure_has_ground_of_its_own() {
    let ground = Grid::new(&["....."]);
    let sight = Sight { at: ground.middle(0), alive: true, ..Sight::default() };
    let mut j = Journey::new(false);
    j.step(&sight, &ground);
    let here = j.ever.clone();
    assert!(!here.is_empty());
    j.new_ground(1);
    assert!(j.ever.is_empty() && j.aim.is_none());
    assert_eq!(j.report().ground_seen as usize, here.len());
    j.new_ground(0);
    assert_eq!(j.ever, here);
    // The same structure's map made again is numbered afresh.
    j.new_ground(0);
    assert!(j.ever.is_empty());
}

#[test]
fn a_way_that_failed_in_one_structure_is_new_in_the_next() {
    let key = Key(Kind::Hint, "tv_gate".into());
    let mut j = Journey::new(true);
    j.tries.insert(key.clone(), Tries { failed: 5, done: 1, rests_until: 900 });
    j.new_ground(1);
    assert!(matches!(j.tries[&key], Tries { failed: 0, done: 1, rests_until: 0 }));
    j.tries.get_mut(&key).unwrap().failed = 2;
    j.new_ground(0);
    assert_eq!(j.tries[&key].failed, 5, "and remembered back there");
    j.new_ground(1);
    assert_eq!(j.tries[&key].failed, 2);
}

#[test]
fn it_stays_out_of_a_place_that_kills() {
    for name in ["ziggurat_kill_player02", "evac_hangar_kill_trig", "tv_jw_out_of_bounds", "kill_box_1"] {
        assert!(deadly(name), "{name}");
    }
    for name in ["tv_elev_nokill", "shafta_killer_trigger", "killitall"] {
        assert!(!deadly(name), "{name}");
    }
    let ground = Grid::new(&["....."]);
    let hint = Hint { name: "pit".into(), at: ground.middle(4), spots: vec![ground.middle(4)], inside: false, order: None };
    let mut s = Sight { at: ground.middle(0), alive: true, hints: vec![hint], ..Sight::default() };
    let mut j = Journey::new(true);
    let after = |j: &Journey| j.aim.as_ref().map(|a| a.name.clone());
    for _ in 0..DEATHS {
        j.step(&s, &ground);
        assert_eq!(after(&j).as_deref(), Some("pit"));
        s.alive = false;
        j.step(&s, &ground);
        s.alive = true;
        // The save loads: the clock runs back.
        j.tick = Some(s.tick + 1);
    }
    j.step(&s, &ground);
    assert_ne!(after(&j).as_deref(), Some("pit"));
}

#[test]
fn it_steps_back_from_a_door_it_stands_against() {
    let door = [0.0; 3];
    assert!(!bars(door, [-0.2, 0.1, 0.0], [-1.0, 0.0, 0.0]), "the ground behind it");
    assert!(bars(door, [-0.2, 0.1, 0.0], [1.0, 0.0, 0.0]), "the ground past the door");
    assert!(bars(door, [-9.0, 0.0, 0.0], [-1.0, 0.0, 0.0]), "a door it is not at");
    assert!(!bars(door, [-9.0, 0.0, 0.0], [-2.0, 0.0, 0.0]), "ground short of the door");
}

#[test]
fn a_place_the_level_has_gone_on_without_can_wait() {
    let ground = Grid::new(&["........"]);
    let hint = |name: &str, cell, order| Hint {
        name: name.into(),
        at: ground.middle(cell),
        spots: vec![ground.middle(cell)],
        inside: false,
        order: Some(order),
    };
    let (cryo, hall, pods) = (hint("cryo", 0, 1), hint("hall", 4, 2), hint("pods", 7, 3));
    let mut j = Journey::new(true);
    let mut s = Sight { at: ground.middle(3), alive: true, hints: vec![cryo.clone(), hall], ..Sight::default() };
    j.step(&s, &ground);
    // The script in the hall goes on, and the next waits at the pods, which
    // are further than the place skipped.
    s.hints = vec![cryo, pods];
    s.tick += SECOND;
    j.step(&s, &ground);
    s.tick += SECOND;
    j.step(&s, &ground);
    assert_eq!(j.aim.as_ref().map(|a| a.name.as_str()), Some("pods"));
}

#[test]
fn to_and_fro_between_two_structures_is_getting_nowhere() {
    let ground = Grid::new(&["."]);
    let mut j = Journey::new(false);
    let mut s = Sight { at: ground.middle(0), alive: true, ..Sight::default() };
    for tick in 0..100 {
        (s.tick, s.bsp) = (tick, (tick / 10 % 2) as i32);
        j.step(&s, &ground);
    }
    assert!(j.report().quiet_ticks > 80, "{}", j.report().quiet_ticks);
}

#[test]
fn it_leads_its_legs_round_a_door_that_stays_shut() {
    // With power the door has to stop it once; without, it goes round at once.
    for (locked, seconds) in [(true, 30), (false, 90)] {
        let mut p = Play::new(&["S..D..T", ".     .", "......."], true);
        p.blind = true;
        p.door("sealed").s.doors[0].locked = locked;
        let at = p.grid.find(b'T');
        p.s.hints.push(Hint { name: "pods".into(), at, spots: vec![at], inside: false, order: None });
        assert!(p.play(seconds, |_, _| {}, |p| p.at(b'T')), "locked {locked}: at {:?}", p.s.at);
    }
}

#[test]
fn a_way_that_leaves_its_structure_counts_against_it_there() {
    let key = Key(Kind::Hint, "tv_gate".into());
    let mut j = Journey::new(true);
    let s = Sight::default();
    for round in 1..=3 {
        j.begin(&s, key.0, key.1.clone(), [0.0; 3], [0.0; 3], true);
        j.new_ground(1);
        assert_eq!(j.tries[&key].failed, 0, "nothing is known of it from there");
        j.new_ground(0);
        assert_eq!(j.tries[&key].failed, round);
    }
    j.begin(&s, Kind::Explore, "ground 7".into(), [0.0; 3], [0.0; 3], false);
    j.new_ground(1);
    assert!(!j.seen.contains(&7), "cells are numbered anew there");
    j.new_ground(0);
    assert!(j.seen.contains(&7));
}
