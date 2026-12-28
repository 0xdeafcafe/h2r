use std::time::{Duration, SystemTime};

use serde::Deserialize;

use crate::{
    App,
    app::device_hub::stand_in,
    devices::{
        Beside, Board, Holds, Item, Kind, Level, Line, Met, Need, Reach, Sample, Sort, Stage, View,
    },
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Devices {
    /// No machine: ick as it is in a build that reaches no devices.
    None,
    /// It looked and found nothing.
    Empty,
    /// The Apple TV was found and no link was made with it.
    Unlinked,
    /// The phone has not agreed to this computer.
    Untrusted,
    /// The run to the Apple TV stopped, for it was locked.
    Failed,
    List,
    Setup,
    Debug,
    Installing,
}

const TV: &str = "tv";

pub(super) fn board(pose: Devices) -> Board {
    if matches!(pose, Devices::None) {
        return Board::default();
    }
    if matches!(pose, Devices::Empty) {
        return Board { looked: true, ..Board::default() };
    }
    let mut board = stand_in::board();
    board
        .devices
        .retain(|d| matches!(d.id.as_str(), TV | "phone" | "quest" | "xbox"));
    for device in &mut board.devices {
        let name = match device.id.as_str() {
            TV => {
                if let Holds::Game { at, .. } = &mut device.holds {
                    *at = SystemTime::now().checked_sub(Duration::from_secs(2 * 86_400));
                }
                "Living room"
            }
            "phone" => {
                device.model = "iPhone 16 Pro".into();
                "My phone"
            }
            "quest" => "Headset",
            _ => {
                device.reach = Reach::Asleep;
                device.model = "Xbox Series X".into();
                "Den Xbox"
            }
        };
        device.name = format!("{name} (stand-in)");
    }
    board.timings.insert(
        TV.into(),
        Stage::ALL
            .into_iter()
            .zip([2.0, 48.0, 31.0, 8.0, 3.0, 2.0])
            .collect(),
    );
    if let Some((_, store)) = board.stores.iter_mut().find(|(device, _)| device == TV) {
        store.items = [
            (Sort::Map, "Coagulation", 180, Beside::Behind),
            (Sort::Map, "Ascension", 78, Beside::Same),
            (Sort::Map, "Beaver Creek", 62, Beside::Same),
            (Sort::Map, "Lockout", 81, Beside::Same),
            (Sort::Map, "Midship", 73, Beside::Same),
            (Sort::Map, "Zanzibar", 130, Beside::Same),
            (Sort::Package, "Canyon night", 14, Beside::Behind),
            (Sort::Package, "Winter light", 24, Beside::Same),
            (Sort::Save, "Slayer settings", 2, Beside::Same),
            (Sort::Save, "Delta Halo", 16, Beside::There),
            (Sort::Save, "Profile", 14, Beside::Same),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (sort, name, mb, beside))| Item {
            id: format!("tour-stand-in-{i}"),
            sort,
            name: name.into(),
            bytes: mb * 1_048_576,
            at: None,
            beside,
            moves: false,
            off: None,
        })
        .collect();
    }
    match pose {
        Devices::List => board.live.push(stand_in::live(TV, stand_in::LIVE)),
        Devices::Setup => {
            let mut setup = stand_in::set_up(Kind::Phone);
            for (need, met) in &mut setup.needs {
                *met = match need {
                    Need::Connect => Met::Yes("My phone, USB".into()),
                    Need::Trust => Met::Yes("Trusted on the phone".into()),
                    Need::DeveloperMode => Met::Yes("On after restart".into()),
                    _ => met.clone(),
                };
            }
            board.set_up = Some(setup);
        }
        Devices::Debug => {
            let mut live = stand_in::live(
                TV,
                View::Live {
                    per_s: 14.6,
                    held: true,
                },
            );
            live.paused = true;
            for (i, (ms, mb)) in live
                .frame_ms
                .iter_mut()
                .zip(&mut live.memory_mb)
                .enumerate()
            {
                let share = i as f32 / 119.0;
                let rise = ((share - 0.72) / 0.28).max(0.0);
                *mb = 1_480.0 + 1_310.0 * rise;
                *ms += 34.0 * share.powi(5);
            }
            if let Some(last) = live.frame_ms.last_mut() {
                *last = 48.6;
            }
            live.samples = live
                .frame_ms
                .iter()
                .zip(&live.memory_mb)
                .enumerate()
                .map(|(i, (&ms, &mb))| Sample {
                    at_s: 127.0 + i as f32,
                    frame_ms: Some(ms),
                    memory_mb: Some(mb),
                })
                .collect();
            live.log.extend(
                [
                    (Level::Info, "memory", "2,540 MB in use"),
                    (Level::Warning, "renderer", "Waiting for room for a texture"),
                    (Level::Info, "memory", "2,735 MB in use"),
                    (Level::Warning, "renderer", "Frame took 48.6 ms"),
                    (Level::Info, "game", "Paused by ick"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (level, from, words))| Line {
                    at_s: 242.0 + i as f32,
                    level,
                    from: from.into(),
                    words: words.into(),
                }),
            );
            board.live.push(live);
        }
        Devices::Installing => board.runs.push(stand_in::run(TV)),
        Devices::Unlinked => {
            for device in board.devices.iter_mut().filter(|d| d.id == TV) {
                device.holds = Holds::Unknown;
            }
            board.unlinked.push(TV.into());
        }
        Devices::Untrusted => {
            for device in board.devices.iter_mut().filter(|d| d.id == "phone") {
                (device.reach, device.holds) = (Reach::Untrusted, Holds::Unknown);
            }
        }
        Devices::Failed => {
            let name = board.device(TV).map(|d| d.name.clone()).unwrap_or_default();
            board.runs.push(stand_in::failed(TV, &name));
        }
        Devices::None | Devices::Empty => {}
    }
    board
}

