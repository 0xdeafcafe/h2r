//! The Sound screen's documents over invented sounds (no game data).
use std::path::{Path, PathBuf};

use scenario_edit::fixture::META_FILE;
use sound_edit::{Target, When};
use sound_edit::project::{Change, Edge, Loop, On, Ripple, Selection};
use sound_edit::{SoundDoc, Wave};

use super::*;
use crate::app::Action;
use crate::api::sound::tests::{mouth_map, sound_map};
use crate::app::tag_tests;

/// The invented map's sound.
const SND: &str = r"objects\test\blaster";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-mix-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app_with(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.audition.headless = true;
    app
}

fn app_on(t: &Temp, map: Vec<u8>) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, map, tag_tests::registry());
    app.audition.headless = true;
    app
}

/// A WAV of `frames` at 22,050 Hz, all at `level`.
fn file(t: &Temp, name: &str, level: i16, frames: usize) -> PathBuf {
    let path = t.0.join(name);
    let wave = Wave { channels: 1, rate: 22_050, pcm: vec![level; frames] };
    std::fs::write(&path, wave.to_wav()).unwrap();
    path
}

fn open(app: &mut App, path: &Path) -> u64 {
    let id = app.mix_open(path).unwrap();
    app.mix_finish(id).unwrap();
    id
}

fn mix(app: &App, id: u64) -> &Mix {
    app.mixes.get(id).unwrap()
}

/// Each clip of the first track as its start and its end.
fn places(app: &App, id: u64) -> Vec<(u64, u64)> {
    mix(app, id).project().tracks[0].clips.iter().map(|c| (c.at, c.end())).collect()
}

fn stretch(app: &mut App, id: u64, from: u64, to: u64) {
    let mix = app.mixes.get_mut(id).unwrap();
    mix.stretch = Some(Selection { from, to, tracks: vec![mix.project().tracks[0].id] });
}

fn edit(app: &mut App, id: u64, edit: Edit) -> Vec<u64> {
    app.mix_edit(id, edit, None).unwrap()
}

#[test]
fn a_file_opens_as_a_tab_in_front_with_nothing_to_save() {
    let t = Temp::new("open");
    let mut app = app_with(&t);
    let path = file(&t, "door.wav", 1000, 2205);
    let id = open(&mut app, &path);
    let doc = Doc::Sound(id);
    assert_eq!(app.front_doc(), Some(doc));
    assert_eq!((app.doc_title(doc).as_str(), app.doc_dirty(doc), app.doc_can(doc)), ("door", false, (false, false)));
    assert_eq!(places(&app, id), [(0, 2205)]);
    app.dispatch(Action::CloseDoc(doc));
    assert!(app.mixes.all().is_empty() && app.pending().is_none());
}

#[test]
fn a_change_is_on_the_stretch_then_the_picked_clips_then_all() {
    let t = Temp::new("on");
    let mut app = app_with(&t);
    let id = {
        let path = file(&t, "a.wav", 1000, 1000);
        open(&mut app, &path)
    };
    stretch(&mut app, id, 200, 500);
    edit(&mut app, id, Edit::Remove { on: None, ripple: Ripple::Off });
    assert_eq!(places(&app, id), [(0, 200), (500, 1000)]);
    // Silence leaves the stretch. Let go of, and a clip picked, the change
    // is on that.
    let second = mix(&app, id).project().tracks[0].clips[1].id;
    let m = app.mixes.get_mut(id).unwrap();
    m.stretch = None;
    m.picked = vec![second];
    edit(&mut app, id, Edit::Change { on: None, change: Change::Volume { db: -6.0 } });
    let gains = |app: &App| mix(app, id).project().tracks[0].clips.iter().map(|c| c.gain_db).collect::<Vec<_>>();
    assert_eq!(gains(&app), [0.0, -6.0]);
    app.mixes.get_mut(id).unwrap().picked.clear();
    edit(&mut app, id, Edit::Change { on: None, change: Change::Volume { db: 1.0 } });
    assert_eq!(gains(&app), [1.0, -5.0]);
    // Each is a step of the tab's own undo.
    app.dispatch(Action::UndoDoc(Doc::Sound(id)));
    app.dispatch(Action::UndoDoc(Doc::Sound(id)));
    assert_eq!(gains(&app), [0.0, 0.0]);
    assert_eq!(app.doc_can(Doc::Sound(id)), (true, true));
}

#[test]
fn a_cut_goes_into_another_sound_with_what_it_plays() {
    let t = Temp::new("paste");
    let mut app = app_with(&t);
    let (a, b) = (file(&t, "a.wav", 1000, 1000), file(&t, "b.wav", 2000, 600));
    let (a, b) = (open(&mut app, &a), open(&mut app, &b));
    stretch(&mut app, a, 100, 400);
    edit(&mut app, a, Edit::Cut(None));
    assert_eq!(places(&app, a), [(0, 100), (100, 700)]);
    assert_eq!((mix(&app, a).head, mix(&app, a).stretch.is_none()), (100, true));
    app.mixes.get_mut(b).unwrap().head = 200;
    let new = edit(&mut app, b, Edit::Paste { at: None, track: None, ripple: Ripple::Tracks });
    assert_eq!(places(&app, b), [(0, 200), (200, 500), (500, 900)]);
    assert_eq!((mix(&app, b).picked.clone(), mix(&app, b).head), (new.clone(), 500));
    app.mix_finish(b).unwrap();
    // Asking for a waveform is what has it worked out.
    let columns = |app: &mut App| app.mixes.get_mut(b).unwrap().columns(new[0], 0.0, 300.0, 3);
    columns(&mut app);
    app.mix_finish(b).unwrap();
    let heard = columns(&mut app);
    assert_eq!(heard.len(), 3);
    assert!((heard[1][1] - 1000.0 / 32768.0).abs() < 1e-3, "{heard:?}");
}

#[test]
fn a_drag_is_one_step_and_escape_takes_it_back() {
    let t = Temp::new("drag");
    let mut app = app_with(&t);
    let path = file(&t, "a.wav", 1000, 1000);
    let id = open(&mut app, &path);
    let clip = mix(&app, id).project().tracks[0].clips[0].id;
    let moved = |by| Edit::Move { clips: vec![clip], by, rows: 0, ripple: Ripple::Off };
    for by in [10, 60, 40] {
        app.mix_edit(id, moved(by), Some(7)).unwrap();
    }
    assert_eq!(places(&app, id), [(40, 1040)]);
    assert_eq!(mix(&app, id).steps().collect::<Vec<_>>(), ["Move"]);
    let trimmed = |to| Edit::Trim { clip, edge: Edge::End, to, ripple: Ripple::Off };
    app.mix_edit(id, trimmed(500), Some(8)).unwrap();
    assert_eq!(places(&app, id), [(40, 500)]);
    app.dispatch(Action::Mix(MixAction::PutBack { mix: id, run: 8 }));
    assert_eq!(places(&app, id), [(40, 1040)]);
    assert_eq!(app.doc_can(Doc::Sound(id)), (true, false));
}

