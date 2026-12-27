//! The rows of the Cinematic's menus: over a bar, a key, a track or the
//! ground of the timeline, over a row of the tree, and what **Add** adds.

use ::workspace::cinematic::timeline::{Clip, Colour, Event, Kind, Light, Spot, TimeOfDay, Timeline, What};
use ::workspace::cinematic::{Change, Ease, Keyed, Ripple};

use super::{act, change, drag, drops, fixed, own, shot_here, stage, start, title, tracks};
use crate::app::cinematics::acts::{self, Come};
use crate::app::cinematics::authored::{Edit, NewForm, Pick};
use crate::app::cinematics::line;
use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::sheet::{On, Sheet};
use crate::app::cinematics::timeline::Target;
use crate::app::{Action, App, CinematicAction, tag_api};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::Item;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

/// The ways a value goes from one key to the next, as the page writes them.
pub(super) const EASES: [(Ease, &str, &str); 6] = [
    (Ease::EaseInOut, "Gently", "Sets off slowly and arrives slowly"),
    (Ease::Linear, "Evenly", "At one speed all the way"),
    (Ease::EaseIn, "Slow start", "Sets off slowly and arrives at speed"),
    (Ease::EaseOut, "Slow stop", "Sets off at speed and arrives slowly"),
    (Ease::Smooth, "Through the keys", "Rounds the corner at a key between two others"),
    (Ease::Step, "Jump", "Stays, then is there at once"),
];

/// How the level's own script can bring a shot in.
pub(super) const STYLES: [(CutStyle, &str, &str); 3] = [
    (CutStyle::Cut, "Straight cut", "The camera is there at once"),
    (CutStyle::Ease, "Camera moves over", "It goes over from the shot before, then holds"),
    (CutStyle::Travel, "Moves all the way", "It is still going when the next shot starts"),
];

/// What takes `pick` away.
pub(super) fn remove(pick: Pick) -> Option<Action> {
    let edit = match pick {
        Pick::Point(i) => Edit::PointRemove(i),
        Pick::Flag(i) => Edit::FlagRemove(i),
        Pick::Title(i) => Edit::TitleRemove(i),
        Pick::Shot(_) | Pick::Clip(_) | Pick::Track(_) => return None,
    };
    Some(act(CinematicAction::Author { name: None, edit }))
}

fn row<'a>(id: &'a str, words: &'a str, does: &'a str) -> MenuRow<'a> {
    MenuRow::new(id, words).does(does)
}

/// What can be put in at tick `at`.
pub(super) fn add(cx: &mut Cx<'_, '_>, at: u32) {
    let ui = cx.ui;
    let off = fixed(cx.app);
    let new = |name: &str, len: u32, what: What| change(vec![line::put(None, name, at, len, what)]);
    if row("cine-add-shot", "A shot from here", "The camera stands where you see the level from now").icon(Icon::Camera).key(Bound::Panel("A shot from here")).off(off).show(ui) {
        shot_here(cx);
    }
    if row("cine-add-title", "A title", "Words on the screen").icon(Icon::Text).key(Bound::Panel("A title here")).off(off).show(ui) {
        title(cx);
    }
    if row("cine-add-fade", "A fade", "The picture goes to a colour, or comes from one").icon(Icon::Moon).off(off).show(ui) {
        cx.actions.push(new("fade", 2 * acts::SOON, What::Fade(Colour { colour: [0.0; 3], amount: Keyed::Fixed(1.0) })));
    }
    if row("cine-add-light", "A light", "Lights what is in front of you while its bar lasts").icon(Icon::Light).off(off).show(ui) {
        let spot = Spot::Place { position: Keyed::Fixed(drops::ahead(cx.app)), turn: Keyed::Fixed([0.0; 3]) };
        let light = Light { spot, colour: Keyed::Fixed([1.0; 3]), brightness: Keyed::Fixed(1.0), reach: Keyed::Fixed(4.0) };
        cx.actions.push(new("light", line::PUT_IN, What::Light(light)));
    }
    if row("cine-add-hour", "A time of day", "Where the sun is while its bar lasts").icon(Icon::Sun).off(off).show(ui) {
        cx.actions.push(new("time of day", line::PUT_IN, What::TimeOfDay(TimeOfDay { hour: Keyed::Fixed(12.0) })));
    }
    if row("cine-add-event", "A moment for a script", "Runs a line of script. Write it at the right").icon(Icon::Script).off(off).show(ui) {
        cx.actions.push(new("moment", 1, What::Event(Event { call: "(print \"cinematic\")".into() })));
    }
    menu::rule(ui);
    if row("cine-add-person", "Somebody, or a sound", "Opens the Library. Drag a character, a vehicle, a sound or an effect onto the timeline").icon(Icon::Players).show(ui) {
        cx.show_pane("library");
    }
    if row("cine-add-point", "A camera point here", "A place to take shots from, where you see the level from now").icon(Icon::Target).off(off).show(ui) {
        cx.actions.extend(stage::point_here(cx.app));
    }
    if row("cine-add-flag", "A mark in the level", "A place to walk to or to look at, in the middle of the picture").icon(Icon::Flag).off(off).show(ui) {
        cx.actions.extend(stage::flag_here(cx.app));
    }
    let shown = cx.app.cinematics.row().is_some();
    if row("cine-add-moment", "Mark this moment", "A named mark on the ruler, to come back to").icon(Icon::Flag).key(Bound::Panel("A mark here")).off((!shown).then_some("Pick a cinematic or make one first")).show(ui) {
        tracks::mark(cx.app, cx.actions, at);
    }
    menu::rule(ui);
    let closed = (!cx.app.session.is_open()).then_some("Open a level first");
    if row("cine-add-new", "A new cinematic", "Asks how it starts").icon(Icon::New).off(closed).show(ui) {
        cx.actions.push(act(CinematicAction::NewForm(Some(NewForm::default()))));
    }
    let theirs = off.or((!cx.studio.dialogs).then_some("There is no file dialog here: cine.shot.import takes the path"));
    if row("cine-add-jma", "A camera from another tool", "Reads a camera animation, a JMA file, as one shot at the end").icon(Icon::Download).off(theirs).show(ui)
        && let Some(file) = start::jma()
    {
        cx.actions.extend(cx.app.cinematic_bring(file, false));
    }
    if row("cine-add-draft", "A script draft", "Writes a cinematic as a script by hand, beside this one").icon(Icon::Script).off(closed).show(ui) {
        cx.app.new_cinematic_draft();
    }
    if shown && off.is_some() {
        mine(cx);
    }
}

