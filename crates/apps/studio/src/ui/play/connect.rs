//! The connection menu: the game ick is connected to, and those it can
//! connect to. It opens at the button that asked for it. A key or the agent
//! API has no button, and opens the status bar's menu, which holds the same
//! and the session's own controls
//! (docs/apps/studio/design-interaction.md, "Popups").

use std::path::Path;

use agent_proto::Endpoint;
use agent_proto::discover::Found;
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::{LinkState, LinkView, pair::Request};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::Rect;

const MENU: &str = "##connection-menu";

/// Where the menu opens.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Connection {
    /// Asked for: opened when the status bar is next drawn.
    asked: Option<Rect>,
    /// Where the page has the part that opens it, for the key that presses it.
    place: Option<Rect>,
}

/// A game that can be connected to.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    id: String,
    words: String,
    does: String,
    endpoint: Endpoint,
}

/// A game on a device, as the board has it: its relay's socket, the device's
/// name and what it plays.
struct There<'a> {
    socket: &'a Path,
    name: &'a str,
    plays: &'a str,
}

/// The games on this computer and those on devices, without the one that is
/// connected. A relay's socket lies with the sockets of this computer's
/// games, so it is told apart by the board, or by its name while another ick
/// holds the device.
fn offers(found: &[&Found], there: &[There<'_>], connected: Option<&Endpoint>) -> [Vec<Offer>; 2] {
    let of_relay = |game: &Found| game.path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("device-"));
    let mut here = Vec::new();
    let mut devices: Vec<Offer> = there
        .iter()
        .map(|game| Offer {
            id: format!("connect-{}", game.socket.display()),
            words: if game.plays.is_empty() { game.name.to_owned() } else { format!("{} · {}", game.name, game.plays) },
            does: format!("Connects to the game on {}", game.name),
            endpoint: Endpoint::Unix(game.socket.to_owned()),
        })
        .collect();
    for game in found {
        if there.iter().any(|t| t.socket == game.path) {
            continue;
        }
        let relay = of_relay(game);
        let offer = Offer {
            id: format!("connect-{}", game.path.display()),
            words: if relay { format!("{} · on a device", game.map().unwrap_or("No map yet")) } else { super::lab::named(game) },
            does: game.path.to_string_lossy().into_owned(),
            endpoint: game.endpoint(),
        };
        if relay { devices.push(offer) } else { here.push(offer) }
    }
    [here, devices].map(|games| games.into_iter().filter(|game| Some(&game.endpoint) != connected).collect())
}

impl super::PlayUi {
    /// Opens the connection menu at `at`; with nowhere to open it, the status
    /// bar's menu.
    pub(in crate::ui) fn open_connection(&mut self, at: Option<Rect>) {
        match at {
            Some(rect) => self.connection.asked = Some(rect),
            None => self.open_link_menu = true,
        }
    }

    /// The part of the page that opens it lies here.
    pub(in crate::ui) fn connection_from(&mut self, place: Rect) {
        self.connection.place = Some(place);
    }

    /// The key of the part named by [`Self::connection_from`].
    pub(in crate::ui) fn connection_place(&self) -> Option<Rect> {
        self.connection.place
    }

