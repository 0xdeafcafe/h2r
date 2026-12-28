//! Seating a saved clanker in the game that is running, through that game's
//! `bots.add` (docs/extensions/agent/agent-api-sim.md, "Seating bots").

use agent_proto::bot_seats::AddParams;

use crate::App;
use crate::play::pair::Request;

/// The most characters `bots.add` takes for a name.
const NAME: usize = 12;

/// `name` as a gamertag may have it.
fn tag(name: &str) -> Option<String> {
    let kept: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').take(NAME).collect();
    Some(kept.trim().to_owned()).filter(|t| !t.is_empty())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why a clanker cannot be seated now, or none.
    pub fn training_play_off(&self) -> Option<&'static str> {
        let paired = self.pairing.link.as_ref().is_some_and(|l| l.paired);
        (!paired).then_some("No game is running. Launch the level with a bot in it first, then seat this one")
    }

    /// Ask the running game to seat `count` of the saved clanker `id`. The
    /// game says whether it did: it takes bots in a game it hosts.
    pub fn training_play(&mut self, id: &str, count: u8, team: Option<u8>) -> Result<(), String> {
        self.training.read();
        let model = self.training.model(id).ok_or_else(|| format!("no saved clanker {id:?}"))?;
        let tuning = serde_json::to_value(model.player().tuning()).map_err(|e| e.to_string())?;
        let params = AddParams { count, difficulty: None, team, tuning: Some(tuning), name: tag(&model.name) };
        if !(1..=15).contains(&count) {
            return Err(format!("{count} bots: 1 to 15"));
        }
        if let Some(why) = self.training_play_off() {
            return Err(why.to_owned());
        }
        self.pairing.requests.push(Request::Seat(params));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_is_cut_to_what_a_gamertag_holds() {
        assert_eq!(super::tag("Rusty Nails the Third").as_deref(), Some("Rusty Nails"));
        assert_eq!(super::tag("Z\u{fc}rich-7").as_deref(), Some("Zrich7"));
        assert_eq!(super::tag("\u{2699}"), None);
    }
}
