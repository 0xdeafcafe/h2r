//! The weather in one pick, the four tabs of "Sky and weather", the marks
//! round the clouds in World's picture, and whose water the level has.

use super::*;
use crate::app::sky_list::SkyTab;
use crate::app::water_of::Halo;
use sky_weather::Weather;

const TREE: &str = "##level-rows";

fn weather(app: &App) -> Result<Weather> {
    Ok(app.weather_now().context("the sky has no weather to say")?.weather)
}

fn tab(w: &mut Walk<'_>, tab: SkyTab) -> Result<()> {
    let at = SkyTab::ALL.iter().position(|t| *t == tab).context("no such tab")?;
    action(w, SKY, &format!("###sky-tab-{at}"))?;
    ensure!(w.app.sky_list.tab == tab, "the tab {} did not come to the front", tab.name());
    Ok(())
}

/// Drags the mark that is `way` from the eye by `by` points.
fn pull(w: &mut Walk<'_>, way: [f32; 3], by: [f32; 2]) -> Result<()> {
    let eye = w.app.session.camera().eye();
    let [x, y] = w.project(std::array::from_fn(|n| eye[n] + way[n] * 500.0))?;
    w.input(Step::Move(point([x, y])))?;
    let gesture = w.input(Step::Down).and_then(|_| w.input(Step::Move(point([x + by[0], y + by[1]]))));
    let release = w.input(Step::Up);
    gesture.and(release)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn make_it_rain_in_one_pick() -> Result<()> {
    walk("landscape-weather", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("view-the-sky", |w| {
            take(w, WorldTool::Sky)?;
            w.settled()?;
            w.look(EYE, [9., -3., 25.])?;
            tab(w, SkyTab::Weather)?;
            clear_pointer(w)
        });
        let clear = sky(&w.app)?.clone();
        let baseline = w.last.clone();
        w.step("point-at-storm", |w| {
            w.reveal(SKY, "###sky-weather-storm")?;
            w.input(Step::Move(format!("{SKY}>###sky-weather-storm")))?;
            w.input(Step::Wait(10))?;
            ensure!(sky(&w.app)? == &clear, "pointing at a card changed the level");
            clear_pointer(w)
        });
        w.step("nothing-stays-of-it", |w| w.compare_global(&baseline, w.view()?, false));
        w.step("press-rain", |w| {
            action(w, SKY, "###sky-weather-rain")?;
            ensure!(weather(&w.app)? == Weather::Rain, "the Rain card made it {}", weather(&w.app)?.name());
            clear_pointer(w)
        });
        let rain = sky(&w.app)?.clone();
        w.step("rain-picture", |w| w.compare_global(&baseline, w.view()?, true));
        sky_history(&mut w, &clear, &rain);
        w.step("how-much", |w| {
            type_number(w, SKY, "##sky-weather-much", "100")?;
            let more = sky(&w.app)?.clone();
            ensure!(more != rain && weather(&w.app)? == Weather::Rain, "How much did not make it rain harder");
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &rain, "How much was not one Undo step");
            Ok(())
        });
        w.step("say-it", |w| {
            action(w, SKY, "##sky-weather-words")?;
            w.input(Step::Type("light snow at dusk".into()))?;
            action(w, SKY, "###sky-weather-set")?;
            ensure!(weather(&w.app)? == Weather::Snow, "the words made it {}", weather(&w.app)?.name());
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &rain, "the words were not one Undo step");
            Ok(())
        });
        w.step("say-it-in-the-search", |w| {
            super::super::workspace::command(w, "make it stormy")?;
            ensure!(weather(&w.app)? == Weather::Storm, "the search made it {}", weather(&w.app)?.name());
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &rain, "the search was not one Undo step");
            Ok(())
        });
        w.step("save-and-build", |w| {
            wait_sky(w, &rain)?;
            build_sky(w)
        });
        w.step("game", |w| hand_over(w, "The level has a dark covered sky, more fog and less sun. Rain falls when the game draws it."));
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn change_the_clouds_by_card_and_by_mark() -> Result<()> {
    walk("landscape-cloud-tab", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("every-tab-opens", |w| {
            take(w, WorldTool::Sky)?;
            w.settled()?;
            w.look(EYE, [30., -3., 45.])?;
            for one in SkyTab::ALL {
                tab(w, one)?;
            }
            tab(w, SkyTab::Clouds)?;
            clear_pointer(w)
        });
        let before = sky(&w.app)?.clone();
        w.step("press-a-kind", |w| {
            let style = &crate::app::clouds_style::STYLES[3];
            action(w, SKY, &format!("###clouds-ready-{}", style.name))?;
            ensure!(sky(&w.app)? != &before && w.app.clouds_flat(), "the card did not change the sky's own clouds");
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &before, "the card was not one Undo step");
            w.shortcut(Key::Z, true)
        });
        let worn = sky(&w.app)?.clone();
        w.step("drag-the-wind", |w| {
            clear_pointer(w)?;
            let camera = *w.app.session.camera();
            let [l, t, r, b] = w.view()?;
            let way = camera.ray(0.5, 0.5, (r - l) / (b - t)).dir;
            let marks = w.app.cloud_marks(camera.eye(), way).context("no marks round the clouds")?;
            pull(w, marks.wind, [60., 0.])?;
            ensure!(sky(&w.app)? != &worn, "dragging the wind changed nothing");
            ensure!(w.app.session.camera().eye() == camera.eye(), "dragging a mark moved the camera");
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &worn, "the drag was not one Undo step");
            Ok(())
        });
        w.step("rows-in-the-level-list", |w| {
            action(w, TREE, "###level-fog")?;
            ensure!(w.app.sky_list.tab == SkyTab::Air, "Fog did not open Air");
            action(w, TREE, "###level-clouds")?;
            ensure!(w.app.sky_list.tab == SkyTab::Clouds, "Clouds did not open Clouds");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn lay_the_water_of_any_halo() -> Result<()> {
    walk("landscape-water-of", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("the-next-is-halo-1-s", |w| {
            ground_view(w, WorldTool::Water)?;
            w.click("tools-world>##water-of-halo1")?;
            ensure!(w.app.water_next_of() == Halo::Halo1, "the bar did not take Halo 1");
            w.click("tools-world>##water-sheet")?;
            drag(w, BRUSH, [-3., -3.])?;
            ensure!(pool(&w.app)?.of == Halo::Halo1, "the new sheet is {} water", pool(&w.app)?.of.name());
            clear_pointer(w)
        });
        let flat = w.last.clone();
        let laid = pool(&w.app)?.clone();
        w.step("this-one-is-halo-3-s", |w| {
            action(w, WATER, "##water-whose-halo3")?;
            ensure!(pool(&w.app)?.of == Halo::Halo3 && w.app.water_next_of() == Halo::Halo1, "the row changed more than the picked sheet");
            clear_pointer(w)
        });
        w.step("it-looks-different", |w| w.compare(&flat, w.view()?, patch(w, BRUSH, 8., 2.)?, true));
        w.step("one-step-each", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(pool(&w.app)? == &laid, "Undo did not bring Halo 1 water back");
            Ok(())
        });
        w.step("all-of-it", |w| {
            action(w, WATER, "All water in this level###water-of-all")?;
            action(w, WATER, "##water-whose-halo2")?;
            ensure!(w.app.water_all_of() == Some(Halo::Halo2) && w.app.water_next_of() == Halo::Halo2, "not all water is Halo 2's");
            w.shortcut(Key::Z, false)?;
            ensure!(pool(&w.app)? == &laid, "all of it was not one Undo step");
            Ok(())
        });
        w.step("halo-3-water-in-the-search", |w| {
            super::super::workspace::command(w, "halo 3 water")?;
            ensure!(w.app.water_all_of() == Some(Halo::Halo3), "the search did not make it Halo 3 water");
            Ok(())
        });
        let saved = pool(&w.app)?.clone();
        w.step("save-and-build", |w| {
            save_level(w)?;
            build_ground(w)
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("reopened", |w| {
            ensure!(pool(&w.app)? == &saved, "the water did not reopen as saved");
            Ok(())
        });
        w.step("game", |w| hand_over(w, "The sheet is Halo 3 water: it has waves and foam, and its bed goes dark with depth."));
        Ok(())
    })
}