#[test]
fn a_file_is_brought_in_on_a_track_of_its_own_and_an_empty_sound_takes_its_rate() {
    let t = Temp::new("import");
    let mut app = app_with(&t);
    let id = app.mix_new();
    assert_eq!(mix(&app, id).rate(), 44_100);
    let (a, b) = (file(&t, "a.wav", 1000, 1000), file(&t, "Hum Low.wav", 500, 300));
    app.mix_import(id, &a, None, 0).unwrap();
    assert!(app.mix_play(id).is_err(), "nothing is read yet");
    app.mix_finish(id).unwrap();
    assert_eq!(mix(&app, id).rate(), 22_050);
    app.mix_import(id, &b, None, 50).unwrap();
    // The same again is one sound twice.
    app.mix_import(id, &b, None, 400).unwrap();
    app.mix_finish(id).unwrap();
    let p = mix(&app, id).project();
    let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["a", "Hum Low", "Hum Low"]);
    assert_eq!((p.sources.len(), p.tracks[1].clips[0].at), (2, 50));
    assert!(app.mix_import(id, &t.0.join("none.wav"), None, 0).is_err());
}

#[test]
fn a_file_dropped_on_the_window_goes_into_the_sound_in_front() {
    let t = Temp::new("drop");
    let mut app = app_with(&t);
    let path = file(&t, "a.WAV", 1000, 1000);
    assert!(app.mix_file_drop(&path).is_none(), "with none in front it goes where it always did");
    let id = open(&mut app, &path);
    app.mixes.get_mut(id).unwrap().head = 600;
    assert!(app.mix_file_drop(Path::new("a.png")).is_none());
    let import = app.mix_file_drop(&path).unwrap();
    app.dispatch(import);
    app.mix_finish(id).unwrap();
    let p = mix(&app, id).project();
    assert_eq!((p.tracks.len(), p.tracks[1].clips[0].at), (2, 600));
}

#[test]
fn a_part_too_loud_for_the_file_is_counted() {
    let t = Temp::new("loud");
    let mut app = app_with(&t);
    let path = file(&t, "a.wav", 20_000, 500);
    let id = open(&mut app, &path);
    let level = mix(&app, id).level().unwrap();
    assert!((level.peak - 20_000.0 / 32768.0).abs() < 1e-3 && level.over == 0, "{level:?}");
    edit(&mut app, id, Edit::Change { on: None, change: Change::Volume { db: 12.0 } });
    assert_eq!(mix(&app, id).level(), None);
    app.mix_finish(id).unwrap();
    assert!(mix(&app, id).level().unwrap().over > 0);
    edit(&mut app, id, Edit::Change { on: None, change: Change::Level { dbfs: -1.0 } });
    app.mix_finish(id).unwrap();
    assert_eq!(mix(&app, id).level().unwrap().over, 0);
}

#[test]
fn it_plays_from_the_playhead_and_goes_back_there() {
    let t = Temp::new("play");
    let mut app = app_with(&t);
    // Ten seconds, so it plays for as long as the test looks.
    let path = file(&t, "a.wav", 1000, 220_500);
    let id = open(&mut app, &path);
    app.mix_seek(id, 1_000, false).unwrap();
    app.mix_play(id).unwrap();
    assert_eq!(app.mix_playing(), Some(id));
    assert!(app.mix_head(id) >= 1_000);
    // Sought as it plays, it goes on from there and back to there.
    app.mix_seek(id, 100_000, true).unwrap();
    assert!(app.mix_stop(false));
    assert_eq!((app.mix_playing(), app.mix_head(id)), (None, 100_000));
    assert!(!app.mix_stop(false));
    // Another sound takes its turn.
    app.mix_play(id).unwrap();
    app.sound_play_stereo(vec![0.0; 96_000].into(), 0, None).unwrap();
    assert_eq!(app.mix_playing(), None);
}

#[test]
fn what_repeats_is_the_marked_part_then_the_stretch_then_all() {
    let t = Temp::new("repeat");
    let mut app = app_with(&t);
    let path = file(&t, "a.wav", 1000, 1000);
    let id = open(&mut app, &path);
    assert_eq!(mix(&app, id).repeats(), (0, 1000));
    stretch(&mut app, id, 100, 300);
    assert_eq!(mix(&app, id).repeats(), (100, 300));
    edit(&mut app, id, Edit::Repeat(Some(Loop { from: 50, to: 90 })));
    assert_eq!(mix(&app, id).repeats(), (50, 90));
}

#[test]
fn a_sound_is_as_loud_at_a_distance_as_the_game_has_it() {
    assert_eq!(heard_at([1.0, 10.0], 0.5), 1.0);
    assert!((heard_at([1.0, 10.0], 5.5) - 0.5 / 5.5).abs() < 1e-12);
    assert_eq!(heard_at([1.0, 10.0], 12.0), 0.0);
    // A sound with no near distance still has a loudest point.
    assert_eq!(heard_at([0.0, 10.0], 0.0), 1.0);
}

#[test]
fn a_sound_of_the_level_is_saved_over_and_opens_again_on_its_tracks() {
    let t = Temp::new("save");
    let mut app = app_on(&t, sound_map());
    let tag = crate::app::audition::sound_named(app.shown_tags(), SND).unwrap();
    let id = app.mix_open_sound(tag, 0, 0).unwrap();
    app.mix_finish(id).unwrap();
    assert_eq!((mix(&app, id).title().as_str(), mix(&app, id).rate(), mix(&app, id).end()), ("blaster", 22_050, 38_400));
    assert!(!app.doc_dirty(Doc::Sound(id)));
    // The same take is the same tab.
    assert_eq!(app.mix_open_sound(tag, 0, 0), Ok(id));

    let target = mix(&app, id).project().target.clone().unwrap();
    edit(&mut app, id, Edit::Target(Some(Target { distance: Some([2.0, 30.0]), class: Some("ui".into()), ..target })));
    stretch(&mut app, id, 1_000, 38_400);
    edit(&mut app, id, Edit::Remove { on: None, ripple: Ripple::Tracks });
    let saved = app.mix_save(id, None).unwrap();
    assert_eq!((saved.tag.as_str(), saved.clipped), (SND, 0));
    assert!(saved.path.ends_with("sources/sounds/blaster/blaster-0.mix.yaml"), "{}", saved.path.display());
    assert!(!app.doc_dirty(Doc::Sound(id)));
    let read = |name: &str| std::fs::read(saved.path.with_file_name(name)).unwrap();
    assert_eq!(Wave::from_wav(&read("blaster-0.wav")).unwrap().frames(), 1_000);
    let doc = SoundDoc::from_yaml(&String::from_utf8(read("blaster-0.sound.yaml")).unwrap()).unwrap();
    assert_eq!((doc.replace, doc.distance, doc.class.as_deref()), (true, Some([2.0, 30.0]), Some("ui")));

    // Closed and opened from the tag, it is the document and not the take.
    app.dispatch(Action::CloseDoc(Doc::Sound(id)));
    let again = app.mix_open_sound(tag, 0, 0).unwrap();
    app.mix_finish(again).unwrap();
    assert_ne!(again, id);
    let clip = &mix(&app, again).project().tracks[0].clips[0];
    assert_eq!((clip.len, mix(&app, again).project().sources[&clip.source].frames), (1_000, 38_400));
    assert_eq!(mix(&app, again).path, Some(saved.path));
}

/// [`mouth_map`] with audio in its second take too: the first's.
fn two_takes() -> Vec<u8> {
    let mut b = mouth_map();
    let takes = META_FILE + 0x1200 + 0x64;
    // Its size, its first chunk and how many it has.
    b.copy_within(takes + 8..takes + 16, takes + 16 + 8);
    b
}

