//! A game that runs on a device, followed: its log as it is written, its
//! picture while somebody looks, its numbers each second, and pause, step
//! and the end of it.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context;
use device_link::wire::Set;
use serde_json::{Value, json};

use crate::board::{Level, Line, Live, Sample, Shot, Still, View};
use crate::pace::Pace;
use crate::relay::Relay;
use crate::run::Reached;
use crate::talk::{Game, Way};

/// Lines the board keeps. The device keeps as many.
const KEPT: usize = 20_000;
/// Samples it keeps: ten minutes.
const SAMPLES: usize = 600;
/// The two-minute chart includes elapsed seconds without readings.
const CHART_SECONDS: u32 = 120;
const EVERY: Duration = Duration::from_secs(1);
/// The most pictures a second.
const PICTURES: u32 = 15;
/// Their rate is that of the last few seconds, and a picture that is older
/// than [`STANDS`] is a still.
const COUNTED: Duration = Duration::from_secs(3);
const STANDS: Duration = Duration::from_millis(2500);
/// How long a device may be silent. A television that sleeps a moment and a
/// network that changes come back within it.
const SILENT: Duration = Duration::from_secs(20);

/// What came since the board last took it.
#[derive(Default)]
struct News {
    lines: Vec<Line>,
    /// How long it has run, and when that was so.
    ran: Option<(f32, Instant)>,
    samples: Vec<Sample>,
    most: Option<f32>,
    shot: Option<Shot>,
    /// When each picture came.
    came: Vec<Instant>,
    still: Option<Still>,
    /// No picture comes, with why.
    blind: Option<String>,
    paused: Option<bool>,
    /// Why pausing and stepping are refused, once it was asked.
    steps_off: Option<Option<String>>,
    trouble: Option<String>,
    /// It does not answer any more.
    gone: bool,
}

struct Shared {
    way: Way,
    news: Mutex<News>,
    /// This computer let go of it.
    ends: AtomicBool,
    /// The person ended the game.
    asked: AtomicBool,
    /// Holds the game's control while it is paused from here.
    control: Mutex<Option<Game>>,
    /// Somebody looks at it.
    pictures: AtomicBool,
    pace: Mutex<Pace>,
    /// Whole pictures asked for so far: each has a name of its own.
    stills: AtomicU32,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn news(&self) -> MutexGuard<'_, News> {
        self.news.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ended(&self) -> bool {
        self.ends.load(Ordering::Relaxed)
    }

    fn pace(&self) -> MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn looks(&self) -> bool {
        self.pictures.load(Ordering::Relaxed) && !self.ended() && !self.news().gone
    }
}

/// One followed game. Dropping it leaves the game as it is.
pub struct Following {
    pub device: String,
    plays: String,
    relay: Option<Relay>,
    shared: Arc<Shared>,
    came: VecDeque<Instant>,
}

impl Following {
    pub fn with(
        device: &str,
        plays: &str,
        reached: &Reached,
        relay: Option<Relay>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let shared = Arc::new(Shared {
            way: reached.way.clone(),
            news: Mutex::new(News {
                ran: Some((reached.status.for_s, Instant::now())),
                ..News::default()
            }),
            ends: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            control: Mutex::new(None),
            pictures: AtomicBool::new(false),
            pace: Mutex::default(),
            stills: AtomicU32::new(0),
            wake,
        });
        for (name, does) in [
            ("device-log", log as fn(&Shared)),
            ("device-numbers", numbers as fn(&Shared)),
            ("device-picture", pictures as fn(&Shared)),
        ] {
            let of = Arc::clone(&shared);
            if let Err(e) = thread::Builder::new()
                .name(name.into())
                .spawn(move || does(&of))
            {
                eprintln!("devices: {name}: {e}");
            }
        }
        Self {
            device: device.to_owned(),
            plays: plays.to_owned(),
            relay,
            shared,
            came: VecDeque::new(),
        }
    }

    /// The socket here that is the game's agent API there.
    pub fn socket(&self) -> Option<PathBuf> {
        self.relay.as_ref().map(|r| r.path().to_owned())
    }