/// The row that copies a level's own into the package.
pub(super) fn mine(cx: &mut Cx<'_, '_>) {
    if row("cine-mine", "Make it mine", "Copies it into your package, where everything in it can change").icon(Icon::Copy).show(cx.ui) {
        cx.actions.push(act(CinematicAction::Mine));
    }
}

/// The menu of the timeline, over `item` or over none, asked at tick `at`.
pub(super) fn on_timeline(cx: &mut Cx<'_, '_>, sheet: &Sheet, item: Option<Item>, at: u32) {
    let ui = cx.ui;
    if row("cine-menu-go", "Go to this moment", "Puts the playhead where you pressed").icon(Icon::Target).show(ui) {
        tracks::to(cx.actions, at);
    }
    let Some((_, line)) = own(cx.app) else {
        scripted(cx, sheet, item);
        return;
    };
    menu::rule(ui);
    match item {
        Some(Item::Clip(id)) => clip(cx, &line, u64::from(id)),
        Some(Item::Key(id)) => key(cx, &line, sheet, id),
        Some(Item::Track(id)) => match sheet.on.get(&id) {
            Some(On::Track(track)) => track_rows(cx, &line, *track),
            Some(On::Actor(_, name)) => actor(cx, &line, name, true),
            Some(On::Prop { .. }) => {
                if row("cine-menu-key", "Add a key here", "Holds the value as it is at this moment").icon(Icon::Key).show(ui) {
                    tracks::key(cx, sheet, item, at, None);
                }
            }
            _ => add(cx, at),
        },
        None => add(cx, at),
    }
}