#[test]
fn saving_one_take_keeps_what_another_was_saved_as() {
    let t = Temp::new("takes");
    let mut app = app_on(&t, two_takes());
    let tag = crate::app::audition::sound_named(app.shown_tags(), SND).unwrap();
    let save = |app: &mut App, take: usize, frames: u64| {
        let id = app.mix_open_sound(tag, 0, take).unwrap();
        app.mix_finish(id).unwrap();
        let end = mix(app, id).end();
        stretch(app, id, frames, end);
        edit(app, id, Edit::Remove { on: None, ripple: Ripple::Tracks });
        app.mix_save(id, None).unwrap().path
    };
    let first = save(&mut app, 0, 500);
    save(&mut app, 1, 700);
    let frames = |name: &str| Wave::from_wav(&std::fs::read(first.with_file_name(name)).unwrap()).unwrap().frames();
    assert_eq!((frames("blaster-0.wav"), frames("blaster-1.wav")), (500, 700));
}

#[test]
fn a_new_sound_is_one_of_the_package_and_a_bad_place_is_refused() {
    let t = Temp::new("new");
    let mut app = app_with(&t);
    let path = file(&t, "Door Slam.wav", 1000, 2205);
    let id = open(&mut app, &path);
    let tracks = vec![mix(&app, id).project().tracks[0].id];
    let on = Some(On::Range(Selection { from: 0, to: 100, tracks }));
    edit(&mut app, id, Edit::Change { on, change: Change::Reverse });
    let saved = app.mix_save(id, None).unwrap();
    assert_eq!(saved.tag, own(r"sounds\door-slam"));
    assert_eq!(app.doc_title(Doc::Sound(id)), "door-slam");
    let wav = saved.path.to_string_lossy().replace(".mix.yaml", ".wav");
    assert_eq!(Wave::from_wav(&std::fs::read(wav).unwrap()).unwrap().frames(), 2205);
    // A third take before the second is nowhere to go, a new sound has one
    // pitch range, and a game's own sound needs its level.
    let slam = Target::new(&own(r"sounds\door-slam"));
    for target in [Target { permutation: 2, ..slam.clone() }, Target { range: 1, ..slam }, Target::new(r"sound\weapons\rifle")] {
        edit(&mut app, id, Edit::Target(Some(target)));
        assert!(app.mix_save(id, None).is_err());
        assert!(app.doc_dirty(Doc::Sound(id)));
    }
}

#[test]
fn a_new_sound_is_given_more_takes_and_each_is_saved_by_itself() {
    let t = Temp::new("more-takes");
    let mut app = app_with(&t);
    let to = |app: &mut App, permutation: usize, class: Option<&str>, frames: usize| {
        let path = file(&t, "a.wav", 1000, frames);
        let id = open(app, &path);
        let class = class.map(str::to_owned);
        edit(app, id, Edit::Target(Some(Target { permutation, class, ..Target::new(&own(r"sounds\knock")) })));
        (id, app.mix_save(id, None))
    };
    let (id, first) = to(&mut app, 0, Some("ambient_machinery"), 300);
    let first = first.unwrap().path;
    assert_eq!(app.mix_takes(id).count, 1);
    let (other, second) = to(&mut app, 1, None, 500);
    let second = second.unwrap().path;
    assert_eq!((app.mix_takes(id).count, app.mix_takes(other).count), (2, 2), "the first tab knows of it too");

    let wav = |path: &std::path::Path| Wave::from_wav(&std::fs::read(path.to_string_lossy().replace(".mix.yaml", ".wav")).unwrap()).unwrap().frames();
    let doc = || SoundDoc::from_yaml(&std::fs::read_to_string(first.to_string_lossy().replace(".mix.yaml", ".sound.yaml")).unwrap()).unwrap();
    assert_eq!((wav(&first), wav(&second)), (300, 500));
    let stem = first.file_name().unwrap().to_string_lossy().replace(".mix.yaml", "");
    let files: Vec<String> = doc().permutations.into_iter().map(|p| p.file).collect();
    assert_eq!(files, [format!("sounds/{stem}-1.wav")]);
    assert_eq!(doc().class.as_deref(), Some("ambient_machinery"), "the second take left it alone");

    // Each again: the other is as it was, and the document of it opens.
    assert!(to(&mut app, 1, None, 700).1.is_ok());
    assert!(to(&mut app, 0, None, 900).1.is_ok());
    assert_eq!((wav(&first), wav(&second), doc().permutations.len()), (900, 700, 1));
    assert_eq!(doc().class, None, "the first take says what the sound is");
    assert!(app.mix_open(&second).is_ok());
}

/// [`sound_map`] with a second pitch range, of the one take the first has.
fn two_ranges() -> Vec<u8> {
    let mut b = sound_map();
    let g = META_FILE + 0x1200;
    // Moved to where there is room for two of them, with their count.
    b.copy_within(g + 0x58..g + 0x64, g + 0x180);
    b.copy_within(g + 0x58..g + 0x64, g + 0x18c);
    b[g + 4 * 8] = 2;
    let at = u32::from_le_bytes(b[g + 4 * 8 + 4..g + 4 * 8 + 8].try_into().unwrap()) + 0x180 - 0x58;
    b[g + 4 * 8 + 4..g + 4 * 8 + 8].copy_from_slice(&at.to_le_bytes());
    b[META_FILE + 0x1100 + 0xa] = 2;
    b
}

#[test]
fn a_take_of_another_pitch_range_is_saved_over_and_the_rest_stay() {
    let t = Temp::new("ranges");
    let mut app = app_on(&t, two_ranges());
    let tag = crate::app::audition::sound_named(app.shown_tags(), SND).unwrap();
    let save = |app: &mut App, range: usize, frames: u64| {
        let id = app.mix_open_sound(tag, range, 0).unwrap();
        app.mix_finish(id).unwrap();
        let end = mix(app, id).end();
        stretch(app, id, frames, end);
        edit(app, id, Edit::Remove { on: None, ripple: Ripple::Tracks });
        app.mix_save(id, None).unwrap().path
    };
    let high = save(&mut app, 1, 700);
    assert!(high.ends_with("sources/sounds/blaster/blaster-pitch2-0.mix.yaml"), "{}", high.display());
    let frames = |name: &str| Wave::from_wav(&std::fs::read(high.with_file_name(name)).unwrap()).unwrap().frames();
    assert_eq!((frames("blaster-0.wav"), frames("blaster-pitch2-0.wav")), (38_400, 700));
    save(&mut app, 0, 500);
    assert_eq!((frames("blaster-0.wav"), frames("blaster-pitch2-0.wav")), (500, 700));
    let doc = std::fs::read_to_string(high.with_file_name("blaster-0.sound.yaml")).unwrap();
    let doc = SoundDoc::from_yaml(&doc).unwrap();
    assert_eq!(doc.permutations.iter().map(|p| p.range).collect::<Vec<_>>(), [1]);

    let id = app.mix_open_sound(tag, 0, 0).unwrap();
    edit(&mut app, id, Edit::Target(Some(Target { range: 2, ..Target::new(SND) })));
    let why = app.mix_save(id, None).unwrap_err();
    assert!(why.contains("2 pitch ranges"), "{why}");
}