    pub fn way(&self) -> Way {
        self.shared.way.clone()
    }

    /// The same game plays something else now.
    pub fn plays(&mut self, words: &str) {
        words.clone_into(&mut self.plays);
    }

    /// Gives back the control a pause from here holds. The game goes on.
    pub fn let_go(&self) {
        let held = self.shared.control.try_lock().is_ok_and(|c| c.is_some());
        if held {
            self.resume();
        }
    }

    /// Pictures come while somebody looks: each is work for the device.
    pub fn pictures(&self, on: bool) {
        self.shared.pictures.store(on, Ordering::Relaxed);
    }

    /// The game does not answer any more, and whether the person ended it.
    pub fn gone(&self) -> Option<bool> {
        self.shared
            .news()
            .gone
            .then(|| self.shared.asked.load(Ordering::Relaxed))
    }

    /// Why the last thing that was asked was not done.
    pub fn trouble(&self) -> Option<String> {
        self.shared.news().trouble.take()
    }

    /// Puts what is new in `live`, which is this game's row of the board.
    pub fn fill(&mut self, live: &mut Live) {
        let mut news = self.shared.news();
        if live.device != self.device {
            *live = Live {
                device: self.device.clone(),
                ..Live::default()
            };
        }
        live.plays.clone_from(&self.plays);
        if live.socket.is_none() {
            live.socket = self.socket();
        }
        live.log.append(&mut news.lines);
        if live.log.len() > KEPT + 1000 {
            let over = live.log.len() - KEPT;
            live.log.drain(..over);
            live.first += over as u64;
        }
        for sample in news.samples.drain(..) {
            for (all, new) in [
                (&mut live.frame_ms, sample.frame_ms),
                (&mut live.memory_mb, sample.memory_mb),
            ] {
                all.extend(new);
                if all.len() > SAMPLES {
                    all.remove(0);
                }
            }
            record(&mut live.samples, sample);
        }
        if let Some((s, at)) = news.ran {
            live.for_s = s + at.elapsed().as_secs_f32();
            // Until this second ends there is still time for its reading.
            through(&mut live.samples, (live.for_s as u32).saturating_sub(1));
        }
        if news.most.is_some() {
            live.memory_most = news.most;
        }
        if let Some(paused) = news.paused.take() {
            live.paused = paused;
        }
        if let Some(off) = news.steps_off.take() {
            live.steps_off = off;
        }
        if let Some(mut shot) = news.shot.take() {
            shot.serial = live.shot.serial + 1;
            live.shot = shot;
        }
        if let Some(still) = news.still.take() {
            live.still = still;
        }
        self.came.extend(news.came.drain(..));
        while self.came.len() > 1 && self.came[0].elapsed() > COUNTED {
            self.came.pop_front();
        }
        live.view = match (self.came.back(), &news.blind) {
            (_, Some(why)) => View::None(why.clone()),
            (Some(at), None) if at.elapsed() < STANDS => View::Live {
                per_s: rate(&self.came),
                held: self.shared.pace().holds(),
            },
            (Some(at), None) => View::Stills {
                age_s: at.elapsed().as_secs_f32(),
            },
            (None, None) => View::Waits,
        };
    }

    /// Has the game take one picture as large as it draws.
    pub fn still(&self) {
        let of = Arc::clone(&self.shared);
        thread::spawn(move || {
            let still = match picture(&of.way, of.stills.fetch_add(1, Ordering::Relaxed)) {
                Ok(shot) => Still::Here(shot),
                Err(e) => Still::Not(format!("The game sent no picture: {e:#}")),
            };
            of.news().still = Some(still);
            (of.wake)();
        });
    }

    /// Does `does` on a thread of its own and says what went wrong.
    fn later(&self, does: impl FnOnce(&Shared) -> Result<(), String> + Send + 'static) {
        let of = Arc::clone(&self.shared);
        thread::spawn(move || {
            if let Err(e) = does(&of) {
                of.news().trouble = Some(e);
            }
        });
    }