/// The menu over a bar of a package's own.
pub(super) fn clip(cx: &mut Cx<'_, '_>, line: &Timeline, id: u64) {
    let Ok(clip) = line.main.clip(id) else { return };
    let ui = cx.ui;
    let head = cx.app.cinematics.playhead;
    let mut did = Vec::new();
    if clip.what.kind() == Kind::Camera {
        shot(cx, line, clip, &mut did);
        menu::rule(ui);
    }
    let inside = clip.at < head && head < clip.end();
    let off = (!inside).then_some("Put the playhead inside it first");
    if row("cine-clip-split", "Cut here", "Two of it, at the playhead").icon(Icon::Split).key(Bound::Panel("Split what is picked here")).off(off).show(ui) {
        did.push(Change::Split { clip: id, at: head });
    }
    if row("cine-clip-hold", "Hold half a second longer", "What comes after it moves along").icon(Icon::Clock).show(ui) {
        did.push(acts::lasts(clip, clip.len + acts::SOON));
    }
    if line.main.length.is_some_and(|total| clip.end() > total)
        && row("cine-clip-longer", "Make it longer", "It ends after the cinematic does: gives the whole of it the time it needs").icon(Icon::Clock).show(ui)
    {
        did.push(Change::Length { ticks: Some(clip.end()) });
    }
    if row("cine-clip-mute", "Leave it out", "It stays here and does nothing").check(clip.mute).show(ui) {
        let mut set = line::set(id);
        if let Change::SetClip { mute, .. } = &mut set {
            *mute = Some(!clip.mute);
        }
        did.push(set);
    }
    if matches!(clip.what.kind(), Kind::Dialogue | Kind::Face)
        && row("cine-clip-mouth", "Shape the mouth", "Gives the face of whoever says it the shapes of the words, to change by hand").icon(Icon::Mouth).key(Bound::Panel("Shape the mouth of the picked line or face")).show(ui)
    {
        cx.actions.push(act(CinematicAction::Mouth(id)));
    }
    menu::rule(ui);
    if row("cine-clip-copy", "Duplicate", "Another right after it").icon(Icon::Duplicate).key(Bound::Panel("Duplicate what is picked")).show(ui) {
        did.push(Change::Duplicate { clips: vec![id] });
    }
    if row("cine-clip-delete", "Delete", "Takes it off its track").icon(Icon::Delete).key(Bound::Panel("Delete what is picked")).danger().show(ui) {
        did.push(Change::RemoveClips { clips: vec![id], ripple: Ripple::Off });
    }
    if !did.is_empty() {
        cx.actions.push(change(did));
    }
}

/// What only a shot has: how it comes in, where it goes, and whom it goes
/// along with.
fn shot(cx: &mut Cx<'_, '_>, line: &Timeline, clip: &Clip, did: &mut Vec<Change>) {
    let ui = cx.ui;
    let Some((doc, _)) = own(cx.app) else { return };
    let mut asked: Vec<Result<Change, String>> = Vec::new();
    let now = acts::comes(line, clip);
    menu::sub(ui, "cine-shot-comes", "Comes in", "How the picture goes from the shot before to this one", None, || {
        for (n, (way, words)) in Come::ALL.into_iter().zip(Come::WORDS).enumerate() {
            if MenuRow::new(&format!("cine-shot-comes-{n}"), words).radio(way == now).show(ui) {
                did.extend(acts::come(line, clip, way, acts::SOON));
            }
        }
    });
    menu::sub(ui, "cine-shot-moves", "Make it move", "Where the camera goes while the shot lasts", None, || {
        if row("cine-shot-still", "Stand still", "It stays where it starts").show(ui) {
            asked.push(acts::go(doc, clip, None));
        }
        menu::rule(ui);
        for (n, p) in doc.points.iter().enumerate() {
            if row(&format!("cine-shot-to-{n}"), &format!("To {}", p.name), "Goes over to this camera point while it lasts").show(ui) {
                asked.push(acts::go(doc, clip, Some(&p.name)));
            }
        }
    });
    let nobody = line.cast.is_empty().then_some("There is nobody in it yet");
    menu::sub(ui, "cine-shot-with", "Go along with", "The camera keeps its distance from somebody who moves", nobody, || {
        if row("cine-shot-alone", "Nobody", "It stands by itself").show(ui) {
            asked.push(acts::follow(doc, clip, None));
        }
        for (n, a) in line.cast.iter().enumerate() {
            if row(&format!("cine-shot-with-{n}"), &a.name, "The camera goes where they go").show(ui) {
                asked.push(acts::follow(doc, clip, Some(&a.name)));
            }
        }
    });
    for asked in asked {
        match asked {
            Ok(change) => did.push(change),
            Err(why) => cx.app.info(crate::app::cinematics::words::sentence(&why)),
        }
    }
}

/// The menu over a key.
fn key(cx: &mut Cx<'_, '_>, line: &Timeline, sheet: &Sheet, id: u32) {
    let ui = cx.ui;
    let Some(of) = sheet.keys.get(&id) else { return };
    let Ok(clip) = line.main.clip(of.clip) else { return };
    let value = clip.what.props().into_iter().find(|(p, _)| *p == of.prop).map(|(_, v)| v.value(clip.content(f64::from(of.at))));
    menu::sub(ui, "cine-key-ease", "On to the next", "How the value goes from this key to the one after", None, || {
        for (n, (ease, words, does)) in EASES.into_iter().enumerate() {
            if row(&format!("cine-key-ease-{n}"), words, does).show(ui)
                && let Some(value) = value.clone()
            {
                cx.actions.push(change(vec![Change::SetProp { clip: of.clip, prop: of.prop.into(), at: of.at, value, key: true, ease: Some(ease) }]));
            }
        }
    });
    if row("cine-key-delete", "Delete", "The value goes on as the keys round it say").icon(Icon::Delete).key(Bound::Panel("Delete what is picked")).danger().show(ui) {
        cx.actions.push(change(vec![Change::RemoveKey { clip: of.clip, prop: of.prop.into(), at: of.at }]));
    }
}