#[test]
fn a_sound_of_the_level_is_given_a_take_more_and_the_rest_stay() {
    let t = Temp::new("added");
    let mut app = app_on(&t, sound_map());
    let to = |app: &mut App, permutation: usize, frames: usize| {
        let path = file(&t, "a.wav", 1000, frames);
        let id = open(app, &path);
        edit(app, id, Edit::Target(Some(Target { permutation, ..Target::new(SND) })));
        (id, app.mix_save(id, None).map(|saved| saved.path))
    };
    // It has one: the next is its second, and there is no third before that.
    let (early, refused) = to(&mut app, 2, 300);
    assert!(refused.unwrap_err().contains("so 1 is the next"));
    assert_eq!(app.mix_takes(early).count, 1);
    let (second, path) = to(&mut app, 1, 300);
    let path = path.unwrap();
    assert!(path.ends_with("sources/sounds/blaster/blaster-1.mix.yaml"), "{}", path.display());
    let takes = app.mix_takes(second);
    assert_eq!((takes.count, takes.saved.as_ref()), (2, Some(&path)));
    let frames = |name: &str| Wave::from_wav(&std::fs::read(path.with_file_name(name)).unwrap()).unwrap().frames();
    assert_eq!((frames("blaster-0.wav"), frames("blaster-1.wav")), (38_400, 300));

    // Then a third, and the first is saved over: the added ones stay.
    assert!(to(&mut app, 2, 400).1.is_ok());
    assert!(to(&mut app, 0, 500).1.is_ok());
    assert_eq!(["blaster-0.wav", "blaster-1.wav", "blaster-2.wav"].map(frames), [500, 300, 400]);
    let doc = SoundDoc::from_yaml(&std::fs::read_to_string(path.with_file_name("blaster-0.sound.yaml")).unwrap()).unwrap();
    assert_eq!(doc.permutations.len(), 2);

    // It opens again as the tracks it was made from.
    app.dispatch(Action::CloseDoc(Doc::Sound(second)));
    let tag = crate::app::audition::sound_named(app.shown_tags(), SND).unwrap();
    let again = app.mix_open_sound(tag, 0, 1).unwrap();
    assert_eq!(mix(&app, again).path.as_ref(), Some(&path));
}

/// The whole path of the sound Unsorted made as `path`.
fn own(path: &str) -> String {
    format!(r"halo2\user\unsorted-00000001\{path}")
}

/// What package Unsorted has of looping sound `path`: its file.
fn loop_file(app: &App, path: &str) -> ::workspace::loop_file::LoopFile {
    let (dir, tags) = crate::app::package_doc::tag_sources(&app.data_root(), "scratch", content::package::Kind::Tag).unwrap();
    let source = &tags.iter().find(|t| t.0 == own(path)).unwrap().1;
    ::workspace::loop_file::LoopFile::parse(&std::fs::read_to_string(dir.join(source)).unwrap()).unwrap()
}

#[test]
fn a_new_looping_sound_is_made_of_a_marked_loop_and_given_more() {
    let t = Temp::new("new-loop");
    let mut app = app_on(&t, sound_map());
    let into = |track, alternate| Some(Looping::track(track, alternate));
    let hum = Target { looping: into(0, false), ..Target::new(&own(r"sounds\hum")) };
    let make = |app: &mut App, target: Target, name: &str, marked: Option<Loop>| {
        let path = file(&t, name, 1000, 6400);
        let id = open(app, &path);
        edit(app, id, Edit::Target(Some(target)));
        if marked.is_some() {
            edit(app, id, Edit::Repeat(marked));
        }
        (id, app.mix_save(id, None))
    };
    let middle = Some(Loop { from: 640, to: 3200 });
    let (_, unmarked) = make(&mut app, hum.clone(), "plain.wav", None);
    assert!(unmarked.unwrap_err().contains("marked to go round"));
    let (_, early) = make(&mut app, Target { looping: into(0, true), ..hum.clone() }, "early.wav", middle);
    assert!(early.unwrap_err().contains("track 1 is new"));

    let (id, saved) = make(&mut app, hum.clone(), "a.wav", middle);
    let saved = saved.unwrap();
    assert!(saved.path.ends_with("sources/music/sounds/hum/track0-0.mix.yaml"), "{}", saved.path.display());
    let made = loop_file(&app, r"sounds\hum");
    let named = |made: &::workspace::loop_file::LoopFile, field: &str| made.sound(&format!("tracks[0].{field}")).map(str::to_owned);
    assert_eq!(["sound_in", "sound_loop", "sound_out"].map(|f| named(&made, f)), ["start", "loop", "end"].map(|p| Some(own(&format!(r"sounds\hum_{p}")))));
    let lengths = |app: &App, path: &str| {
        let (dir, sounds) = crate::app::package_doc::sound_sources(&app.data_root(), "scratch").unwrap();
        let source = &sounds.iter().find(|s| s.0 == own(path)).unwrap().1;
        Wave::from_wav(&std::fs::read(dir.join(source)).unwrap()).unwrap().frames()
    };
    assert_eq!([r"sounds\hum_start", r"sounds\hum_loop", r"sounds\hum_end"].map(|p| lengths(&app, p)), [640, 2560, 3200]);
    let takes = app.mix_takes(id);
    assert_eq!((takes.count, takes.adds, takes.saved.as_ref()), (1, true, Some(&saved.path)));
    assert_eq!(takes.places.iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["Track 1", "Track 1, a new alternate", "One more track", "One more now and then"]);

    // An alternate, another track and another take, each saved by itself. A
    // start that is taken away goes, and the others stay.
    assert!(make(&mut app, Target { looping: into(0, true), ..hum.clone() }, "b.wav", middle).1.is_ok());
    assert!(make(&mut app, Target { looping: into(1, false), ..hum.clone() }, "c.wav", middle).1.is_ok());
    assert!(make(&mut app, Target { looping: into(3, false), ..hum.clone() }, "c.wav", middle).1.is_err(), "the game plays three");
    let whole = Some(Loop { from: 0, to: 6400 });
    let (_, over) = make(&mut app, hum.clone(), "d.wav", whole);
    over.unwrap();
    let made = loop_file(&app, r"sounds\hum");
    assert_eq!(made.rows("tracks"), 2);
    assert_eq!(["sound_in", "sound_loop", "sound_out", "sound_alternate_loop"].map(|f| named(&made, f).is_some()), [false, true, false, true]);
    assert_eq!(made.sound("tracks[1].sound_loop"), Some(own(r"sounds\hum_track2_loop").as_str()));
    let (id, second) = make(&mut app, Target { permutation: 1, ..hum.clone() }, "e.wav", whole);
    second.unwrap();
    assert_eq!(app.mix_takes(id).count, 2);

    // It builds, its sounds before it, and opens again on its tracks.
    let package = crate::app::package_doc::loaded(&app.data_root(), "scratch").unwrap();
    assert!(::workspace::check_package(&package).is_empty());
    let items = &package.package.manifest.items;
    let place = |kind: content::package::Kind| items.iter().rposition(|i| i.kind == kind).unwrap();
    assert!(place(content::package::Kind::Tag) > place(content::package::Kind::Sound));
    app.dispatch(Action::CloseDoc(Doc::Sound(id)));
    let again = app.mix_open_new_loop(&own(r"sounds\hum"), Looping::track(0, true), 0).unwrap();
    assert_eq!(mix(&app, again).title(), "hum alternate");
    assert!(app.mix_open_new_loop(&own(r"sounds\hum"), Looping::track(2, false), 0).unwrap_err().contains("no looping sound"));
}

/// A sound of `marked` made and saved into `target`, and its document.
fn save_into(app: &mut App, t: &Temp, target: Target, marked: Option<Loop>) -> (u64, Result<PathBuf, String>) {
    let path = file(t, "a.wav", 1000, 6400);
    let id = open(app, &path);
    edit(app, id, Edit::Target(Some(target)));
    if marked.is_some() {
        edit(app, id, Edit::Repeat(marked));
    }
    (id, app.mix_save(id, None).map(|saved| saved.path))
}

const WHOLE: Option<Loop> = Some(Loop { from: 0, to: 6400 });

