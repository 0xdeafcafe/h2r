//! Cinematics, strings and fonts: every drawn control.
//! Real clicks on real assets, checked against what the editor holds.
use super::*;
use crate::app::{Action, cinematics::line, shell::Dest, string_drafts::DraftFilter};
use ::workspace::cinematic::{Cinematic, Start, timeline::Kind};
use tags::localization::Language;

const SIDE: &str = "##cine-side";
const CHANGE: &str = "###cine-change-0";

fn film(w: &Walk<'_>) -> Result<Cinematic> {
    let tool = &w.app.cinematics;
    tool.shown_authored().and_then(|i| tool.authored.docs.get(i)).cloned().context("no package cinematic in front")
}

/// The first shot of the film, and how long it is.
fn first_shot(w: &Walk<'_>) -> Result<(u64, u32)> {
    let line = film(w)?.to_timeline();
    let shot = line::clips(&line, Kind::Camera).first().map(|c| (c.id, c.len));
    shot.context("the film has no shot")
}

/// One of the panes at the right of the film, by its place among their tabs.
fn beside(w: &mut Walk<'_>, tab: usize) -> Result<()> {
    w.click(&format!("###cinematic-right-{tab}"))?;
    w.input(Step::Wait(3))
}

fn number(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    w.reveal(SIDE, id)?;
    number_type(w, id, words)?;
    w.input(Step::Wait(3))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_film_says_what_changed_and_puts_one_change_back() -> Result<()> {
    walk("assets-film", |run| {
        let mut w = open_level(run)?;
        let mut script = String::new();
        w.step("two-shots", |w| {
            command(w, ">Cinematics")?;
            w.until("cinematics", |w| w.app.cinematics.rows.as_ref().is_some_and(|r| r.is_ok()))?;
            w.click("tools-cinematic>##cine-add")?;
            w.click("###menu-cine-add-new")?;
            w.click("screen-cinematic>##cine-start-two")?;
            script = film(w)?.script;
            w.shortcut(Key::S, false)?;
            let doc = film(w)?;
            ensure!(!w.app.cinematics.authored.unsaved(&doc), "Save left the film unsaved: {:?}", w.app.status());
            Ok(())
        });
        let kept = film(&w)?;
        let (shot, long) = first_shot(&w)?;
        w.step("nothing-changed", |w| {
            beside(w, 1)?;
            ensure!(w.h.scene.find(CHANGE).is_err(), "Changes lists something in a film that is saved");
            beside(w, 0)
        });
        w.step("shot-lasts", |w| {
            let row = format!("###cine-row-clip-{shot}");
            w.reveal("##cine-rows", &row)?;
            w.click(&row)?;
            number(w, "##cine-clip-lasts", "3.5")?;
            ensure!(first_shot(w)?.1 != long, "Lasts did not change the shot");
            Ok(())
        });
        let longer = film(&w)?;
        w.step("changes", |w| {
            beside(w, 1)?;
            w.input(Step::Move(CHANGE.into()))?;
            w.input(Step::Wait(3))?;
            w.click("##cine-change-0-trail")?;
            w.input(Step::Wait(3))?;
            ensure!(first_shot(w)? == (shot, long), "Put back did not give the shot its saved length");
            Ok(())
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(film(w)? == longer, "one Undo did not take the put back away");
            w.shortcut(Key::Z, true)?;
            ensure!(first_shot(w)? == (shot, long), "Redo did not put the change back again");
            Ok(())
        });
        w.step("starts-with-the-level", |w| {
            beside(w, 0)?;
            // With nothing of it picked the pane shows the film itself.
            w.reveal("##cine-rows", &format!("###cine-row-scene-{script}"))?;
            w.click(&format!("###cine-row-scene-{script}"))?;
            w.reveal(SIDE, "##cine-start")?;
            w.click("##cine-start")?;
            w.click("###menu-cine-start-1")?;
            ensure!(film(w)?.start == Start::Level, "Plays did not take As the level starts");
            beside(w, 2)?;
            ensure!(w.h.scene.find("###cine-user-0").is_ok(), "Used by does not say that the level starts it");
            beside(w, 0)
        });
        let mut saved = None;
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            let doc = film(w)?;
            ensure!(!w.app.cinematics.authored.unsaved(&doc), "the film is still unsaved: {:?}", w.app.status());
            ensure!(doc != kept, "the saved film is the one from before");
            saved = Some(doc);
            Ok(())
        });
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopened", |w| {
            command(w, ">Cinematics")?;
            let row = format!("###cine-row-scene-{script}");
            w.until("the film's row", |w| w.h.scene.find(&row).is_ok())?;
            w.click(&row)?;
            ensure!(Some(film(w)?) == saved, "the saved film changed when it was opened again");
            Ok(())
        });
        Ok(())
    })
}

/// The first row of the strings' table: its item's ID.
fn first_string(w: &Walk<'_>) -> Option<String> {
    let label = w.h.scene.items.iter().find_map(|i| i.label.split_once("###string-0x").map(|(_, id)| id.to_owned()))?;
    Some(format!("###string-0x{label}"))
}

