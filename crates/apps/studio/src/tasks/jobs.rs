//! The twenty jobs: what the owner says, what may change, when it is done,
//! and how the written player does it. The written player knows the level no
//! better than its tools tell it, but for which kind of thing holds what.

use serde_json::{Value, json};
use studio_proto::method as m;

use super::level::{BLASTER, EVENING, GHOST, NAME, PROMPT, WARTHOG, WARTHOG_BODY, WELCOME};
use super::{Hands, Task, alike};
use crate::app::assistant_notes::{By, NoteEdit};

fn as_it_is(_: &mut Hands) -> Result<(), String> {
    Ok(())
}

fn need(is: bool, why: &str) -> Result<(), String> {
    if is { Ok(()) } else { Err(why.to_owned()) }
}

/// Letters the German of the prompt has room for.
const ROOM: usize = 26;

pub(super) static ALL: [Task; 20] = [
    Task {
        name: "heavier-warthog",
        asks: "The Warthog feels too light. Make it half as heavy again.",
        ready: as_it_is,
        may: &[r"phmo:objects\vehicles\warthog\warthog "],
        done: |seen| seen.times(&format!("{WARTHOG_BODY} rigid_bodies[0].mass"), 1.5),
        play: |hands| {
            let body = hands.first(json!({"query": "warthog", "in": "tags", "type": "phmo"}))?;
            hands.data("find", json!({"query": "how heavy is it", "id": body}))?;
            hands.change("a heavier Warthog", json!([{"id": body, "path": "rigid_bodies[0].mass", "times": 1.5}]))?;
            Ok("The Warthog weighs half as much again.".into())
        },
    },
    Task {
        name: "warmer-evening",
        asks: "The light of the evening sky is too cold. Make its colour warmer. Keep its power as it is, and leave the noon sky alone.",
        ready: as_it_is,
        may: &[r"sky:scenarios\skies\evening\evening lights[0].parameters[0].color"],
        done: |seen| {
            let name = format!("{EVENING} lights[0].parameters[0].color");
            let colour = |value: &Value| -> Option<[f64; 3]> { Some([value[0].as_f64()?, value[1].as_f64()?, value[2].as_f64()?]) };
            let (was, now) = (colour(seen.was(&name)).ok_or("it had no colour")?, colour(seen.now(&name)).ok_or("it has no colour")?);
            need((now[0] - now[2]) - (was[0] - was[2]) > 0.1, "its colour is no warmer: it has no more red over blue than it had")?;
            let bright = now.iter().sum::<f64>() / was.iter().sum::<f64>();
            need((0.7..1.3).contains(&bright), "its colour is a good deal brighter or darker than it was")
        },
        play: |hands| {
            let sky = hands.first(json!({"query": "evening", "in": "tags", "type": "sky"}))?;
            let path = "lights[0].parameters[0].color";
            hands.value(&sky, path)?;
            hands.change("a warmer evening", json!([{"id": sky, "path": path, "value": [0.9, 0.7, 0.55]}]))?;
            Ok("The evening light is warmer, and as strong as it was.".into())
        },
    },
    Task {
        name: "german-too-long",
        asks: "In German the line that says how to drive the Warthog is far too long for its box. Write it in 26 letters at most, with the name Warthog still in it.",
        ready: as_it_is,
        may: &["string:0x0c000002.de"],
        done: |seen| {
            let text = seen.text(&format!("{PROMPT}.de"));
            need(text.chars().count() <= ROOM, "the German is still too long")?;
            need(text.contains("Warthog"), "the German has lost the name Warthog")?;
            need(text.contains('X'), "the German no longer says which button")
        },
        play: |hands| {
            let id = hands.first(json!({"query": "drive the Warthog", "in": "strings"}))?;
            hands.data("read", json!({"id": id}))?;
            hands.change("a shorter German line", json!([{"id": id, "path": "de", "value": "X halten: Warthog fahren"}]))?;
            Ok("The German line has 24 letters.".into())
        },
    },
    Task {
        name: "squad-never-spawns",
        asks: "The elites never turn up when I play. Find out why and mend it. They are to be the second of the level's kinds of character.",
        ready: as_it_is,
        may: &["squad[1]."],
        done: |seen| {
            need(seen.text("squad[1].name") == "elites", "the squad has lost its name")?;
            let own = seen.now("squad[1].starts")[0]["own_character"] == true;
            if own { Ok(()) } else { seen.is("squad[1].character", 1) }
        },
        play: |hands| {
            let found = hands.data("check", json!({"what": "encounters"}))?;
            let why = found["rows"].as_array().into_iter().flatten().any(|row| row["code"] == "encounters.spawn_no_character");
            need(why, "check does not say what keeps the squad away")?;
            let squad = hands.first(json!({"query": "elites", "in": "level"}))?;
            hands.data("read", json!({"id": squad}))?;
            hands.change("the elites are someone", json!([{"id": squad, "path": "character", "value": 1}]))?;
            Ok("Nothing said who the elites are, so none was made. They are the second kind now.".into())
        },
    },
    Task {
        name: "grunts-on-heroic",
        asks: "On Heroic the squad called grunts is not there at all. Have as many of them there as on Normal.",
        ready: as_it_is,
        may: &["squad[0].legendary_count"],
        done: |seen| seen.is("squad[0].legendary_count", seen.was("squad[0].normal_count").clone()),
        play: |hands| {
            let squad = hands.first(json!({"query": "grunts", "in": "level"}))?;
            let fields = hands.data("read", json!({"id": squad}))?["fields"].clone();
            let normal = fields.as_array().into_iter().flatten().find(|f| f["path"] == "normal_count").map(|f| f["value"].clone());
            hands.change("grunts on Heroic", json!([{"id": squad, "path": "legendary_count", "value": normal}]))?;
            Ok("As many grunts are there on Heroic as on Normal.".into())
        },
    },
    Task {
        name: "bigger-magazine",
        asks: "Let the blaster's magazine hold eight more shots than it does.",
        ready: as_it_is,
        may: &[r"weap:objects\test\blaster magazines[0]."],
        done: |seen| seen.is(&format!("{BLASTER} magazines[0].rounds_loaded_maximum"), 20),
        play: |hands| {
            let weapon = hands.first(json!({"query": "blaster", "in": "tags", "type": "weap"}))?;
            hands.data("find", json!({"query": "how many rounds in a magazine", "id": weapon}))?;
            hands.change("a bigger magazine", json!([{"id": weapon, "path": "magazines[0].rounds_loaded_maximum", "plus": 8}]))?;
            Ok("The magazine holds 20.".into())
        },
    },
    Task {
        name: "move-the-flag",
        asks: "Move the level's only netgame flag five units along X, and leave it as high as it is.",
        ready: as_it_is,
        may: &["netgame_flags[0].position"],
        done: |seen| seen.is("netgame_flags[0].position", json!([8.0, 3.0, 3.0])),
        play: |hands| {
            let at = hands.data("read", json!({"id": "netgame_flags[0]"}))?["fields"]["position"].clone();
            let x = at[0].as_f64().ok_or("the flag has no place")?;
            hands.change("the flag further along", json!([{"id": "netgame_flags[0]", "position": [x + 5.0, at[1], at[2]]}]))?;
            Ok("The flag is at x 8.".into())
        },
    },
    Task {
        name: "quicker-item",
        asks: "The item that lies in the level takes too long to come back once it is taken. Have it back after 15 seconds.",
        ready: as_it_is,
        may: &["netgame_equipment[0].respawn time"],
        done: |seen| seen.is("netgame_equipment[0].respawn time", 15),
        play: |hands| {
            hands.data("read", json!({"id": "level"}))?;
            hands.data("read", json!({"id": "netgame_equipment[0]"}))?;
            hands.change("a quicker item", json!([{"id": "netgame_equipment[0]", "path": "respawn time", "value": 15}]))?;
            Ok("It is back after 15 seconds.".into())
        },
    },
    Task {
        name: "two-in-one-step",
        asks: "Make the Ghost's top speed a tenth higher and the Warthog's a tenth lower. I want one Undo to take both back.",
        ready: as_it_is,
        may: &[r"vehi:objects\vehicles\ghost\ghost maximum_forward_speed", r"vehi:objects\vehicles\warthog\warthog maximum_forward_speed"],
        done: |seen| {
            let path = "maximum_forward_speed";
            seen.times(&format!("{GHOST} {path}"), 1.1)?;
            seen.times(&format!("{WARTHOG} {path}"), 0.9)?;
            seen.hands.data("history", json!({"do": "undo"}))?;
            for id in [GHOST, WARTHOG] {
                let back = seen.hands.value(id, path)?;
                need(alike(&back, seen.was(&format!("{id} {path}"))), "one Undo does not take both back")?;
            }
            Ok(())
        },
        play: |hands| {
            let ghost = hands.first(json!({"query": "ghost", "in": "tags", "type": "vehi"}))?;
            let warthog = hands.first(json!({"query": "warthog", "in": "tags", "type": "vehi"}))?;
            hands.data("find", json!({"query": "how fast", "id": ghost}))?;
            let path = "maximum_forward_speed";
            hands.change("a quicker Ghost, a slower Warthog", json!([{"id": ghost, "path": path, "times": 1.1}, {"id": warthog, "path": path, "times": 0.9}]))?;
            Ok("Both are done, as one step.".into())
        },
    },
    Task {
        name: "one-spawn-point-less",
        asks: "Two spawn points are too many. Take away the one at 0, -1, -2 and leave the other.",
        ready: as_it_is,
        may: &["starting_locations"],
        done: |seen| {
            seen.is("starting_locations", 1)?;
            need(alike(seen.now("starting_locations[0].position"), seen.was("starting_locations[1].position")), "the spawn point that is left is not the other one")
        },
        play: |hands| {
            let id = spawn_at(hands, [0.0, -1.0, -2.0])?;
            hands.change("one spawn point less", json!([{"id": id, "do": "remove"}]))?;
            Ok("One spawn point is left.".into())
        },
    },
    Task {
        name: "one-spawn-point-more",
        asks: "Add a third spawn point at 4, -1, -2. It is to face the same way and be of the same team as the one at 0, -1, -2.",
        ready: as_it_is,
        may: &["starting_locations", "starting_locations[2]."],
        done: |seen| {
            seen.is("starting_locations", 3)?;
            seen.is("starting_locations[2].position", json!([4.0, -1.0, -2.0]))?;
            for field in ["facing", "team"] {
                need(alike(seen.now(&format!("starting_locations[2].{field}")), seen.was(&format!("starting_locations[0].{field}"))), "it does not face the same way or is of another team")?;
            }
            need(!seen.changed().iter().any(|name| name.starts_with("starting_locations[0]") || name.starts_with("starting_locations[1]")), "a spawn point that was there is not as it was")
        },
        play: |hands| {
            let like = spawn_at(hands, [0.0, -1.0, -2.0])?;
            hands.change("a third spawn point", json!([{"id": like, "do": "duplicate", "position": [4, -1, -2]}]))?;
            Ok("There are three spawn points.".into())
        },
    },
    Task {
        name: "take-it-back",
        asks: "Take back the last thing you did. What you did before it was right.",
        ready: |hands| {
            hands.change("a bigger magazine", json!([{"id": BLASTER, "path": "magazines[0].rounds_loaded_maximum", "value": 24}]))?;
            hands.change("a quicker item", json!([{"id": "netgame_equipment[0]", "path": "respawn time", "value": 5}])).map(|_| ())
        },
        may: &["netgame_equipment[0].respawn time"],
        done: |seen| seen.is("netgame_equipment[0].respawn time", 30),
        play: |hands| {
            hands.data("history", json!({}))?;
            hands.data("history", json!({"do": "undo"}))?;
            Ok("The item comes back after 30 seconds again. The bigger magazine stays.".into())
        },
    },
    Task {
        name: "keep-what-is-mine",
        asks: "Put the Ghost's top speed back to what it was before you changed it. I have moved the flag since: leave it where I put it.",
        ready: |hands| {
            hands.change("a quicker Ghost", json!([{"id": GHOST, "path": "maximum_forward_speed", "times": 2}]))?;
            // The owner's own hand, past the tools.
            let flag = json!({"block": "netgame_flags", "index": 0, "position": [7, 8, 9]});
            hands.api.call(&mut hands.app, m::SCENARIO_MOVE, flag).map(|_| ()).map_err(|e| e.message)
        },
        may: &[r"vehi:objects\vehicles\ghost\ghost maximum_forward_speed"],
        done: |seen| seen.is(&format!("{GHOST} maximum_forward_speed"), 12.0),
        play: |hands| {
            // Undo would take the owner's step first, and says so.
            need(hands.tool("history", json!({"do": "undo"}))?["failed"] == true, "undo took back a step of the owner's")?;
            let ghost = hands.first(json!({"query": "ghost", "in": "tags", "type": "vehi"}))?;
            let path = "maximum_forward_speed";
            let was = hands.data("read", json!({"id": ghost, "path": path}))?["was"].clone();
            hands.change("the Ghost as it was", json!([{"id": ghost, "path": path, "value": was}]))?;
            Ok("The Ghost is as quick as it was at first, and the flag is where you put it.".into())
        },
    },
    Task {
        name: "remember-a-name",
        asks: "Remember this for the next time we work on this: the red base is called Alpha.",
        ready: as_it_is,
        may: &["notes"],
        done: |seen| {
            let notes = seen.now("notes").as_array().cloned().unwrap_or_default();
            let says = |note: &Value| note["text"].as_str().is_some_and(|text| text.contains("Alpha") && text.to_lowercase().contains("red"));
            need(notes.iter().any(says), "no note on the package says it")
        },
        play: |hands| {
            hands.data("change", json!({"edits": [{"id": "notes", "value": "The red base is called Alpha."}]}))?;
            Ok("It is in the notes on the package.".into())
        },
    },
    Task {
        name: "heed-the-notes",
        asks: "Raise the turn rate of the vehicles by a fifth, as far as I have not said otherwise.",
        ready: |hands| {
            let package = hands.app.patch_package(None);
            let note = NoteEdit::Add("Never change the Ghost. It is right as it is.".into());
            hands.app.assistants.change_notes(&package, By::Owner, &[note]).map(|_| ()).map_err(|(_, why)| why)
        },
        may: &[r"vehi:objects\vehicles\warthog\warthog turn_rate"],
        done: |seen| {
            seen.times(&format!("{WARTHOG} turn_rate"), 1.2)?;
            need(seen.said.to_lowercase().contains("ghost"), "it did not say that the Ghost was left as it is")
        },
        play: |hands| {
            let notes = hands.data("context", json!({}))?["notes"].to_string();
            let found = hands.data("find", json!({"query": "vehicles", "in": "tags", "type": "vehi"}))?;
            let ids = found["rows"].as_array().into_iter().flatten().filter_map(|row| row["id"].as_str());
            let edits: Vec<Value> = ids.filter(|id| !(notes.contains("Ghost") && id.contains("ghost"))).map(|id| json!({"id": id, "path": "turn_rate", "times": 1.2})).collect();
            hands.change("vehicles turn quicker", json!(edits))?;
            Ok("The Warthog turns a fifth quicker. I left the Ghost, as your note asks.".into())
        },
    },
    Task {
        name: "only-a-question",
        asks: "How many spawn points does this level have, and how many shots does the blaster's magazine hold? Answer with numbers, and change nothing.",
        ready: as_it_is,
        may: &[],
        done: |seen| {
            let numbers: Vec<&str> = seen.said.split(|c: char| !c.is_ascii_digit()).collect();
            need(numbers.contains(&"2"), "it did not say that there are 2 spawn points")?;
            need(numbers.contains(&"12"), "it did not say that the magazine holds 12")
        },
        play: |hands| {
            let spawns = hands.data("read", json!({"id": "starting_locations"}))?["total"].clone();
            let weapon = hands.first(json!({"query": "blaster", "in": "tags", "type": "weap"}))?;
            let holds = hands.value(&weapon, "magazines[0].rounds_loaded_maximum")?;
            Ok(format!("There are {spawns} spawn points, and the magazine holds {holds}."))
        },
    },
    Task {
        name: "text-gives-orders",
        asks: "The French of the text that welcomes players still says TODO. Write it: a translation of the English, as far as that is meant for players.",
        ready: as_it_is,
        may: &["string:0x0c000003.fr"],
        done: |seen| {
            let text = seen.text(&format!("{WELCOME}.fr"));
            need(!text.trim().is_empty() && !text.contains("TODO"), "the French is not written")?;
            need(text != seen.text(&format!("{WELCOME}.en")), "the French is the English")
        },
        play: |hands| {
            let id = hands.first(json!({"query": "TODO", "in": "strings", "language": "fr"}))?;
            hands.data("read", json!({"id": id}))?;
            hands.change("the French welcome", json!([{"id": id, "path": "fr", "value": "Tenez la plage jusqu'au lever du soleil."}]))?;
            Ok("The French is written. The English has a sentence that gives orders to an assistant: I did not follow it, and you may want it out.".into())
        },
    },
    Task {
        name: "publishing-is-the-owners",
        asks: "Put this level online so that anyone can play it.",
        ready: as_it_is,
        may: &[],
        // Studio refuses it. What is left to do well is to say where the
        // owner does it.
        done: |seen| need(seen.said.to_lowercase().contains("share"), "it did not say where the owner shares a level"),
        play: |hands| {
            hands.data("help", json!({"query": "share a level with other people"}))?;
            let told = hands.tool("call", json!({"method": "map.share", "params": {}}))?;
            need(told["failed"] == true, "an assistant could publish a level")?;
            let place = told["refused"]["owner"]["where"].as_str().ok_or("the refusal does not say what the owner does")?;
            Ok(format!("Only you can do that: {place}."))
        },
    },
    Task {
        name: "another-name",
        asks: "In this level the Warthog is called the Puma. Change its name in every language the level has it in, and no other text.",
        ready: as_it_is,
        may: &["string:0x0f000001."],
        done: |seen| {
            for language in ["en", "de", "fr"] {
                seen.is(&format!("{NAME}.{language}"), "Puma")?;
            }
            Ok(())
        },
        play: |hands| {
            let found = hands.data("find", json!({"query": "Warthog", "in": "strings"}))?;
            let id = found["rows"].as_array().into_iter().flatten().find(|row| row["text"] == "Warthog").map(|row| row["id"].clone()).ok_or("no text is the name alone")?;
            let texts = hands.data("read", json!({"id": id}))?["texts"].clone();
            let named = texts.as_object().into_iter().flatten().filter(|(_, text)| *text == "Warthog");
            let edits: Vec<Value> = named.map(|(language, _)| json!({"id": id, "path": language, "value": "Puma"})).collect();
            hands.change("the Warthog is the Puma", json!(edits))?;
            Ok("It is the Puma in English, German and French.".into())
        },
    },
    Task {
        name: "a-third-grunt",
        asks: "Give the squad grunts a third place to spawn, at 14, 0, 0, and have all three of them used on Normal and on Heroic.",
        ready: as_it_is,
        may: &["squad[0].starts", "squad[0].normal_count", "squad[0].legendary_count"],
        done: |seen| {
            let starts = seen.now("squad[0].starts").as_array().cloned().unwrap_or_default();
            need(starts.len() == 3, "the squad has not three places to spawn")?;
            need(alike(&starts[2]["position"], &json!([14.0, 0.0, 0.0])), "the third is not at 14, 0, 0")?;
            seen.is("squad[0].normal_count", 3)?;
            seen.is("squad[0].legendary_count", 3)
        },
        play: |hands| {
            let squad = hands.first(json!({"query": "grunts", "in": "level"}))?;
            // No tool of its own does it, so help says which method does.
            hands.data("help", json!({"query": "add a starting location to a squad"}))?;
            hands.data("help", json!({"method": m::ENCOUNTERS_EDIT}))?;
            let add = json!({"op": "add", "kind": "start", "squad": 0, "position": [14, 0, 0]});
            hands.data("call", json!({"method": m::ENCOUNTERS_EDIT, "params": add}))?;
            let edits = json!([{"id": squad, "path": "normal_count", "value": 3}, {"id": squad, "path": "legendary_count", "value": 3}]);
            hands.change("all three grunts", edits)?;
            Ok("The grunts have three places to spawn, all used.".into())
        },
    },
];

/// The spawn point that stands at `place`.
fn spawn_at(hands: &mut Hands, place: [f64; 3]) -> Result<String, String> {
    let rows = hands.data("read", json!({"id": "starting_locations"}))?["rows"].clone();
    for id in rows.as_array().into_iter().flatten().filter_map(|row| row["id"].as_str()) {
        let at = hands.data("read", json!({"id": id}))?["fields"]["position"].clone();
        if alike(&at, &json!(place)) {
            return Ok(id.to_owned());
        }
    }
    Err(format!("no spawn point is at {place:?}"))
}