    pub fn pause(&self) {
        self.later(|of| {
            controlled(of, "session.pause", json!({}))?;
            of.news().paused = Some(true);
            Ok(())
        });
    }

    pub fn step(&self) {
        self.later(|of| controlled(of, "session.step", json!({ "ticks": 1 })));
    }

    pub fn resume(&self) {
        self.later(|of| {
            controlled(of, "session.resume", json!({}))?;
            // Without its connection the control is anyone's again.
            *of.control.lock().unwrap_or_else(|e| e.into_inner()) = None;
            of.news().paused = Some(false);
            Ok(())
        });
    }

    /// Ends the app on the device.
    pub fn quit(&self) {
        self.shared.asked.store(true, Ordering::Relaxed);
        self.later(|of| {
            let mut client = of.way.connect().map_err(|e| e.1)?;
            client.quit().map_err(|e| format!("{e:#}"))?;
            of.news().gone = true;
            Ok(())
        });
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        self.shared.ends.store(true, Ordering::Relaxed);
    }
}

/// A call that needs the game's control, which is kept from the first on.
fn controlled(of: &Shared, method: &str, params: Value) -> Result<(), String> {
    let mut control = of.control.lock().unwrap_or_else(|e| e.into_inner());
    let game = match &mut *control {
        Some(game) => game,
        none => {
            let mut game = of.way.game(Duration::from_secs(15))?;
            game.call("session.claim", json!({}))?;
            none.insert(game)
        }
    };
    let done = game.call(method, params).map(|_| ());
    if done.is_err() {
        *control = None;
    }
    done
}

