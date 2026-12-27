//! The open playlists against a fake Live that serves the built-in ones:
//! what is said to change, what is refused, and the way back.

use std::sync::Arc;

use hopper_edit::players::Players;
use live_proto::hopper::defaults;

use super::*;
use crate::app::live_account::PLAYLISTS_MOVED;
use crate::app::live_account::tests::{Fake, serving};
use crate::app::{Action, PlaylistEdit};
use crate::play::testing::Temp;

fn app(t: &Temp) -> (App, Arc<Fake>) {
    let (live, fake) = serving();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.live_account = live;
    (app, fake)
}

fn live(app: &mut App, action: PlaylistLiveAction) -> Result<String, String> {
    app.dispatch(Action::PlaylistLive(action));
    app.playlist_live.last.clone().expect("it says how it went")
}

fn edit(app: &mut App, edit: PlaylistEdit) {
    app.dispatch(Action::EditPlaylist(edit));
    assert!(!app.status().unwrap().is_error(), "{:?}", app.status());
}

#[test]
fn a_change_is_said_before_it_is_served_and_can_be_put_back() {
    let t = Temp::new("playlist-live");
    let (mut app, fake) = app(&t);
    let first = fake.playlists.lock().unwrap().clone();
    live(&mut app, PlaylistLiveAction::Open).unwrap();
    assert!(!app.hoppers.is_dirty() && app.playlist_changes().is_empty());
    assert!(live(&mut app, PlaylistLiveAction::Publish).unwrap_err().contains("already"));
    assert!(live(&mut app, PlaylistLiveAction::PutBack).unwrap_err().contains("nothing to put back"));

    // Rumble Pit: one level more, one weight, and another size.
    edit(&mut app, PlaylistEdit::Add { playlist: 0, map: Some(defaults::MIDSHIP) });
    edit(&mut app, PlaylistEdit::Weight { playlist: 0, entry: 0, weight: 77 });
    edit(&mut app, PlaylistEdit::Players { playlist: 0, players: Players::Alone { fewest: 3, most: 6 } });
    let said = app.playlist_changes().to_vec();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!((said[0].playlist, said[0].title.as_str()), (0, "Rumble Pit"));
    let has = |start: &str, end: &str| said[0].words.iter().any(|w| w.starts_with(start) && w.contains(end));
    assert!(has("3 to 6 players, was ", ""), "{said:?}");
    assert!(has("Adds ", " on Midship"), "{said:?}");
    assert!(has("", ": weight 77, was "), "{said:?}");
    assert_eq!(*fake.playlists.lock().unwrap(), first, "nothing went yet");

    let words = live(&mut app, PlaylistLiveAction::Publish).unwrap();
    assert!(words.starts_with("Published: 1 playlist changed"), "{words}");
    let served = fake.playlists.lock().unwrap().clone();
    assert_ne!(served.bytes, first.bytes);
    assert!(app.playlist_changes().is_empty() && app.playlists_kept());

    // Put back works with nothing open here, as after a restart.
    let mut again = App::new();
    again.set_data_root(t.0.join("data"));
    std::mem::swap(&mut again.live_account, &mut app.live_account);
    live(&mut again, PlaylistLiveAction::PutBack).unwrap();
    assert_eq!(*fake.playlists.lock().unwrap(), first);
    // And back the other way: what it replaced is kept in its turn.
    live(&mut again, PlaylistLiveAction::PutBack).unwrap();
    assert_eq!(*fake.playlists.lock().unwrap(), served);
}

#[test]
fn playlists_that_changed_on_live_meanwhile_are_not_written_over() {
    let t = Temp::new("playlist-live-moved");
    let (mut app, fake) = app(&t);
    app.dispatch(Action::NewDefaultHopper);
    assert!(live(&mut app, PlaylistLiveAction::Publish).unwrap_err().starts_with("Compare with Live first"));
    live(&mut app, PlaylistLiveAction::Compare).unwrap();
    edit(&mut app, PlaylistEdit::Clear { playlist: 1 });
    assert_eq!(app.playlist_changes()[0].words, ["Taken off"]);

    // Someone else publishes.
    let mut other = hopper_edit::HopperSession::new();
    other.new_default_set();
    other.edit(|hs| hs[2].title = "Theirs".into());
    let (bytes, table) = other.to_serve().unwrap();
    let theirs = Served { bytes, table };
    *fake.playlists.lock().unwrap() = theirs.clone();
    assert_eq!(live(&mut app, PlaylistLiveAction::Publish).unwrap_err(), PLAYLISTS_MOVED);
    assert_eq!(*fake.playlists.lock().unwrap(), theirs);
    // Read again, it says what of theirs this would undo.
    live(&mut app, PlaylistLiveAction::Compare).unwrap();
    assert_eq!(app.playlist_changes().len(), 2);
    assert!(app.playlist_changes()[1].words[0].ends_with("was Theirs"));
}

#[test]
fn what_the_game_would_not_take_never_goes() {
    let t = Temp::new("playlist-live-errors");
    let (mut app, fake) = app(&t);
    let first = fake.playlists.lock().unwrap().clone();
    live(&mut app, PlaylistLiveAction::Open).unwrap();
    edit(&mut app, PlaylistEdit::Title { playlist: 0, text: String::new() });
    let why = live(&mut app, PlaylistLiveAction::Publish).unwrap_err();
    assert!(why.contains("needs a title"), "{why}");
    assert_eq!(*fake.playlists.lock().unwrap(), first);

    // Nobody but an admin, whatever was read before.
    app.live_sign_out();
    assert!(live(&mut app, PlaylistLiveAction::Compare).is_err());
}