    pub(super) fn connection_menu(&mut self, ui: &Ui, app: &App, view: &LinkView) {
        if let Some(rect) = self.connection.asked.take() {
            self.play.finder.look_again();
            menu::open_at(ui, MENU, Some(rect));
        }
        let Some(_menu) = menu::popup(ui, MENU) else { return };
        let board = &app.devices.board;
        let named = |id: &str| board.devices.iter().find(|d| d.id == id).map_or("A device", |d| d.name.as_str());
        let there: Vec<There<'_>> = board
            .live
            .iter()
            .filter_map(|live| Some(There { socket: live.socket.as_deref()?, name: named(&live.device), plays: &live.plays }))
            .collect();
        let endpoint = self.play.endpoint().cloned();
        let connected = endpoint.as_ref().filter(|_| view.paired);

        match &view.state {
            _ if view.paired => {
                let on = match connected {
                    Some(Endpoint::Lab { host, .. }) => host.clone(),
                    Some(Endpoint::Unix(path)) => there
                        .iter()
                        .find(|game| game.socket == path)
                        .map_or_else(|| host_shell::words::this_computer().to_owned(), |game| game.name.to_owned()),
                    Some(other) => other.to_string(),
                    None => String::new(),
                };
                let what = self.play.map().unwrap_or("a game");
                menu::group(ui, &format!("Connected to {what} on {on}"));
                if MenuRow::new("connection-disconnect", "Disconnect").icon(Icon::Close).does("Lets go of the game. It keeps running").show(ui) {
                    self.play.request(Request::Unpair);
                }
                menu::rule(ui);
            }
            LinkState::Connecting | LinkState::Reconnecting { .. } | LinkState::Waiting { .. } => {
                if MenuRow::new("connection-cancel", "Stop connecting").icon(Icon::Close).does("Stops looking for the game").show(ui) {
                    self.play.request(Request::Unpair);
                }
                menu::rule(ui);
            }
            _ => {}
        }

        let off = if view.paired {
            Some("Disconnect from this game first")
        } else {
            (!super::lab::can_pair(view)).then_some("Another game session is in use")
        };
        let finder = &self.play.finder;
        let [here, devices] = offers(&finder.running(), &there, connected);
        let none = if !finder.scanned {
            "Looking for games"
        } else if finder.games.len() > finder.running().len() {
            "A game has not answered yet. Loading can take a moment"
        } else {
            "Press Play, or start the game yourself, and it is listed here"
        };
        let mut chosen = None;
        menu::group(ui, &format!("Games on {}", host_shell::words::this_computer()));
        for game in &here {
            if MenuRow::new(&game.id, &game.words).icon(Icon::Play).does(&game.does).off(off).show(ui) {
                chosen = Some(game.endpoint.clone());
            }
        }
        if here.is_empty() {
            MenuRow::new("connection-none", if connected.is_some() { "No other game" } else { "No game is running" }).off(Some(none)).show(ui);
        }
        if !devices.is_empty() {
            menu::group(ui, "Games on your devices");
            for game in &devices {
                if MenuRow::new(&game.id, &game.words).icon(Icon::Device).does(&game.does).off(off).show(ui) {
                    chosen = Some(game.endpoint.clone());
                }
            }
        }
        menu::rule(ui);
        if MenuRow::new("connection-lab", "Pair over lab…").icon(Icon::Device).does("Connects to a game on another computer").off(off).show(ui) {
            self.lab.ask();
        }
        if MenuRow::new("connection-rescan", "Look again").icon(Icon::Refresh).stays().does("Looks for running games now").show(ui) {
            self.play.finder.look_again();
        }
        if let Some(endpoint) = chosen {
            self.play.request(Request::Pair(endpoint));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(path: &str) -> Found {
        Found { path: path.into(), pid: None, status: None, note: None }
    }

    #[test]
    fn a_devices_game_is_named_by_its_device_and_the_connected_one_is_left_out() {
        let (local, tv, other) = (found("/agents/42.sock"), found("/agents/device-00aa.sock"), found("/agents/device-11bb.sock"));
        let there = [There { socket: &tv.path, name: "Living Room", plays: "Coagulation" }];
        let [here, devices] = offers(&[&local, &tv, &other], &there, None);
        assert_eq!(here.iter().map(|o| o.endpoint.clone()).collect::<Vec<_>>(), [local.endpoint()]);
        assert_eq!(devices[0].words, "Living Room · Coagulation");
        assert_eq!(devices[1].endpoint, other.endpoint(), "one another ick holds is on a device too");
        assert_eq!(devices.len(), 2, "each is listed once");

        let [here, devices] = offers(&[&local, &tv], &there, Some(&tv.endpoint()));
        assert_eq!((here.len(), devices.len()), (1, 0));
    }
}