/// Follows the log until the game is gone or let go of.
fn log(of: &Shared) {
    let mut from = 0;
    let mut heard = Instant::now();
    while !of.ended() {
        if let Ok(client) = of.way.connect() {
            let _ = client.set_timeout(Some(SILENT));
            let done = client.log(from, |line| {
                from = line.n + 1;
                heard = Instant::now();
                of.news().lines.push(read(line.at_s, &line.text));
                !of.ended()
            });
            match done {
                // It was let go of, or the app is gone in good order.
                Ok(()) => {}
                Err(e) if of.ended() => drop(e),
                Err(e) => eprintln!("devices: the log: {e:#}"),
            }
        }
        if heard.elapsed() > SILENT || of.asked.load(Ordering::Relaxed) {
            of.news().gone = true;
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// What a line of the log says of itself: `render: 3 passes failed`.
pub fn read(at_s: f32, text: &str) -> Line {
    let (from, words) = match text.split_once(": ") {
        Some((from, words))
            if !from.is_empty()
                && from.len() <= 24
                && from
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ')) =>
        {
            (from, words)
        }
        _ => ("", text),
    };
    let low = text.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let level = if any(&["panicked", "fatal", "error", "failed", "stop: "]) {
        Level::Error
    } else if any(&["warning", "warn:", "refused", "missing", "rejected"]) {
        Level::Warning
    } else if from == "DbgPrint" {
        Level::Debug
    } else {
        Level::Info
    };
    Line {
        at_s,
        level,
        from: from.to_owned(),
        words: words.to_owned(),
    }
}

/// Leave a hole for each missed second, even while a request is stalled.
/// Bound the work after a long sleep to the visible window.
fn through(samples: &mut Vec<Sample>, end: u32) {
    let Some(last) = samples.last() else { return };
    let second = last.at_s as u32;
    if end <= second {
        return;
    }
    let start = end.saturating_sub(CHART_SECONDS - 1);
    let old = samples.partition_point(|s| (s.at_s as u32) < start);
    samples.drain(..old);
    samples.extend((start.max(second + 1)..=end).map(|s| Sample {
        at_s: s as f32,
        ..Sample::default()
    }));
}

fn record(samples: &mut Vec<Sample>, sample: Sample) {
    if samples.is_empty() {
        samples.push(sample);
        return;
    }
    let second = sample.at_s as u32;
    through(samples, second);
    // A slow memory reply may land after this second's gap was drawn.
    if let Ok(index) = samples.binary_search_by_key(&second, |s| s.at_s as u32) {
        samples[index] = sample;
    }
}

fn numbers(of: &Shared) {
    let mut game: Option<Game> = None;
    let mut asked = false;
    while !of.ended() && !of.news().gone {
        thread::sleep(EVERY);
        if game.is_none() {
            game = of.way.game(Duration::from_secs(10)).ok();
            if let Ok(mut client) = of.way.connect()
                && let Ok(status) = client.status()
            {
                of.news().ran = Some((status.for_s, Instant::now()));
            }
        }
        let Some(on) = &mut game else { continue };
        if !asked && let Ok(methods) = on.call("session.methods", json!({})) {
            asked = true;
            let has = methods.to_string().contains("session.step");
            of.news().steps_off =
                Some((!has).then(|| "This game can't be stepped from outside".to_owned()));
        }
        let Ok(status) = on.call("session.status", json!({})) else {
            game = None;
            continue;
        };
        // Timestamp at collection, before a slow memory request or a busy
        // editor can shift the reading to a different second of the log.
        let when = of.news().ran.map(|(s, at)| s + at.elapsed().as_secs_f32());
        let memory = on.call("host.memory", json!({})).unwrap_or(Value::Null);
        let (sample, most) = sample(&status, &memory);
        if let Some(ms) = sample.0 {
            of.pace().heard(ms);
        }
        let mut news = of.news();
        if let Some(at_s) = when {
            news.samples.push(Sample { at_s, frame_ms: sample.0, memory_mb: sample.1 });
        }
        news.most = most;
        if let Some(paused) = status.pointer("/at/paused").and_then(Value::as_bool) {
            news.paused = Some(paused);
        }
    }
}

/// The frame time in milliseconds, the memory in MB, and the most of it.
fn sample(status: &Value, memory: &Value) -> ((Option<f32>, Option<f32>), Option<f32>) {
    let fps = status["fps"].as_f64().filter(|f| *f > 0.0);
    let mb = |name: &str| {
        let bytes = memory[name].as_u64().filter(|b| *b > 0)?;
        Some(bytes as f32 / 1_048_576.0)
    };
    (
        (fps.map(|f| (1000.0 / f) as f32), mb("footprint_bytes")),
        mb("hard"),
    )
}

/// Pictures a second, by when they came.
fn rate(came: &VecDeque<Instant>) -> f32 {
    let (Some(first), Some(last)) = (came.front(), came.back()) else {
        return 0.0;
    };
    let over = last.duration_since(*first).as_secs_f32();
    if over > 0.0 {
        (came.len() - 1) as f32 / over
    } else {
        1.0
    }
}

fn pictures(of: &Shared) {
    let mut missed = 0;
    while !of.ended() && !of.news().gone {
        if !of.looks() {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        if let Err(e) = seen(of, &mut missed) {
            // A game that loads has none for a while.
            missed += 1;
            if missed == 5 {
                of.news().blind = Some(format!("No picture comes from it: {e:#}"));
            }
            thread::sleep(EVERY);
        }
    }
}

/// The game's pictures, one after the other for as long as somebody looks:
/// the next one is asked for once the last one is here, and no sooner than
/// the game's own speed allows ([`Pace`]).
fn seen(of: &Shared, missed: &mut u32) -> anyhow::Result<()> {
    let game = of.way.game(Duration::from_secs(20));
    let mut feed = game
        .and_then(|game| game.pictures(PICTURES))
        .map_err(anyhow::Error::msg)?;
    while of.looks() {
        let began = Instant::now();
        let Some(frame) = feed.next(|| of.looks())? else {
            return Ok(());
        };
        let shot = small(&frame.jpeg)?;
        *missed = 0;
        {
            let mut news = of.news();
            news.shot = Some(shot);
            news.came.push(Instant::now());
            news.blind = None;
        }
        (of.wake)();
        let rest = of.pace().rest();
        thread::sleep(rest.saturating_sub(began.elapsed()));
    }
    Ok(())
}

fn small(jpeg: &[u8]) -> anyhow::Result<Shot> {
    let rgba = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)?.into_rgba8();
    Ok(Shot {
        size: [rgba.width(), rgba.height()],
        rgba: Arc::new(rgba.into_raw()),
        serial: 0,
    })
}

/// One whole picture: the game writes it there, and it is copied and removed.
fn picture(way: &Way, serial: u32) -> anyhow::Result<Shot> {
    let connect = || way.connect().map_err(|e| anyhow::anyhow!(e.1));
    let mut client = connect()?;
    client.set_timeout(Some(Duration::from_secs(20)))?;
    let shots = client.status()?.shots;
    // A name of its own each time: the game replaces no picture.
    let name = format!("{}-{serial}.png", std::process::id());
    let path = shots.join(&name);
    way.call(
        "host.screenshot",
        json!({ "path": path }),
        Duration::from_secs(20),
    )
    .map_err(anyhow::Error::msg)?;
    let mut bytes = Vec::new();
    let got = client.get(Set::Shots, &name, &mut bytes);
    client.remove(Set::Shots, vec![name])?;
    got?;
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> anyhow::Result<Shot> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let size = reader
        .output_buffer_size()
        .context("a picture that is too large")?;
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data)?;
    data.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => anyhow::bail!("a picture of an unknown kind: {other:?}"),
    };
    Ok(Shot {
        size: [info.width, info.height],
        rgba: Arc::new(rgba),
        serial: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_its_part_and_how_serious_it_is() {
        let of = |text| {
            let line = read(1.0, text);
            (line.level, line.from, line.words)
        };
        let part = |level, from: &str, words: &str| (level, from.to_owned(), words.to_owned());
        assert_eq!(
            of("h2host: no audio device (x); audio is discarded"),
            part(
                Level::Info,
                "h2host",
                "no audio device (x); audio is discarded"
            )
        );
        assert_eq!(
            of("DbgPrint: hello"),
            part(Level::Debug, "DbgPrint", "hello")
        );
        assert_eq!(of("thread 'main' panicked at a.rs:1: x").0, Level::Error);
        assert_eq!(
            of("http://a: b").1,
            "",
            "no part of the game is called that"
        );
    }

    #[test]
    fn a_stall_leaves_holes_and_delayed_data_keeps_its_time() {
        let mut samples = Vec::new();
        let first = Sample { at_s: 2.4, frame_ms: Some(20.0), memory_mb: None };
        let late = Sample { at_s: 5.3, frame_ms: None, memory_mb: Some(120.0) };
        record(&mut samples, first);
        through(&mut samples, 6);
        record(&mut samples, late);
        assert_eq!(samples[0], first);
        assert_eq!(samples[1], Sample { at_s: 3.0, ..Default::default() });
        assert_eq!(samples[3], late);
        assert_eq!(samples[4].at_s, 6.0);
        through(&mut samples, 12_345);
        record(&mut samples, first);
        assert_eq!(samples.len(), 120);
        assert_eq!(samples[0].at_s, 12_226.0);
        assert!(samples.iter().all(|s| s.frame_ms.is_none() && s.memory_mb.is_none()));
    }

    #[test]
    fn numbers_that_are_not_given_are_not_made_up() {
        let status = json!({ "fps": 50.0 });
        let memory = json!({ "footprint_bytes": 1_048_576_000u64, "hard": 0 });
        assert_eq!(sample(&status, &memory), ((Some(20.0), Some(1000.0)), None));
        assert_eq!(sample(&json!({}), &Value::Null), ((None, None), None));
    }

    #[test]
    fn a_picture_is_read_as_the_board_has_it() {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
        writer.finish().unwrap();
        let shot = decode(&bytes).unwrap();
        assert_eq!(shot.size, [2, 1]);
        assert_eq!(*shot.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
        assert!(decode(b"no").is_err());
    }
}
