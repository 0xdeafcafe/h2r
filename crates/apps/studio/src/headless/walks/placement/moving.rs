//! A move leaves the thing's own model where it was, keeps to the ground or
//! to its slope by a key, and goes back on Escape with the button still down.
use super::*;

/// The turn and the place of the thing that is picked.
fn stands(w: &Walk<'_>) -> Result<(Vec3, [Vec3; 3])> {
    let (block, index) = w.app.session.selected().context("nothing is picked")?;
    let marker = w.app.session.markers().iter().find(|m| (m.block, m.index) == (block, index));
    marker.map(|m| (m.position, m.axes)).context("missing marker")
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn a_move_shows_where_it_was() -> Result<()> {
    walk("move-where-it-was", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let piece = Piece::read(&w.app, BlockKind::Vehicles, "", true)?;
        let [at, _] = floor.at;
        w.step("placed", |w| {
            floor.look(w)?;
            piece.add(w, at, false)?;
            aim(w, at)?;
            stands(w).map(|_| ())
        });
        let was = stands(&w)?;
        w.step("moving", |w| {
            for key in [Key::G, Key::X, Key::Key1] {
                w.key(key)?;
            }
            // Its own model is read in the background.
            w.settled()?;
            let now = stands(w)?;
            ensure!((now.0[0] - was.0[0]).abs() > 0.5, "it did not go: {:?} to {:?}", was.0, now.0);
            Ok(())
        });
        w.step("on-its-slope", |w| {
            w.key(Key::N)?;
            w.settled()?;
            let (p, axes) = stands(w)?;
            let ground = w.app.session.surface_hit(&Ray { origin: add(p, [0.0, 0.0, 0.5]), dir: [0.0, 0.0, -1.0] });
            ensure!(ground.is_some_and(|g| (g[2] - p[2]).abs() < 0.3), "N left it off the ground at {p:?}");
            ensure!(axes[2][2] > 0.8, "N laid it on its side: {axes:?}");
            Ok(())
        });
        w.step("escape-the-run", |w| {
            w.key(Key::Escape)?;
            w.input(Step::Wait(3))?;
            ensure!(stands(w)? == was, "Escape left it at {:?}, not {was:?}", stands(w)?);
            Ok(())
        });
        w.step("turning", |w| {
            for key in [Key::R, Key::Z, Key::Key9, Key::Key0] {
                w.key(key)?;
            }
            w.settled()?;
            ensure!(stands(w)?.1 != was.1, "it did not turn");
            Ok(())
        });
        w.step("one-undo", |w| {
            w.key(Key::Enter)?;
            w.input(Step::Wait(2))?;
            ensure!(stands(w)?.1 != was.1, "Return did not keep the turn");
            w.shortcut(Key::Z, false)?;
            ensure!(stands(w)? == was, "one Undo did not take the turn back");
            Ok(())
        });
        Ok(())
    })
}
