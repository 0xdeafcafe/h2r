//! `shell.press`: a person's own presses and keys, in a private
//! `h2studio --serve --isolated`. It draws the shell as `shell.capture` does
//! ([`shell_capture`](super::shell_capture)), plays a script
//! ([`script`](crate::script)) on it frame by frame, and answers the words
//! and the parts on screen at the end. What only the shell holds (an open
//! menu, words in a search box) lasts as long as the call, so what belongs
//! together is one script. What the presses did to the documents and the
//! settings stays.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::code;

use super::view::Gpu;
use super::{MethodDef, P, Reply, def, err, shell_capture};
use crate::app::being_read;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{self, Step};
use crate::{App, layout_check};

/// How long the page may go on reading after a press before the next one.
const READING: Duration = Duration::from_secs(20);
/// How long the last frame may wait for all of it to be drawn.
const SETTLE: Duration = Duration::from_secs(6);

/// Why there are no presses where a person may be at work.
pub(super) const PRIVATE_ONLY: &str =
    "shell.press works the mouse and the keys, so it is only for a private ick with no window (h2studio --serve --isolated), never one a person has open";

pub(super) const METHOD: MethodDef = def(
    "shell.press",
    "In --serve --isolated, press and type in the shell as a person does. `do` is steps with `;` between them: click, rclick, dclick, hover, move or reveal <target>, down, up, drag <target> => <target>, type <words>, key [cmd+|ctrl+|shift+|alt+]<name>[*n], hold or release <key>, until <target> (it is drawn), gone <target>, wait <frames>, sleep <ms>, wheel <dy>. A target is [<window>>]<label or part of it>[#<n>][@<dx>,<dy>], win:<window> or x,y; shell.capture lists the labels. An open menu and the words in a search box last for this call only. Answers the words and parts on screen after the last step (`in` keeps those of one window), and what the log said meanwhile. A step that cannot be done is REFUSED with what is on screen, and the steps before it stand",
    r#"{"do":"string","in?":"string (part of a window's name)","size?":"[w, h]","scale?":"1|1.5|2","out?":"string (a PNG outside Git, of the last frame)"}"#,
    r#"{"did":"integer","words":"[string]","items":"[{label,window,tip?}]","windows":"[string]","log":"[string]","path":"string|null","findings":"[{kind,window,item,other,rect}]","settled":"boolean","settle_ms":"integer","pending":"[string]","errors":"[string]"}"#,
    r#"{"do":"click ##home-find; type lockout","out":"$OUT/found.png"}"#,
);