/// The words typed and not yet saved.
fn typed(w: &Walk<'_>) -> Vec<String> {
    w.app.string_drafts.matching(&DraftFilter::default()).into_iter().map(|(_, words)| words).collect()
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_string_takes_words_and_an_icon_and_is_kept() -> Result<()> {
    const PANE: &str = "##string-side";
    const WORDS: &str = "Walked here";
    // The A button: a letter of the game's own font, not of the interface's.
    let icon = char::from_u32(0xe100).unwrap();
    walk("assets-strings", |run| {
        let mut w = open_level(run)?;
        let open = |w: &mut Walk<'_>, find: &str| -> Result<String> {
            w.app.dispatch(Action::Go(Dest::Key("strings".into())));
            w.until("the strings", |w| first_string(w).is_some())?;
            w.click("pane-menus-strings>##strings-find")?;
            w.input(Step::Type(find.into()))?;
            w.input(Step::Wait(3))?;
            first_string(w).with_context(|| format!("no string says {find:?}"))
        };
        // The box of the words has the string's own key in its ID.
        let field = |row: &str| format!("##string-words-{}", row.rsplit('-').next().unwrap_or_default());
        w.step("type", |w| {
            let row = open(w, "rifle")?;
            w.click(&row)?;
            w.click(&field(&row))?;
            w.shortcut(Key::A, false)?;
            w.input(Step::Type(WORDS.into()))?;
            w.input(Step::Wait(3))?;
            ensure!(typed(w) == [WORDS], "the words typed are not the draft: {:?}", typed(w));
            Ok(())
        });
        w.step("icon", |w| {
            w.reveal(PANE, "##string-quick-e100")?;
            w.click("##string-quick-e100")?;
            ensure!(typed(w).first().is_some_and(|words| words.contains(icon)), "A put no icon in the words");
            w.shortcut(Key::Z, false)?;
            ensure!(typed(w) == [WORDS], "one Undo did not take the icon away");
            w.shortcut(Key::Z, true)?;
            ensure!(typed(w).first().is_some_and(|words| words.contains(icon)), "Redo did not bring the icon back");
            Ok(())
        });
        w.step("put-back", |w| {
            w.reveal(PANE, "###string-revert")?;
            w.click("###string-revert")?;
            ensure!(typed(w).is_empty(), "Put back left a draft");
            w.shortcut(Key::Z, false)?;
            ensure!(typed(w).len() == 1, "Undo did not bring the draft back");
            Ok(())
        });
        w.step("language", |w| {
            let german = format!("###string-lang-{}", Language::German.code());
            w.reveal(PANE, &german)?;
            w.click(&german)?;
            w.input(Step::Wait(3))?;
            ensure!(typed(w).len() == 1, "going to another language changed the draft");
            let english = format!("###string-lang-{}", Language::English.code());
            w.reveal(PANE, &english)?;
            w.click(&english)?;
            w.input(Step::Wait(3))
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            w.until("the string to be saved", |w| typed(w).is_empty())
        });
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopened", |w| {
            let row = open(w, WORDS)?;
            w.click(&row)?;
            w.reveal(PANE, "###string-own")?;
            // The game's own words, back in one press.
            w.click("###string-own")?;
            w.input(Step::Wait(3))?;
            ensure!(w.h.scene.find("###string-own").is_err(), "Use them left words that are not the game's");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_font_takes_an_advance_and_a_kerning_pair() -> Result<()> {
    const ABOUT: &str = "pane-fonts-about";
    fn open<'a>(w: &'a Walk<'_>) -> Result<&'a crate::app::font_edit::OpenFont> {
        w.app.font_edit.open.as_ref().context("no font open")
    }
    walk("assets-font-numbers", |run| {
        let mut w = run.open_with_world(false)?;
        w.step("open-font", |w| font_page(w, FONT));
        let source = open(&w)?.bytes.clone();
        w.step("advance", |w| {
            w.reveal(ABOUT, "##font-advance")?;
            number_type(w, "##font-advance", "21")?;
            w.input(Step::Wait(3))?;
            let changed = open(w)?.changed.context("the font can't be compared")?;
            ensure!(changed.words() == "1 character", "Advance changed {}", changed.words());
            Ok(())
        });
        let wide = open(&w)?.bytes.clone();
        w.step("kerning-pair", |w| {
            let pairs = open(w)?.font().header.kerning.clone();
            let free = (b'a'..=b'z').find(|b| !pairs.iter().any(|p| (p.first, p.second) == (b'A', *b)));
            let next = char::from(free.context("every letter is kerned after A")?).to_string();
            w.reveal(ABOUT, "##kern-next")?;
            with_probe(w, &["##kern-next"], |w| edit_box(w, "##kern-next", &next))?;
            w.reveal(ABOUT, "###kern-add")?;
            w.click("###kern-add")?;
            w.input(Step::Wait(3))?;
            let changed = open(w)?.changed.context("the font can't be compared")?;
            ensure!(changed.words() == "1 character, 1 pair", "Add the pair changed {}", changed.words());
            Ok(())
        });
        w.step("kerning-back", |w| {
            w.reveal(ABOUT, "###kern-back")?;
            w.click("###kern-back")?;
            w.input(Step::Wait(3))?;
            ensure!(open(w)?.changed.is_some_and(|c| c.pairs == 0), "Put all kerning back left a pair");
            Ok(())
        });
        w.step("undo", |w| {
            for _ in 0..2 {
                w.shortcut(Key::Z, false)?;
            }
            ensure!(open(w)?.bytes == wide, "two Undos did not go back to before the pair");
            w.shortcut(Key::Z, false)?;
            ensure!(open(w)?.bytes == source, "Undo did not give A its own advance");
            Ok(())
        });
        Ok(())
    })
}