#[test]
fn a_detail_and_a_way_out_are_one_sound_each_and_are_taken_out_again() {
    let t = Temp::new("loop-detail");
    let mut app = app_on(&t, sound_map());
    let into = |looping: Looping| Target { looping: Some(looping), ..Target::new(&own(r"sounds\hum")) };
    let drip = Target { every: Some([2.0, 4.0]), when: Some(When::Usual), ..into(Looping::detail(0)) };
    let why = save_into(&mut app, &t, drip.clone(), None).1.unwrap_err();
    assert!(why.contains("a track of it is saved first"), "{why}");
    save_into(&mut app, &t, into(Looping::track(0, false)), WHOLE).1.unwrap();
    let why = save_into(&mut app, &t, into(Looping::way_out(0)), None).1.unwrap_err();
    assert!(why.contains("no alternate"), "{why}");
    save_into(&mut app, &t, into(Looping::track(0, true)), WHOLE).1.unwrap();

    // Neither needs a loop marked.
    let path = save_into(&mut app, &t, into(Looping::way_out(0)), None).1.unwrap();
    assert!(path.ends_with("sources/music/sounds/hum/track0-way-out-0.mix.yaml"), "{}", path.display());
    let (id, path) = save_into(&mut app, &t, drip, None);
    let path = path.unwrap();
    assert!(path.ends_with("sources/music/sounds/hum/detail0-0.mix.yaml"), "{}", path.display());
    let made = loop_file(&app, r"sounds\hum");
    assert_eq!(made.sound("tracks[0].sound_alternate_transition_out"), Some(own(r"sounds\hum_alternate_out").as_str()));
    assert_eq!((made.rows("detail_sounds"), made.sound("detail_sounds[0].sound")), (1, Some(own(r"sounds\hum_detail1").as_str())));
    assert_eq!(made.pair("detail_sounds[0].random_period_bounds"), Some([2.0, 4.0]));
    assert_eq!(made.get("detail_sounds[0].flags").and_then(|v| v.as_u64()), Some(1));
    let takes = app.mix_takes(id);
    assert_eq!((takes.count, takes.every, takes.when, takes.saved.as_ref()), (1, [2.0, 4.0], When::Usual, Some(&path)));
    let places: Vec<&str> = takes.places.iter().map(|p| p.1.as_str()).collect();
    let all = ["Track 1", "Track 1, alternate", "Track 1, out of the alternate", "One more track", "Now and then: hum_detail1", "One more now and then"];
    assert_eq!(places, all);

    // Taken out, its row is the next one's, which is heard as a new one is.
    app.mix_loop_out(id).unwrap();
    assert_eq!(mix(&app, id).project().target, None);
    let made = loop_file(&app, r"sounds\hum");
    assert_eq!((made.rows("detail_sounds"), made.sound("detail_sounds[0].sound")), (1, None));
    assert!(app.mix_loop_out(id).is_err(), "it goes nowhere now");
    save_into(&mut app, &t, into(Looping::detail(0)), None).1.unwrap();
    let made = loop_file(&app, r"sounds\hum");
    assert_eq!((made.rows("detail_sounds"), made.pair("detail_sounds[0].random_period_bounds")), (1, Some([5.0, 15.0])));
    assert_eq!(made.get("detail_sounds[0].flags").and_then(|v| v.as_u64()), Some(0));
    let package = crate::app::package_doc::loaded(&app.data_root(), "scratch").unwrap();
    assert!(::workspace::check_package(&package).is_empty());
}

#[test]
fn a_looping_sound_of_the_level_is_given_what_it_has_not_by_patches() {
    let t = Temp::new("level-loop");
    let mut app = app_on(&t, crate::api::lsnd::tests::music_map());
    let into = |looping: Looping| Target { looping: Some(looping), ..Target::new(r"sound\music\test_loop") };
    let patches = |app: &App| {
        let all = app.patches_read("scratch").unwrap();
        all.into_iter().filter(|p| p.tag.starts_with("lsnd:")).collect::<Vec<_>>()
    };
    save_into(&mut app, &t, into(Looping::track(0, true)), WHOLE).1.unwrap();
    let made = patches(&app);
    assert_eq!(made.len(), 1, "its track is there, and is told of one sound");
    assert!(made[0].block.is_empty());
    assert_eq!(made[0].set.iter().map(|l| (l.path.as_str(), l.value.as_str())).collect::<Vec<_>>(), [("tracks[0].sound_alternate_loop", Some(format!("snd!:{}", own(r"sounds\music\test_loop_alternate_loop")).as_str()))]);
    save_into(&mut app, &t, into(Looping::way_out(0)), None).1.unwrap();
    save_into(&mut app, &t, into(Looping::track(1, false)), WHOLE).1.unwrap();
    let (id, saved) = save_into(&mut app, &t, Target { when: Some(When::Alternate), ..into(Looping::detail(0)) }, None);
    saved.unwrap();
    let made = patches(&app);
    // The rows are there before what is in them is set.
    assert_eq!(made.len(), 2);
    assert_eq!(made[0].block.iter().map(|b| b.path.as_str()).collect::<Vec<_>>(), ["tracks", "detail_sounds"]);
    let value = |made: &[::workspace::patches::Patch], path: &str| made[1].set.iter().find(|l| l.path == path).map(|l| l.value.clone());
    assert_eq!(value(&made, "tracks[0].sound_alternate_transition_out").unwrap(), format!("snd!:{}", own(r"sounds\music\test_loop_alternate_out")));
    assert_eq!(value(&made, "tracks[1].sound_loop").unwrap(), format!("snd!:{}", own(r"sounds\music\test_loop_track2_loop")));
    assert_eq!(value(&made, "tracks[1].fade_out").unwrap().as_f64(), Some(0.2));
    assert_eq!(value(&made, "detail_sounds[0].sound").unwrap(), format!("snd!:{}", own(r"sounds\music\test_loop_detail1")));
    assert_eq!(value(&made, "detail_sounds[0].flags").unwrap().as_u64(), Some(2));
    assert_eq!(value(&made, "tracks[0].sound_loop"), None, "what it has is left alone");
    assert_eq!(app.mix_takes(id).when, When::Alternate);

    app.mix_loop_out(id).unwrap();
    assert!(value(&patches(&app), "detail_sounds[0].sound").unwrap().is_null());

    // A track of the level's stays, and one that was added goes with its row.
    let own = open(&mut app, &file(&t, "own.wav", 1000, 6400));
    edit(&mut app, own, Edit::Target(Some(into(Looping::track(0, false)))));
    assert!(app.mix_loop_out(own).unwrap_err().contains("track 1 is the level's own"));
    let (added, saved) = save_into(&mut app, &t, into(Looping::track(1, false)), WHOLE);
    saved.unwrap();
    app.mix_loop_out(added).unwrap();
    let less = patches(&app);
    assert_eq!(less[0].block.iter().map(|b| b.path.as_str()).collect::<Vec<_>>(), ["detail_sounds"]);
    assert!(value(&less, "tracks[1].sound_loop").is_none());

    // Rows that another patch adds would move these.
    let mut other = made[0].clone();
    (other.id, other.label) = ("p-0900".to_owned(), None);
    app.patches_edit("scratch", |list| {
        list.push(other);
        Ok(())
    })
    .unwrap();
    let why = save_into(&mut app, &t, into(Looping::detail(0)), None).1.unwrap_err();
    assert!(why.contains("patch p-0900: revert that first"), "{why}");
}

/// What the document at `path` goes into.
fn goes_into(path: &Path) -> Option<Target> {
    Project::from_yaml(&std::fs::read_to_string(path).unwrap()).unwrap().target
}