/// The menu over a track.
pub(super) fn track_rows(cx: &mut Cx<'_, '_>, line: &Timeline, id: u64) {
    let ui = cx.ui;
    let Ok(track) = line.main.track(id) else { return };
    let set = |mute, solo, lock| Change::SetTrack { track: id, name: None, mute, solo, lock };
    let mut did = Vec::new();
    if row("cine-track-mute", "Leave it out", "It stays here and does nothing").key(Bound::Panel("Turn the picked track off or on")).check(track.mute).show(ui) {
        did.push(set(Some(!track.mute), None, None));
    }
    if row("cine-track-solo", "Only this one", "Leaves out every other track").check(track.solo).show(ui) {
        did.push(set(None, Some(!track.solo), None));
    }
    if row("cine-track-lock", "Lock it", "Nothing on it changes until it is unlocked").icon(Icon::Lock).check(track.lock).show(ui) {
        did.push(set(None, None, Some(!track.lock)));
    }
    if let Some(actor) = &track.actor {
        menu::rule(ui);
        self::actor(cx, line, actor, false);
    }
    menu::rule(ui);
    let off = track.lock.then_some("It is locked");
    if row("cine-track-delete", "Delete the track", "With everything on it").icon(Icon::Delete).danger().off(off).show(ui) {
        did.push(Change::RemoveTrack { track: id });
    }
    if !did.is_empty() {
        cx.actions.push(change(did));
    }
}

/// The name the level's scripts have for what is selected in the World.
fn selected(app: &App) -> Option<String> {
    let (kind, index) = app.session.selected()?;
    tag_api::placement_name(app.session.scenario()?, kind, index).map(str::to_owned)
}

/// The menu over somebody in it. `whole` is a menu that is only theirs, and
/// not that of one of their tracks.
pub(super) fn actor(cx: &mut Cx<'_, '_>, line: &Timeline, name: &str, whole: bool) {
    let ui = cx.ui;
    let Some(was) = line.actor(name) else { return };
    let head = cx.app.cinematics.playhead;
    let Some((doc, _)) = own(cx.app) else { return };
    let nowhere = doc.flags.is_empty().then_some("There is no mark to walk to. Add one in the level first");
    let mut walks = Vec::new();
    menu::sub(ui, "cine-actor-walk", "Walk to a mark", "They set off at the playhead", nowhere, || {
        for (n, f) in doc.flags.iter().enumerate() {
            if row(&format!("cine-actor-walk-{n}"), &f.name, "Straight there, at a walk").show(ui) {
                walks.push(acts::walk(doc, name, &f.name, head));
            }
        }
    });
    for walk in walks {
        match walk {
            Ok(walk) => cx.actions.push(change(vec![walk])),
            Err(why) => cx.app.info(crate::app::cinematics::words::sentence(&why)),
        }
    }
    let other = selected(cx.app).filter(|n| !n.eq_ignore_ascii_case(&was.object));
    let off = other.is_none().then_some("Select somebody else in the level first, one with a name");
    if row("cine-actor-pick", "Pick another", "What is selected in the level plays this part").icon(Icon::Players).off(off).show(ui)
        && let Some(object) = other
    {
        let to = ::workspace::cinematic::timeline::Actor { object, tag: None, ..was.clone() };
        cx.actions.push(change(vec![Change::SetActor { actor: name.to_owned(), to }]));
    }
    let still = (!cx.app.cinematic_can_look()).then_some("The game has to be running");
    if row("cine-actor-play", "Play as them", "You play their part in the game. Record keeps it").icon(Icon::Controller).off(still).show(ui) {
        cx.actions.push(act(CinematicAction::Possess(was.object.clone())));
    }
    if whole {
        menu::rule(ui);
        if row("cine-actor-delete", "Take them out", "With everything they do").icon(Icon::Delete).danger().show(ui) {
            cx.actions.push(change(vec![Change::RemoveActor { actor: name.to_owned() }]));
        }
    }
}