pub(super) fn call(
    app: &mut App,
    mut lent: Option<&mut crate::play::Play>,
    gpu: &mut Option<Result<Gpu, String>>,
    p: &P,
) -> Reply {
    let steps = script::parse(p.str("do")?)
        .map_err(|why| err(code::INVALID_PARAMS, format!("do: {}", why.to_string().trim_start_matches("--do: "))))?;
    if steps.is_empty() {
        return Err(err(code::INVALID_PARAMS, "do: no steps"));
    }
    let within = p.opt_str("in")?.unwrap_or("").to_owned();
    let size = shell_capture::size(p)?;
    let scale = p.opt_f32("scale")?.unwrap_or(1.0);
    if ![1.0, 1.5, 2.0].contains(&scale) {
        return Err(err(code::INVALID_PARAMS, format!("scale: 1, 1.5 or 2, not {scale}")));
    }
    let out = p.opt_str("out")?.map(PathBuf::from);
    if let Some(out) = &out {
        super::docs::outside_git(out)?;
    }
    let _appearance = crate::theme::photograph(crate::theme::choice());
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = shell_capture::offscreen(app, gpu, size, scale)?;
    if let Some(play) = lent.as_deref_mut() {
        std::mem::swap(&mut h.studio.play.play, play);
    }
    let paint = crate::paint_probe::Capture::start();
    let logged = app.log().len();
    crate::probe::want(script::labels(script::targets(&steps)));
    let played = play(&mut h, app, &steps);
    let drawn = shell_capture::draw_until_ready(&mut h, app, Instant::now(), SETTLE, 4, false);
    crate::probe::want(Vec::new());
    // The picture is of a step that failed as well: it says why.
    let saved = out.as_ref().map(|out| h.save_drawn(out)).transpose();
    if let Some(play) = lent {
        std::mem::swap(&mut h.studio.play.play, play);
    }
    let failed = |e: anyhow::Error| err(code::FAILED, format!("{e:#}"));
    let words = words(paint.finish().texts(), &within);
    if let Err((n, why)) = played {
        return Err(stopped(n, &why, words));
    }
    let settled = drawn.map_err(failed)?;
    saved.map_err(failed)?;
    let items: Vec<Value> = h.scene.items.iter().filter(|i| i.window.contains(&within)).map(|i| {
        let mut item = json!({"label": i.label, "window": i.window});
        if !i.tip.is_empty() {
            item["tip"] = json!(i.tip);
        }
        item
    }).collect();
    let log = app.log();
    let said: Vec<String> = log[logged.min(log.len())..].iter().map(|line| line.status.text().to_string()).collect();
    let mut reply = json!({
        "did": steps.len(),
        "words": words,
        "items": items,
        "windows": h.scene.windows.iter().map(|w| &w.name).collect::<Vec<_>>(),
        "log": said,
        "path": out.map(|out| out.display().to_string()),
        "findings": layout_check::check(&h.scene.items, &h.scene.windows, size)
            .iter().map(layout_check::Finding::json).collect::<Vec<_>>(),
    });
    if let (Some(reply), Value::Object(settled)) = (reply.as_object_mut(), settled) {
        reply.extend(settled);
    }
    Ok(reply)
}

/// The words of the last frame, those of windows named like `within`.
fn words(texts: Vec<(String, [f32; 4], String)>, within: &str) -> Vec<String> {
    texts.into_iter().filter(|(_, _, window)| window.contains(within)).map(|(text, ..)| text).collect()
}

/// Step `n`, the first being 0, could not be done.
fn stopped(n: usize, why: &anyhow::Error, words: Vec<String>) -> RpcError {
    const FEW: usize = 40;
    let shown = words.iter().take(FEW).map(String::as_str).collect::<Vec<_>>().join(" | ");
    let mut e = err(code::REFUSED, format!("step {}: {why:#}. On screen: {shown}", n + 1));
    e.data = Some(json!({"did": n, "words": words}));
    e
}

fn play(h: &mut Headless, app: &mut App, steps: &[Step]) -> Result<(), (usize, anyhow::Error)> {
    // The first frames lay the page out and open what a call queued.
    h.frames(app, 5).and_then(|()| read_out(h, app)).map_err(|why| (0, why))?;
    for (n, step) in steps.iter().enumerate() {
        h.step(app, step).map_err(|why| (n, why))?;
        // A drag goes on over the frames; nothing waits in the middle of it.
        if !matches!(step, Step::Hover(_) | Step::Down | Step::Move(_) | Step::Hold(..)) {
            read_out(h, app).map_err(|why| (n, why))?;
        }
    }
    Ok(())
}

