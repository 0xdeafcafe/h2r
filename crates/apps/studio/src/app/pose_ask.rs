//! What the Rig screen asks for that is read of the disc: a character to
//! put in front, a clip to stand as and a sound for his mouth to follow. In
//! a page the bytes come after a frame or two, so what was asked for is
//! asked again until they are in, and only then is said how it went.

use map::TagId;

use super::App;
use super::art_reads::is_reading;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    /// This object of the map, in front.
    Show { map: String, object: TagId },
    /// The first frame of the clip of this name.
    Stand(String),
    /// The mouth follows this sound.
    Say(TagId),
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Does what is asked. The page says how it went, and nothing of a
    /// character who is there.
    pub(crate) fn pose_ask(&mut self, ask: Ask) {
        let done = match &ask {
            Ask::Show { map, object } => self.pose_pick(map, *object).map(|_| None).map_err(|e| e.to_string()),
            Ask::Stand(name) => self.pose_from_clip(name).map(|_| Some(format!("He stands as {} starts", name.replace(':', ", ")))),
            Ask::Say(sound) => self.pose_lipsync(*sound, 0).map(|curve| {
                Some(match curve {
                    Some(_) => "The mouth follows the sound's lip-sync curve".to_owned(),
                    None => "The sound has no lip-sync curve: the mouth stays closed".to_owned(),
                })
            }),
        };
        let reads = done.as_ref().is_err_and(|why| is_reading(why));
        self.pose.asks = reads.then_some(ask);
        self.pose.said = if reads { None } else { done.transpose() };
        if reads {
            crate::perf::keep_drawing("a character is read");
        }
    }

    /// Asks again for what the disc had not given yet, once a frame.
    pub(crate) fn pose_goes_on(&mut self) {
        if let Some(ask) = self.pose.asks.take() {
            self.pose_ask(ask);
        }
    }

    /// Whether somebody is on his way to the front.
    pub(crate) fn pose_comes(&self) -> bool {
        matches!(self.pose.asks, Some(Ask::Show { .. }))
    }
}
