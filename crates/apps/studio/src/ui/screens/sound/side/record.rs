//! Recording, in the pane at the right while the microphone is on: which
//! microphone it is, how loud it hears, and the take.

use super::{Side, check};
use crate::app::mixes::{ByHand, MixAction};
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::screens::sound::{RECORD, act, says_time};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// The foot of the meter, dB. Its top is the most there is.
const QUIETEST: f32 = -60.0;
/// A take that gets this near to the most there is may be cut off, dB.
const HOT: f32 = -1.0;

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

/// How loud in words.
fn says(level: f32) -> String {
    if db(level) <= QUIETEST { "silence".to_owned() } else { format!("{:.0} dB", db(level)) }
}

/// The press of Record: the microphone on, then a take, then its end.
pub(in crate::ui::screens::sound) fn press(cx: &mut Cx<'_, '_>, id: u64) {
    match cx.app.mix_recorder(id).map(|r| r.is_taking()) {
        Some(true) => cx.actions.push(act(MixAction::TakeEnd)),
        Some(false) => cx.actions.push(act(MixAction::TakeBegin(id))),
        None => match ByHand::of(cx.studio) {
            Some(by) => {
                if let Err(why) = cx.app.mix_listen(id, by) {
                    cx.app.error(why);
                }
            }
            None => cx.app.info("The microphone stays off: there is no window here for a person to press Record in"),
        },
    }
}

/// Ends the take, or turns the microphone off when there is none.
pub(in crate::ui::screens::sound) fn leave(cx: &mut Cx<'_, '_>, id: u64) {
    if cx.app.mix_recorder(id).is_some_and(|r| r.is_taking()) {
        cx.actions.push(act(MixAction::TakeEnd));
    } else {
        cx.app.mix_deafen();
    }
}

impl Side {
    pub(super) fn record(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Some(r) = cx.app.mix_recorder(id) else { return };
        let (taking, level, loudest, deaf, so_far) = (r.is_taking(), r.level(), r.loudest(), r.is_deaf(), r.seconds());
        if !self.band(ui, "sound-recording", "Recording", if taking { "A take" } else { "The microphone is on" }) {
            return;
        }
        let (inputs, on, along) = cx.app.mix_inputs();
        let mut words = vec!["The system's choice".to_owned()];
        words.extend(inputs.iter().map(|i| i.name.clone()));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let now = on.map_or(0, |n| n + 1);
        if taking {
            super::said(ui, "sound-input", Tip::new("Microphone", "End the take to change it"), words[now]);
        } else if let Some(n) = land::choice(ui, "sound-input", Tip::new("Microphone", "What it is recorded with"), &words, now)
            && let Some(by) = ByHand::of(cx.studio)
            && let Err(why) = cx.app.mix_choose_input(n.checked_sub(1), by)
        {
            cx.app.error(why);
        }
        let tip = Tip::new("Level", "How loud it hears now, and the loudest it has heard. Speak so that it stays under -6 dB");
        super::said(ui, "sound-input-level", tip, &format!("{}, loudest {}", says(level), says(loudest)));
        land::progress(ui, Some(1.0 - db(level) / QUIETEST));
        if deaf {
            land::say(ui, Level::Warning, "It hears nothing at all. The computer may not let h2studio use the microphone: on a Mac that is in System Settings, Privacy & Security, Microphone");
        } else if db(loudest) > HOT {
            land::say(ui, Level::Warning, "It is as loud as it can get and may be cut off. Move back, or turn the microphone down");
        }
        let mut with = along;
        if check(ui, "sound-input-along", Tip::new("Meanwhile", "The rest of the sound plays from the playhead as you record. Wear headphones, or the microphone hears it too"), "Play the rest", &mut with) {
            cx.app.mix_play_along(with);
        }
        let mut hit = [false; 2];
        land::acts(ui, |w| {
            let half = land::half(w);
            let (icon, words, does) = if taking { (Icon::Stop, "End the take", "Keeps it, as a clip") } else { (Icon::Record, "Start a take", "From the playhead, on the picked track") };
            bar::action_group_spaced(ui, w - 2.0 * half, |row| {
                hit[0] = row.show(Button::new("sound-take", words, does).icon(icon).key(Bound::Panel(RECORD)).width(half));
                hit[1] = row.show(Button::new("sound-deaf", "Turn it off", "The microphone. A take ends first and is kept").width(half));
            });
        });
        if hit[0] {
            press(cx, id);
        }
        if hit[1] {
            cx.app.mix_deafen();
        }
        if taking {
            land::say(ui, Level::Info, &format!("Recording: {}", says_time((so_far * 1000.0) as u64, 1000)));
        }
    }
}