/// Nothing of sound `id` is unsaved.
fn is_saved(app: &App, id: u64) -> bool {
    *mix(app, id).project() == mix(app, id).saved
}

#[test]
fn a_take_added_to_a_sound_of_the_level_is_taken_out_and_the_next_moves_up() {
    let t = Temp::new("take-out");
    let mut app = app_on(&t, sound_map());
    let to = |app: &mut App, permutation: usize, frames: usize| {
        let id = open(app, &file(&t, "a.wav", 1000, frames));
        edit(app, id, Edit::Target(Some(Target { permutation, ..Target::new(SND) })));
        (id, app.mix_save(id, None).unwrap().path)
    };
    let (first, _) = to(&mut app, 0, 500);
    let (second, path) = to(&mut app, 1, 300);
    let (third, _) = to(&mut app, 2, 400);
    assert_eq!((app.mix_takes(third).count, app.mix_takes(third).own), (3, 1));
    let why = app.mix_take_out(first).unwrap_err();
    assert!(why.contains("take 1 is the sound's own"), "{why}");

    app.mix_take_out(second).unwrap();
    let frames = |name: &str| Wave::from_wav(&std::fs::read(path.with_file_name(name)).unwrap()).unwrap().frames();
    assert_eq!(["blaster-0.wav", "blaster-1.wav"].map(frames), [500, 400]);
    for gone in ["blaster-2.wav", "blaster-2.mix.yaml", "blaster-2.mix"] {
        assert!(!path.with_file_name(gone).exists(), "{gone}");
    }
    // The document of the third is the second's, saved and open.
    assert_eq!(goes_into(&path).unwrap().permutation, 1);
    assert_eq!((mix(&app, third).project().target.as_ref().unwrap().permutation, mix(&app, third).path.as_ref()), (1, Some(&path)));
    // Its own is kept, and goes nowhere.
    let kept = path.with_file_name("out-blaster-1.mix.yaml");
    assert_eq!((goes_into(&kept), mix(&app, second).path.as_ref()), (None, Some(&kept)));
    assert_eq!(mix(&app, second).project().target, None);
    assert!(is_saved(&app, second) && is_saved(&app, third));
    let mix = app.mixes.get_mut(third).unwrap();
    mix.undo_redo(true);
    mix.undo_redo(false);
    assert_eq!(mix.project().target.as_ref().unwrap().permutation, 1, "no step of it is the old number");

    assert_eq!(app.mix_takes(third).count, 2);
    app.mix_save(third, None).unwrap();
    app.mix_open(&kept).unwrap();
    let package = crate::app::package_doc::loaded(&app.data_root(), "scratch").unwrap();
    assert!(::workspace::check_package(&package).is_empty());
}

#[test]
fn a_take_of_a_new_sound_is_taken_out_and_its_first_is_not() {
    let t = Temp::new("new-take-out");
    let mut app = app_with(&t);
    let to = |permutation: usize| Target { permutation, ..Target::new(&own(r"sounds\knock")) };
    let [(first, path), (second, _), (third, last)] = [0, 1, 2].map(|n| {
        let (id, saved) = save_into(&mut app, &t, to(n), None);
        (id, saved.unwrap())
    });
    assert!(app.mix_take_out(first).is_err());
    app.mix_take_out(second).unwrap();
    assert!(app.mix_take_out(second).unwrap_err().contains("goes into no sound"));
    let settings = path.to_string_lossy().replace(".mix.yaml", ".sound.yaml");
    let files: Vec<String> = SoundDoc::from_yaml(&std::fs::read_to_string(settings).unwrap()).unwrap().permutations.into_iter().map(|p| p.file).collect();
    let stem = path.file_name().unwrap().to_string_lossy().replace(".mix.yaml", "");
    assert_eq!(files, [format!("sounds/{stem}-2.wav")], "the third is the second, in the file it has");
    assert_eq!((goes_into(&last).unwrap().permutation, mix(&app, third).project().target.as_ref().unwrap().permutation), (1, 1));
    assert_eq!(app.mix_takes(third).saved, Some(last));

    // The next one takes nobody's file.
    let (id, saved) = save_into(&mut app, &t, to(2), None);
    saved.unwrap();
    assert_eq!(app.mix_takes(id).count, 3);
}

#[test]
fn a_track_added_to_a_looping_sound_is_taken_out_and_the_next_moves_up() {
    let t = Temp::new("track-out");
    let mut app = app_on(&t, sound_map());
    let into = |looping: Looping| Target { looping: Some(looping), ..Target::new(&own(r"sounds\hum")) };
    let goes = |app: &App, id: u64| mix(app, id).project().target.as_ref().and_then(|t| t.looping);
    let (first, saved) = save_into(&mut app, &t, into(Looping::track(0, false)), WHOLE);
    saved.unwrap();
    assert!(!app.mix_takes(first).part);
    let why = app.mix_loop_out(first).unwrap_err();
    assert!(why.contains("only track"), "{why}");
    let (second, path) = save_into(&mut app, &t, into(Looping::track(1, false)), WHOLE);
    let path = path.unwrap();
    let (third, saved) = save_into(&mut app, &t, into(Looping::track(2, false)), WHOLE);
    saved.unwrap();
    let (alternate, saved) = save_into(&mut app, &t, into(Looping::track(2, true)), WHOLE);
    saved.unwrap();
    assert!(app.mix_takes(second).part);

    app.mix_loop_out(second).unwrap();
    let made = loop_file(&app, r"sounds\hum");
    assert_eq!(made.rows("tracks"), 2);
    assert_eq!(made.sound("tracks[1].sound_loop"), Some(own(r"sounds\hum_track3_loop").as_str()));
    assert_eq!(made.sound("tracks[1].sound_alternate_loop"), Some(own(r"sounds\hum_track3_alternate_loop").as_str()));
    assert_eq!(made.fields().filter(|(path, _)| path.starts_with("tracks[2]")).count(), 0);
    assert_eq!((goes(&app, second), goes(&app, third), goes(&app, alternate)), (None, Some(Looping::track(1, false)), Some(Looping::track(1, true))));
    assert_eq!((mix(&app, third).path.as_ref(), goes_into(&path).and_then(|t| t.looping)), (Some(&path), Some(Looping::track(1, false))));
    assert_eq!(goes_into(&path.with_file_name("out-track1-0.mix.yaml")), None);
    assert!(!path.with_file_name("track2-0.mix.yaml").exists());

    // A third again has a sound of its own, for the second plays the old one.
    save_into(&mut app, &t, into(Looping::track(2, false)), WHOLE).1.unwrap();
    assert_eq!(loop_file(&app, r"sounds\hum").sound("tracks[2].sound_loop"), Some(own(r"sounds\hum_track3_loop_2").as_str()));

    // An alternate goes with the way out of it.
    let (back, saved) = save_into(&mut app, &t, into(Looping::way_out(1)), None);
    saved.unwrap();
    app.mix_loop_out(alternate).unwrap();
    let made = loop_file(&app, r"sounds\hum");
    assert_eq!(["loop", "transition_out"].map(|f| made.sound(&format!("tracks[1].sound_alternate_{f}"))), [None, None]);
    assert_eq!((goes(&app, alternate), goes(&app, back)), (None, None));
    let package = crate::app::package_doc::loaded(&app.data_root(), "scratch").unwrap();
    assert!(::workspace::check_package(&package).is_empty());
}

