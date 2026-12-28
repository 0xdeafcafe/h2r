use serde_json::json;

use crate::{
    App,
    assistant::{
        Assistant,
        connect::Links,
        conversation::{Changed, Choice, Comparison, Conversation, Entry, Row, Way, Went},
        wire::{Ask, Message, Question, Wants},
    },
};

pub(super) fn conversation(app: &App) -> Result<(Assistant, tempfile::TempDir), String> {
    let dir = app.data_root();
    std::fs::create_dir_all(&dir).map_err(|why| why.to_string())?;
    let files = tempfile::Builder::new()
        .prefix("tour-stand-in-chat-")
        .tempdir_in(dir)
        .map_err(|why| why.to_string())?;
    let comparison = comparison(files.path())?;
    let you = |text| Entry::You {
        message: Message::text(text),
        turn: None,
    };
    let said = |id: &str, text: &str| Entry::Said {
        id: id.into(),
        text: text.into(),
    };
    let used = |id: &str, tool: &str, went, text: &str, changed| Entry::Used {
        id: id.into(),
        tool: tool.into(),
        with: json!({"level":"coagulation","area":"red base","stand_in":true}),
        went,
        text: text.into(),
        pictures: Vec::new(),
        changed,
        yours: None,
    };
    let chat = Conversation {
        id: "tour-stand-in-chat".into(),
        title: "Cover at red base (stand-in)".into(),
        choice: Choice::new(Way::Codex, crate::app::rush_session::Harness::Codex),
        about: app.assistant_about(),
        entries: vec![
            you(
                "Move the red flag up onto the roof. Leave the two ramps clear so both teams can get to it.",
            ),
            said(
                "roof",
                "I tried the roof beside the lift. Anyone coming up the west ramp could grab the flag without crossing the room.",
            ),
            you("Take that back. Both routes should go through the flag room."),
            used(
                "flag",
                "studio.scenario.set",
                Went::Refused,
                "Flag move refused",
                Some(Changed {
                    subject: "Flag move".into(),
                    undone: true,
                    ..Changed::default()
                }),
            ),
            said("ground", "The flag is back on the ground floor."),
            you("Give players some cover on the way in from the gulch, well clear of the doorway."),
            used(
                "routes",
                "studio.scenario.list",
                Went::Well,
                "Checked both routes to the flag",
                None,
            ),
            said(
                "cover",
                "Three rocks break up the sightline from the ridge. There’s still room for a Warthog between them and the base.",
            ),
            used(
                "rocks",
                "studio.scenario.add",
                Went::Well,
                "3 rocks added",
                Some(Changed {
                    subject: "Red base".into(),
                    comparison: Some(comparison),
                    rows: ["Approach rock", "Ridge rock", "Doorway rock"]
                        .map(|path| Row {
                            path: path.into(),
                            was: "Empty".into(),
                            now: "Rock".into(),
                            refused: None,
                        })
                        .into(),
                    ..Changed::default()
                }),
            ),
        ],
        ..Conversation::default()
    };
    let question = Ask {
        id: "tour-stand-in-question".into(),
        wants: Wants::Answers(vec![Question {
            id: "route".into(),
            head: "Which route should stay clear?".into(),
            text: "Choose the route to leave open for vehicles.".into(),
            choices: vec![
                ("West ramp".into(), "Keep the west ramp clear".into()),
                ("East ramp".into(), "Keep the east ramp clear".into()),
            ],
            ..Question::default()
        }]),
    };
    let mut assistant = Assistant::default();
    assistant.links = Links::signed_in_stand_in();
    assistant.show_tour_question(chat, question);
    Ok((assistant, files))
}

fn comparison(dir: &std::path::Path) -> Result<Comparison, String> {
    let [width, height] = [640, 360];
    let paths = ["red-base-before.png", "red-base-after.png"].map(|name| dir.join(name));
    for (i, path) in paths.iter().enumerate() {
        let rgba = super::captures::scene_rgba(width, height, i as f32);
        let png = bitmap_edit::encode_png(width, height, &rgba).map_err(|why| why.to_string())?;
        std::fs::write(path, png).map_err(|why| why.to_string())?;
    }
    Ok(Comparison {
        paths,
        size: [width, height],
        camera: json!({"stand_in":true}),
    })
}

#[cfg(test)]
#[test]
fn the_change_comparison_has_two_local_frames() {
    let files = tempfile::tempdir().unwrap();
    let pair = comparison(files.path()).unwrap();
    assert_eq!(pair.size, [640, 360]);
    assert!(pair.paths.iter().all(|path| path.starts_with(files.path())));
    assert_ne!(
        std::fs::read(&pair.paths[0]).unwrap(),
        std::fs::read(&pair.paths[1]).unwrap()
    );
}
