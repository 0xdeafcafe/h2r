//! What the cinematics say of the game, and the tick the pointer skims.

use crate::app::App;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What the game said, on the page (`cinematics.game`). A failure also
    /// goes to the status bar and the Log, once a cause: the same text
    /// again (a drag, every frame of a held refusal) is not said again
    /// until something else was.
    pub fn cinematic_say(&mut self, said: Result<String, String>) {
        match &said {
            Ok(_) => self.cinematics.said = None,
            Err(why) => {
                if self.cinematics.said.as_deref() != Some(why.as_str()) {
                    self.cinematics.said = Some(why.clone());
                    self.error(format!("Cinematics: {}", super::words::sentence(why)));
                }
            }
        }
        self.cinematics.game = Some(said);
    }

    /// A line for the status bar, said once a cause.
    pub(super) fn cinematic_note_once(&mut self, line: &str) {
        if self.cinematics.said.as_deref() != Some(line) {
            self.cinematics.said = Some(line.to_owned());
            self.info(format!("Cinematics: {line}"));
        }
    }

    /// The pointer skims the timeline at `tick`, or left it (`None`): the
    /// viewport and the stage show that instant
    /// ([`super::CinematicsTool::shown_tick`]); the playhead does not move.
    /// Only with **Skim the game** on (`skim_game`) does the own game seek
    /// to it, at the drag's rate, and land back on the playhead after.
    pub fn cinematic_skim(&mut self, tick: Option<u32>) {
        let ticks = self.cinematics.length().max(self.cinematics.observed_end);
        let tick = tick.map(|t| t.min(ticks));
        let was = std::mem::replace(&mut self.cinematics.skim, tick);
        if was == tick {
            return;
        }
        self.cinematic_show();
        if !self.cinematics.skim_game {
            return;
        }
        match tick {
            Some(t) => self.cinematic_seek_to(t, true),
            None if self.cinematics.scrubbing => self.cinematic_seek_follow(false),
            None => {}
        }
    }
}