#[test]
fn a_take_of_a_loop_goes_with_that_of_its_start_and_its_end() {
    let t = Temp::new("loop-take-out");
    let mut app = app_on(&t, sound_map());
    let into = |permutation: usize| Target { permutation, looping: Some(Looping::track(0, false)), ..Target::new(&own(r"sounds\hum")) };
    let middle = Some(Loop { from: 640, to: 3200 });
    let [_, second, third] = [0, 1, 2].map(|n| {
        let (id, saved) = save_into(&mut app, &t, into(n), middle);
        saved.unwrap();
        id
    });
    let parts = [r"sounds\hum_start", r"sounds\hum_loop", r"sounds\hum_end"].map(own);
    assert_eq!(parts.each_ref().map(|p| app.new_sound_takes("scratch", p)), [3, 3, 3]);
    app.mix_take_out(second).unwrap();
    assert_eq!(parts.each_ref().map(|p| app.new_sound_takes("scratch", p)), [2, 2, 2]);
    assert_eq!(mix(&app, third).project().target, Some(into(1)));
    assert!(mix(&app, third).path.as_ref().unwrap().ends_with("track0-1.mix.yaml"));
}

/// Every file of the package Studio saves to but its journal.
fn package_files(app: &App) -> BTreeMap<String, Vec<u8>> {
    fn read(dir: &Path, rel: &str, into: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = format!("{rel}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                read(&entry.path(), &format!("{name}/"), into);
            } else {
                into.insert(name, std::fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    read(&app.data_root().join("packages/scratch"), "", &mut files);
    files.retain(|name, _| !name.starts_with("journal"));
    files
}

/// The files that differ, by name: what is in them is too long to print.
fn differ<'a>(a: &'a BTreeMap<String, Vec<u8>>, b: &'a BTreeMap<String, Vec<u8>>) -> Vec<&'a str> {
    a.keys().chain(b.keys()).filter(|name| a.get(*name) != b.get(*name)).map(String::as_str).collect()
}

const QUIET: Edit = Edit::Change { on: None, change: Change::Volume { db: -6.0 } };

#[test]
fn undo_puts_a_take_back_with_its_files_and_the_numbers_and_redo_takes_it_out_again() {
    let t = Temp::new("take-out-undo");
    let mut app = app_on(&t, sound_map());
    let [first, second, third] = [(0, 500), (1, 300), (2, 400)].map(|(permutation, frames)| {
        let id = open(&mut app, &file(&t, "a.wav", 1000, frames));
        edit(&mut app, id, Edit::Target(Some(Target { permutation, ..Target::new(SND) })));
        app.mix_save(id, None).unwrap();
        id
    });
    let tag = crate::app::audition::sound_named(app.shown_tags(), SND).unwrap();
    let state = |app: &App| {
        let of = |id: u64| {
            let mix = mix(app, id);
            (mix.project().target.as_ref().map(|t| t.permutation), mix.path.clone(), is_saved(app, id))
        };
        let heard = [0, 1, 2].map(|n| app.sound_replacement(tag, 0, n).map(|wave| wave.frames()));
        ([first, second, third].map(of), heard)
    };
    let (before, was) = (package_files(&app), state(&app));
    assert_eq!(was.1, [Some(500), Some(300), Some(400)]);

    app.show_mix(second);
    app.mix_take_out(second).unwrap();
    assert_eq!(mix(&app, second).steps().collect::<Vec<_>>(), ["Goes into", "Take out take 2"]);
    assert_eq!(app.edit_menu_text(true), "Undo Take out take 2");
    let (after, is) = (package_files(&app), state(&app));
    assert_eq!((is.0.clone().map(|m| m.0), is.1), ([Some(0), None, Some(1)], [Some(500), Some(400), None]));

    // Another tab goes on, and keeps what it has done since.
    edit(&mut app, third, QUIET);
    for _ in 0..2 {
        app.dispatch(Action::Undo);
        assert_eq!(differ(&package_files(&app), &before), [""; 0], "undone");
        assert_eq!(app.edit_menu_text(false), "Redo Take out take 2");
        assert_eq!((state(&app).0[1].clone(), state(&app).1), (was.0[1].clone(), was.1));
        assert_eq!(mix(&app, third).project().target.as_ref().unwrap().permutation, 2);
        app.dispatch(Action::Redo);
        assert_eq!(differ(&package_files(&app), &after), [""; 0], "done again");
    }
    let mix = app.mixes.get_mut(third).unwrap();
    assert_eq!(mix.undo_redo(true).as_deref(), Some("Volume"));
    assert_eq!(state(&app), is);
    app.mix_undo_redo(second, true).unwrap();
    assert_eq!(state(&app), was);
    assert_eq!(app.mix_takes(third).count, 3);
    let last = app.change_list("scratch").unwrap().pop().unwrap();
    assert_eq!(last.name, "Take out take 2 of blaster, undone");

    // They are saved over as before.
    edit(&mut app, second, QUIET);
    app.mix_save(second, None).unwrap();
    assert_eq!(app.mix_takes(second).count, 3);
}

#[test]
fn a_take_is_not_put_back_over_what_was_saved_since() {
    let t = Temp::new("take-out-since");
    let mut app = app_with(&t);
    let to = |permutation: usize| Target { permutation, ..Target::new(&own(r"sounds\knock")) };
    let [_, second, third] = [0, 1, 2].map(|n| {
        let (id, saved) = save_into(&mut app, &t, to(n), None);
        saved.unwrap();
        id
    });
    app.mix_take_out(second).unwrap();
    edit(&mut app, third, QUIET);
    app.mix_save(third, None).unwrap();
    let held = package_files(&app);
    let why = app.mix_undo_redo(second, true).unwrap_err();
    assert!(why.contains("Take out take 2 can't be undone"), "{why}");
    assert_eq!(differ(&package_files(&app), &held), [""; 0]);
    assert_eq!((mix(&app, second).project().target.as_ref(), mix(&app, third).project().target.as_ref()), (None, Some(&to(1))));
    assert_eq!(mix(&app, second).step_names(true).next(), Some("Take out take 2"), "it is the next step still");
}

#[test]
fn undo_puts_a_track_and_an_alternate_back_and_redo_takes_them_out_again() {
    let t = Temp::new("track-out-undo");
    let mut app = app_with(&t);
    let into = |looping: Looping| Target { looping: Some(looping), ..Target::new(&own(r"sounds\hum")) };
    let parts = [Looping::track(0, false), Looping::track(1, false), Looping::track(1, true), Looping::track(2, false), Looping::track(2, true)];
    let all = parts.map(|part| {
        let (id, saved) = save_into(&mut app, &t, into(part), WHOLE);
        saved.unwrap();
        id
    });
    let goes = |app: &App| all.map(|id| (mix(app, id).project().target.as_ref().and_then(|t| t.looping), mix(app, id).path.clone()));
    let (second, last) = (all[1], all[4]);
    let (before, was) = (package_files(&app), goes(&app));

    // One after the other: the track, then the alternate of what moved up.
    app.mix_loop_out(second).unwrap();
    let (less, is) = (package_files(&app), goes(&app));
    assert_eq!(is.clone().map(|g| g.0), [Some(parts[0]), None, None, Some(parts[1]), Some(parts[2])]);
    app.mix_loop_out(last).unwrap();
    assert_eq!(mix(&app, last).step_names(true).next(), Some("Take out the alternate"));
    let (least, end) = (package_files(&app), goes(&app));

    // The track was taken out before the alternate, whose file has its row.
    assert!(app.mix_undo_redo(second, true).is_err());
    assert_eq!(app.mix_undo_redo(last, true).unwrap().as_deref(), Some("Take out the alternate"));
    assert_eq!((differ(&package_files(&app), &less), goes(&app)), (vec![], is.clone()));
    assert_eq!(app.mix_undo_redo(second, true).unwrap().as_deref(), Some("Take out track 2"));
    assert_eq!((differ(&package_files(&app), &before), goes(&app)), (vec![], was));
    assert_eq!(loop_file(&app, r"sounds\hum").rows("tracks"), 3);

    app.mix_undo_redo(second, false).unwrap();
    assert_eq!((differ(&package_files(&app), &less), goes(&app)), (vec![], is));
    app.mix_undo_redo(last, false).unwrap();
    assert_eq!((differ(&package_files(&app), &least), goes(&app)), (vec![], end));
}

#[test]
fn undo_puts_what_was_taken_out_of_the_levels_looping_sound_back_in_its_patches() {
    let t = Temp::new("level-loop-undo");
    let mut app = app_on(&t, crate::api::lsnd::tests::music_map());
    let into = |looping: Looping| Target { looping: Some(looping), ..Target::new(r"sound\music\test_loop") };
    // The lines of a patch are in no order that matters.
    let told = |app: &App| {
        let all = app.patches_read("scratch").unwrap();
        let of = |p: ::workspace::patches::Patch| {
            let set: BTreeMap<String, String> = p.set.iter().map(|l| (l.path.clone(), format!("{:?}", l.value))).collect();
            (p.id.clone(), p.block.iter().map(|b| b.path.clone()).collect::<Vec<_>>(), set)
        };
        all.into_iter().map(of).collect::<Vec<_>>()
    };
    let [alternate, track, detail] = [(Looping::track(0, true), WHOLE), (Looping::track(1, false), WHOLE), (Looping::detail(0), None)].map(|(part, marked)| {
        let (id, saved) = save_into(&mut app, &t, into(part), marked);
        saved.unwrap();
        id
    });
    for (id, name) in [(alternate, "Take out the alternate"), (track, "Take out track 2"), (detail, "Take out now and then 1")] {
        let was = (told(&app), mix(&app, id).project().target.clone());
        app.mix_loop_out(id).unwrap();
        let is = told(&app);
        assert_ne!(is, was.0, "{name}");
        assert_eq!(app.mix_undo_redo(id, true).unwrap().as_deref(), Some(name));
        assert_eq!((told(&app), mix(&app, id).project().target.clone()), was, "{name}");
        app.mix_undo_redo(id, false).unwrap();
        assert_eq!((told(&app), mix(&app, id).project().target.as_ref()), (is, None), "{name}");
        app.mix_undo_redo(id, true).unwrap();
        assert_eq!(told(&app), was.0, "{name}");
    }
    let package = crate::app::package_doc::loaded(&app.data_root(), "scratch").unwrap();
    assert!(::workspace::check_package(&package).is_empty());
}

#[test]
fn a_document_reads_nothing_outside_its_folder() {
    let t = Temp::new("outside");
    let mut app = app_with(&t);
    let path = file(&t, "a.wav", 1000, 100);
    let id = open(&mut app, &path);
    let text = mix(&app, id).project().to_yaml();
    let key = mix(&app, id).project().sources.keys().next().unwrap().clone();
    let bad = t.0.join("bad.mix.yaml");
    std::fs::write(&bad, text.replace(&format!("{key}.wav"), "../a.wav")).unwrap();
    assert!(app.mix_open(&bad).unwrap_err().contains("beside it"));
    assert_eq!(app.mixes.all().len(), 1);
}

#[test]
fn game_sound_defaults_come_from_the_open_levels_sound_header() {
    let t = Temp::new("kind-default");
    let mut base = sound_map();
    base[META_FILE + 0x1100 + 2] = 4;
    let mut app = app_on(&t, base);
    let id = open(&mut app, &file(&t, "fire.wav", 4000, 600));
    let defaults = app.mix_kind_defaults(sound_edit::SoundKind::Gun, None).unwrap();
    assert_eq!(defaults.reference, SND);
    assert_eq!(defaults.class, "weapon_fire");
    assert_eq!(defaults.format, Some(sound_edit::GameFormat { rate: 22_050, channels: 1 }));
    app.mix_use_kind(id, &defaults, None).unwrap();
    let target = mix(&app, id).project().target.as_ref().unwrap();
    assert_eq!(target.kind, Some(sound_edit::SoundKind::Gun));
    assert_eq!(target.class.as_deref(), Some("weapon_fire"));
    app.mix_undo_redo(id, true).unwrap();
    assert!(mix(&app, id).project().target.is_none());
}

#[test]
fn saving_label_takes_writes_consecutive_permutations() {
    let t = Temp::new("label-takes");
    let mut app = app_with(&t);
    let id = open(&mut app, &file(&t, "label takes.wav", 4000, 600));
    let labels = app.mixes.get_mut(id).unwrap().step("Labels", None, |project| {
        let a = project.add_label(0, 200, "First sound");
        let b = project.add_label(300, 600, "Second sound");
        Ok(vec![a, b])
    }).unwrap();
    app.mix_game_labels(id, labels.clone()).unwrap();
    let first = app.mix_save(id, None).unwrap();
    let wav = first.path.with_extension("").with_extension("wav");
    let settings = first.path.with_extension("").with_extension("sound.yaml");
    let sidecar = SoundDoc::from_yaml(&std::fs::read_to_string(settings).unwrap()).unwrap();
    assert_eq!(sidecar.permutations.len(), 1);
    assert_eq!(Wave::from_wav(&std::fs::read(&wav).unwrap()).unwrap().frames(), 200);
    let dir = crate::app::sound_replace::package_dir_in(&app.data_root(), &first.package).unwrap();
    let second = dir.join(&sidecar.permutations[0].file);
    assert_eq!(Wave::from_wav(&std::fs::read(second).unwrap()).unwrap().frames(), 300);
    let project = sound_edit::Project::from_yaml(&std::fs::read_to_string(first.path).unwrap()).unwrap();
    assert_eq!(project.target.unwrap().labels, labels);
}

#[test]
fn a_save_asked_for_while_the_tags_are_read_is_done_when_they_are() {
    let t = Temp::new("save-later");
    let mut app = app_with(&t);
    let path = file(&t, "tone.wav", 1000, 2205);
    let id = open(&mut app, &path);
    edit(&mut app, id, Edit::Target(Some(Target::new(r"sound\run\my_tone"))));
    app.hold_index_building();
    assert_eq!(app.mix_save_when_read(id, None, true), Ok(None));
    app.dispatch(Action::Mix(MixAction::Save(id)));
    app.poll_mix_saves();
    assert!(app.mix_is_saving(id) && app.mix_saved_later(id).is_none(), "it waits, and is not refused");
    assert!(mix(&app, id).is_changed());

    // Where no name of the game's can be, so it needs none of its tags.
    edit(&mut app, id, Edit::Target(Some(Target::new(r"sounds\run\my_tone"))));
    app.invalidate_index();
    app.poll_mix_saves();
    let saved = app.mix_saved_later(id).unwrap().unwrap();
    assert_eq!(saved.tag, own(r"sounds\run\my_tone"));
    assert!(saved.path.is_file() && !mix(&app, id).is_changed() && !app.mix_is_saving(id));

    // With nothing read and nothing being read, it says what to do.
    edit(&mut app, id, Edit::Target(Some(Target::new(r"sound\run\my_tone"))));
    let why = app.mix_save_when_read(id, None, false).unwrap_err();
    assert!(why.contains("Read them on Home") && why.contains(r"sounds\run\my_tone"), "{why}");
}