/// Draws until the page reads nothing more: the next press is at what is
/// there to stay. What came in may have it ask for more, so it takes a few
/// frames with nothing being read.
fn read_out(h: &mut Headless, app: &mut App) -> anyhow::Result<()> {
    const QUIET: usize = 3;
    let start = Instant::now();
    let mut quiet = 0;
    while quiet < QUIET && start.elapsed() < READING {
        h.frame(app, 1.0 / 60.0)?;
        h.studio.play.play.drive_level_view(app, Instant::now());
        if being_read::running() == 0 && app.loading().is_none() {
            quiet += 1;
        } else {
            quiet = 0;
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;

    #[test]
    fn presses_are_for_a_private_serve_alone() {
        let mut app = App::new();
        for (mut api, window) in [(Api::new(), true), (Api::new(), false), (Api::isolated(), true)] {
            api.window = window;
            assert!(api.methods().iter().all(|m| m.name != METHOD.name));
            let bad = api.call(&mut app, METHOD.name, json!({"do": "wait 1"})).unwrap_err();
            assert_eq!((bad.code, bad.message.as_str()), (code::REFUSED, PRIVATE_ONLY));
        }
    }

    /// What `script` answers on `page` of an empty App, and the App after
    /// it. None where there is no GPU.
    fn pressed(page: &str, script: &str) -> Option<(App, Value)> {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(tmp.path().join("data"));
        app.open_page(page).unwrap();
        match Api::isolated().call(&mut app, METHOD.name, json!({"do": script})) {
            Ok(got) => Some((app, got)),
            Err(error) if error.code == code::NO_GPU => None,
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_part_asked_for_by_its_id_has_its_tip_too() {
        let Some((_, got)) = pressed("settings", "hover ###bar-studio; wait 2") else { return };
        let items = got["items"].as_array().unwrap();
        let bar: Vec<_> = items.iter().filter(|i| i["label"].as_str().is_some_and(|l| l.ends_with("###bar-studio"))).collect();
        assert!(!bar.is_empty());
        assert!(bar.iter().all(|i| i["tip"].as_str().is_some_and(|tip| !tip.is_empty())), "{bar:?}");
    }

    #[test]
    fn the_keys_shown_while_option_is_held_are_words_on_screen() {
        let Some((_, got)) = pressed("settings", "hold alt; sleep 500; wait 3") else { return };
        let words: Vec<_> = got["words"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(words.iter().any(|w| w.contains('K')) && words.contains(&"Everywhere"), "{words:?}");
    }

    #[test]
    fn what_is_off_cannot_be_pressed_and_its_tip_says_why() {
        let script = "click ##settings-section-spark; wait 3; click ###spark-speaks-2; wait 3; click ###spark-often-2; wait 3";
        let Some((app, got)) = pressed("settings", script) else { return };
        assert_eq!(app.spark.choices().often, spark_guide::pace::Often::Sometimes);
        let items = got["items"].as_array().unwrap();
        let often: Vec<_> = items.iter().filter(|i| i["label"].as_str().is_some_and(|l| l.ends_with("spark-often-2"))).collect();
        assert!(!often.is_empty());
        assert!(often.iter().all(|i| i["tip"].as_str().is_some_and(|tip| tip.ends_with("o hints come while He speaks is Off"))), "{often:?}");
    }

    #[test]
    fn a_script_that_does_not_read_is_refused_before_anything_is_drawn() {
        let mut app = App::new();
        let mut api = Api::isolated();
        for script in ["", "jump x", "drag a", "key nokey"] {
            let bad = api.call(&mut app, METHOD.name, json!({"do": script})).unwrap_err();
            assert_eq!(bad.code, code::INVALID_PARAMS, "{script}: {}", bad.message);
            assert!(!bad.message.contains("--do"), "{}", bad.message);
        }
    }

    #[test]
    fn words_typed_on_home_are_on_screen_and_a_missing_part_says_what_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(tmp.path().join("data"));
        let mut api = Api::isolated();
        let out = tmp.path().join("menu.png");
        let got = match api.call(&mut app, METHOD.name, json!({"do": "key cmd+k; type settings", "out": out})) {
            Ok(got) => got,
            Err(error) if error.code == code::NO_GPU => return,
            Err(error) => panic!("{error}"),
        };
        assert_eq!(got["did"], 4, "a held key is a step of its own");
        assert!(out.is_file());
        assert!(got["words"].as_array().is_some_and(|words| !words.is_empty()));
        let bad = api.call(&mut app, METHOD.name, json!({"do": "wait 1; click no such part"})).unwrap_err();
        assert_eq!(bad.code, code::REFUSED);
        assert!(bad.message.starts_with("step 2: no widget"), "{}", bad.message);
        assert_eq!(bad.data.unwrap()["did"], 1);
    }
}