pub(super) fn apply(app: &mut App, pose: Devices) {
    if matches!(pose, Devices::None) {
        app.devices = Default::default();
    } else {
        use crate::app::device_hub::TourDevices;
        stand_in::give(app, board(pose));
        let setup = matches!(pose, Devices::Setup);
        app.devices.tour = Some(TourDevices {
            computer: "Work computer (stand-in)",
            ticked: if matches!(pose, Devices::List) { &["tour-stand-in-0", "tour-stand-in-6"] } else { &[] },
            setup_team: setup.then_some("M6T9KL2"),
            setup_log: if setup {
                &[
                    ("10:31:25", "USB · My phone connected."),
                    ("10:31:39", "Pairing · Trust confirmed on My phone."),
                    ("10:32:18", "Pairing · My phone reconnected with Developer Mode on."),
                    ("10:32:19", "Xcode · No signing team found."),
                ]
            } else {
                &[]
            },
        });
        app.devices.adds = matches!(pose, Devices::Setup);
        let phone = matches!(pose, Devices::Setup | Devices::Untrusted);
        app.devices.picked = (!matches!(pose, Devices::Empty)).then(|| if phone { "phone" } else { TV }.into());
        app.devices.performance = matches!(pose, Devices::Debug).then(|| TV.into());
    }
}

pub(super) fn buttons(app: &mut App, armed: bool) -> Result<(), agent_proto::RpcError> {
    use crate::app::controls::View;
    if armed {
        if app.controls.view != View::Buttons || app.controls.stock() {
            return Err(super::err(
                studio_proto::code::REFUSED,
                "Pick a button in a local set first",
            ));
        }
        app.controls_cancel();
        let pixels: Vec<_> = (0i32..24 * 24).flat_map(|i| {
            let (x, y) = (2 * (i % 24) - 23, 2 * (i / 24) - 23);
            if x * x + y * y > 22 * 22 {
                [0, 0, 0, 0]
            } else if (x.abs() - y.abs()).abs() < 4 && x.abs().max(y.abs()) <= 12 {
                [139, 218, 255, 255]
            } else {
                [25, 39, 63, 255]
            }
        }).collect();
        let png = bitmap_edit::encode_png(24, 24, &pixels).map_err(super::failed)?;
        app.controls_import(&png).map_err(super::failed)?;
        app.controls.tour_listen = true;
        app.controls.listening = true;
    } else if app.controls.tour_listen {
        app.controls_cancel();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_fixture_arms_an_editable_set_without_controller_input() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().join("data"));
        app.controls_open(crate::app::controls::View::Buttons).unwrap();
        app.controls_new("Xbox (stand-in)").unwrap();
        app.controls.unit = 2;
        buttons(&mut app, true).unwrap();
        assert!(app.controls.listening && app.controls.tour_listen);
        assert!(app.controls.button_set().pictures[2].is_some());
        app.controls_poll();
        assert!(app.controls.listening);
        buttons(&mut app, false).unwrap();
        assert!(!app.controls.listening);
    }

    #[test]
    fn setup_supplies_a_display_only_computer_draft_and_log() {
        let mut app = App::new();
        apply(&mut app, Devices::Setup);
        let fixture = app.devices.tour.as_ref().unwrap();
        assert_eq!(fixture.computer, "Work computer (stand-in)");
        assert_eq!(fixture.setup_team.unwrap().len(), 7);
        assert_eq!(fixture.setup_log.len(), 4);
        assert_eq!(app.devices.picked.as_deref(), Some("phone"));
        assert!(app.devices.sends(Kind::Phone).team.is_empty());
        apply(&mut app, Devices::None);
        assert!(app.devices.tour.is_none());
    }

    #[test]
    fn device_states_feed_the_board() {
        let list = board(Devices::List);
        assert_eq!(list.devices.len(), 4);
        assert!(list.devices.iter().all(|d| d.name.contains("stand-in")));
        assert!(list.live(TV).is_some());
        assert_eq!(list.store(TV).unwrap().items.len(), 11);
        assert_eq!(list.timings[TV].len(), 6);

        let setup = board(Devices::Setup).set_up.unwrap();
        assert_eq!(setup.next(), Some(Need::Signing));
        assert!(setup.device.is_none(), "setup is still in progress");

        let debug = board(Devices::Debug);
        let live = debug.live(TV).unwrap();
        assert!(live.paused);
        assert_eq!(live.memory_mb.last(), Some(&2_790.0));
        assert_eq!(debug.crashes(TV).len(), 2);
    }
}
