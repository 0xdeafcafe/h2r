//! The Live pane: what the open playlists would change for everyone, what
//! keeps them here, and serving them, or the ones before, on Live.

use crate::app::Action;
use crate::app::playlist_live::PlaylistLiveAction;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let read = cx.app.playlist_live.read();
    let changes = cx.app.playlist_changes().to_vec();
    let errors = cx.app.hoppers.errors();
    let kept = cx.app.playlists_kept();
    let mut to = None;
    scroll(ui, "##playlist-live", cx.room, || {
        // A line at the pane's inset, with room under it.
        let line = |body: &mut dyn FnMut(f32)| {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            body(ui.content_region_avail()[0] - space::EDGE);
            end_at(ui, [x, ui.cursor_screen_pos()[1].max(y + space::ICON) + space::ICON]);
        };
        if let Some(last) = &cx.app.playlist_live.last {
            let (level, words) = match last {
                Ok(words) => (Level::Done, words),
                Err(why) => (Level::Error, why),
            };
            line(&mut |w| feedback::explain(ui, level, words, w));
        }
        for why in &errors {
            line(&mut |w| feedback::explain(ui, Level::Warning, why, w));
        }

        let words = match (read, changes.len()) {
            (false, _) => "Compare them with what Live serves to see what these would change. That changes nothing.".to_owned(),
            (_, 0) => "Live serves these playlists.".to_owned(),
            (_, 1) => "1 playlist would change for everyone:".to_owned(),
            (_, n) => format!("{n} playlists would change for everyone:"),
        };
        words_in(ui, &words);
        for change in &changes {
            let id = format!("playlist-change-{}", change.playlist);
            if Row::new(&id, &change.title).list().icon(Icon::Playlist).does("Shows the playlist").show(ui).clicked {
                cx.app.hopper_selected = change.playlist;
            }
            for words in &change.words {
                words_in(ui, words);
            }
        }

        let busy = cx.app.live_account.busy().then_some("Live is busy with the last request");
        let compare = Button::new("playlist-compare", if read { "Compare again" } else { "Compare" }, "Reads what Live serves. It changes nothing");
        let compare = compare.icon(Icon::Refresh).tone(if read { Tone::Plain } else { Tone::Primary }).off(busy);
        line(&mut |_| {
            if compare.show(ui) {
                to = Some(PlaylistLiveAction::Compare);
            }
        });
        let off = busy
            .or((!read).then_some("Compare them with what Live serves first"))
            .or((!errors.is_empty()).then_some("Put right what the game would not take first"))
            .or(changes.is_empty().then_some("Live serves these already"));
        let publish = Button::new("playlist-publish", "Publish", "Players get these the next time they sign in. The ones before are kept, to put back");
        let publish = publish.icon(Icon::Upload).tone(if read { Tone::Primary } else { Tone::Plain }).off(off);
        line(&mut |_| {
            if publish.show(ui) {
                to = Some(PlaylistLiveAction::Publish);
            }
        });
        let off = busy.or((!kept).then_some("Nothing was published from this Mac yet"));
        let back = Button::new("playlist-put-back", "Put the last ones back", "Serves the playlists the last Publish here replaced");
        let back = back.icon(Icon::Undo).off(off);
        line(&mut |_| {
            if back.show(ui) {
                to = Some(PlaylistLiveAction::PutBack);
            }
        });
        end_at(ui, [ui.cursor_screen_pos()[0], ui.cursor_screen_pos()[1] + size::ROW]);
    });
    if let Some(action) = to {
        cx.actions.push(Action::PlaylistLive(action));
    }
}