/// The menu over a level's own.
fn scripted(cx: &mut Cx<'_, '_>, sheet: &Sheet, item: Option<Item>) {
    let ui = cx.ui;
    if cx.app.cinematics.row().is_none() {
        return;
    }
    let target = match item {
        Some(Item::Clip(id)) => sheet.targets.get(&id).cloned(),
        _ => None,
    };
    match target {
        Some(Target::Shot(shot, _)) => {
            let now = cx.app.cinematics.piece().and_then(|p| p.shots.iter().find(|s| s.index == shot)).map(CutStyle::of);
            let off = (now == Some(CutStyle::Other)).then_some("This shot is an animation in the script");
            menu::sub(ui, "cine-own-comes", "Comes in", "How the camera goes from the shot before to this one", off, || {
                for (n, (style, words, does)) in STYLES.into_iter().enumerate() {
                    if row(&format!("cine-own-comes-{n}"), words, does).radio(now == Some(style)).show(ui) {
                        cx.actions.push(act(CinematicAction::SetStyle { shot, style }));
                    }
                }
            });
        }
        Some(Target::Actor(name)) => {
            let off = (!cx.app.cinematic_can_look()).then_some("The game has to be running");
            if row("cine-own-play", "Play as them", "You play their part in the game. Record keeps it").icon(Icon::Controller).off(off).show(ui) {
                cx.actions.push(act(CinematicAction::Possess(name)));
            }
        }
        _ => {}
    }
    menu::rule(ui);
    mine(cx);
}

/// The menu over a camera point, a mark or a title in the tree.
pub(super) fn thing(cx: &mut Cx<'_, '_>, pick: Pick) {
    let ui = cx.ui;
    let point = match pick {
        Pick::Point(i) => own(cx.app).and_then(|(doc, _)| doc.points.get(i).map(|p| p.name.clone())),
        _ => None,
    };
    if let Some(point) = point
        && row("cine-thing-shot", "A shot from it", "Puts a shot from this camera at the playhead").icon(Icon::Camera).show(ui)
    {
        cx.actions.push(change(vec![acts::shot_from(&point, cx.app.cinematics.playhead)]));
    }
    if let Some(gone) = remove(pick)
        && row("cine-thing-delete", "Delete", "Takes it away").icon(Icon::Delete).danger().show(ui)
    {
        cx.actions.push(gone);
    }
}

/// The menu over a named mark on the ruler: a package's own by its id, one
/// beside a level's own by its place in the list.
pub(super) fn moment(cx: &mut Cx<'_, '_>, mine: bool, key: u64, name: &str) {
    let ui = cx.ui;
    let index = key as usize;
    menu::group(ui, "Name");
    let mut typed = name.to_owned();
    let tip = Tip::new("Name", "What the ruler calls this moment");
    if TextField::new("cine-moment-name", tip, "A name", size::FORM_LABEL_W).show(ui, &mut typed) && !typed.trim().is_empty() {
        let typed = typed.trim().to_owned();
        cx.actions.push(if mine {
            drag(vec![Change::SetMark { mark: key, from: None, to: None, text: Some(typed) }])
        } else {
            act(CinematicAction::MarkerSet { index, tick: None, name: Some(typed) })
        });
    }
    menu::rule(ui);
    let head = cx.app.cinematics.playhead;
    if row("cine-moment-here", "Move it to the playhead", "Puts the mark at the moment you see").icon(Icon::Flag).show(ui) {
        cx.actions.push(if mine {
            change(vec![Change::SetMark { mark: key, from: Some(head), to: None, text: None }])
        } else {
            act(CinematicAction::MarkerSet { index, tick: Some(head), name: None })
        });
    }
    if row("cine-moment-delete", "Delete", "Takes the mark away").icon(Icon::Delete).danger().show(ui) {
        cx.actions.push(if mine { change(vec![Change::RemoveMark { mark: key }]) } else { act(CinematicAction::MarkerRemove(index)) });
    }
}

/// The menu over one of the level's cinematics.
pub(super) fn scene(cx: &mut Cx<'_, '_>, name: &str) {
    let ui = cx.ui;
    let off = (!cx.app.cinematic_can_look()).then_some("The game has to be running");
    if row("cine-scene-play", "Play it in the game", "All of it, from the start").icon(Icon::Play).off(off).show(ui) {
        cx.actions.push(act(CinematicAction::Play(name.to_owned())));
    }
    let yours = cx.app.cinematics.authored.index(name).is_some();
    if yours {
        if row("cine-scene-save", "Save it", "Writes it to the package").icon(Icon::Save).show(ui) {
            cx.actions.push(act(CinematicAction::Save(Some(name.to_owned()))));
        }
    } else if row("cine-scene-mine", "Make it mine", "Copies it into your package, where everything in it can change").icon(Icon::Copy).show(ui) {
        cx.actions.extend([act(CinematicAction::Select(name.to_owned())), act(CinematicAction::Mine)]);
    }
}
