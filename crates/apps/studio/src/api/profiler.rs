//! `profiler.*` (docs/apps/studio/design/profiler.md, "Calls"): what the
//! Profiler page shows and does, by the same state (`app::profiler`). The
//! game is read between calls and never inside one: `profiler.watch` keeps
//! it read with no page open.

use std::path::Path;
use std::time::{Duration, Instant};

use perf_recording::Recording;
use perf_recording::costs::Kind;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::profiler::told::{Key, Told};
use crate::app::profiler::{Against, Jump, Line, Profiler, Reader, Shown, View};

/// The strip, where a recording's id is asked for.
const LIVE: &str = "live";
/// The longest `profiler.watch`.
const LONGEST_S: u64 = 600;
/// Frames a call lists when it is not told.
const FRAMES: usize = 200;

const METHODS: [MethodDef; 19] = [
    def(
        m::PROFILER_STATUS,
        "What the Profiler shows (docs/apps/studio/design/profiler.md): the shown recording in a few numbers, what it is held against, whether the game is read, and why a reader gives nothing (`trouble`). `loading` is true while the recording is read from the disk; `beside` is what Studio, the game and the level renderer take, null where nothing measures it",
        "{}",
        r#"{"paired":"boolean","reading":"boolean","held":"boolean","recording_s":"integer|null","sample":"boolean","shown":"string","against":"string|null","loading":"boolean","view":"string","by":"string","line_fps":"integer","frame":"integer|null","map":"string|null","build":"string|null","spread":"object|null","was":"object|null","gpu":"object|null","over":"integer","missed":"integer","trouble":"object","beside":"[object]"}"#,
        "{}",
    ),
    def(
        m::PROFILER_SHOW,
        "Set what the page shows, each as its control does; answers profiler.status. `recording` is an id or `live`; `against` an id, `good` or `nothing`; `view` frames, drawing or memory; `by` part, system, step, call, stage or crate; `line_fps` 30, 60 or 120; `frame` picks a frame by its number (null lets go); `hitch` picks the `next` or `previous` one; `hold` stops the strip and the reads; `sample` samples functions in the next recording; `page` true opens the page",
        r#"{"recording?":"string","against?":"string","view?":"string","by?":"string","line_fps?":"integer","frame?":"integer|null","hitch?":"next|previous","hold?":"boolean","sample?":"boolean","page?":"boolean"}"#,
        r#"{"shown":"string"}"#,
        r#"{"view":"frames","by":"system","line_fps":60,"frame":2}"#,
    ),
    def(
        m::PROFILER_WATCH,
        "Read the running game for `seconds` more with no page open (at most 600; 0 stops). REFUSED with no game",
        r#"{"seconds":"integer"}"#,
        r#"{"seconds":"integer"}"#,
        r#"{"seconds":30}"#,
    ),
    def(
        m::PROFILER_FRAMES,
        "The shown recording's frames, the newest last: number, ms, the time it worked, its level and tick, whether it is a hitch. `limit` keeps the last n (default 200); `gpu` lists the GPU's own frames, whose numbers are not these",
        r#"{"limit?":"integer","gpu?":"boolean"}"#,
        r#"{"total":"integer","frames":"[object]"}"#,
        r#"{"limit":50}"#,
    ),
    def(
        m::PROFILER_FRAME,
        "One frame by thread and what ran in it: `rows` are its bars, `placed` false when they stand end to end because the game says how long and not when; `sim` has the eight longest systems, calls, copies and lock waits, each call with what its longest was given",
        r#"{"frame":"integer"}"#,
        r#"{"frame":"object","rows":"[object]","length_ms":"number","placed":"boolean"}"#,
        r#"{"frame":2}"#,
    ),
    def(
        m::PROFILER_COSTS,
        "What took the time in the shown recording, the most first, beside the one it is held against: milliseconds a frame, the longest and its frame, what it was and the change. `by` as profiler.show, which it does not change. `lacks` says why there are none",
        r#"{"by?":"string"}"#,
        r#"{"by":"string","costs":"[object]","lacks":"string|null"}"#,
        r#"{"by":"part"}"#,
    ),
    def(
        m::PROFILER_HITCHES,
        "Frames twice as long as those before them and 8 ms longer, each whole, the newest last. Of the running game they are kept after the strip has moved on, and between runs. `clear` forgets those",
        r#"{"clear?":"boolean"}"#,
        r#"{"hitches":"[object]"}"#,
        "{}",
    ),
    def(
        m::PROFILER_DRAWING,
        "The last frame looked at, by pass: draws, vertices, triangles (null when the game did not list every draw) and the formats of the pictures. `look` asks the game for the next frame: `asked` is true until it came. REFUSED with no game",
        r#"{"look?":"boolean"}"#,
        r#"{"drawing":"object|null","asked":"boolean"}"#,
        "{}",
    ),
    def(
        m::PROFILER_MEMORY,
        "What the game holds in the shown recording: its memory over time, its own counts, the bytes of the renderer's targets, and its threads",
        "{}",
        r#"{"memory":"[object]","census":"object","targets":"object","threads":"[object]","cpu":"number|null"}"#,
        "{}",
    ),
    def(
        m::PROFILER_RECORD,
        "Start a recording of the running game. It ends with profiler.stop, with the game, or by itself after two minutes. REFUSED with no game or while one is made",
        r#"{"sample?":"boolean"}"#,
        r#"{"recording":"boolean"}"#,
        "{}",
    ),
    def(m::PROFILER_STOP, "End the recording, keep it and show it. Its id", "{}", r#"{"id":"string"}"#, "{}"),
    def(m::PROFILER_KEEP, "Keep the strip's last 30 seconds as a recording and show it. Its id", "{}", r#"{"id":"string"}"#, "{}"),
    def(
        m::PROFILER_RECORDINGS,
        "The recordings kept, the newest first, each in a few numbers. `good` is the last good one of its level",
        "{}",
        r#"{"recordings":"[{id,path,good,elsewhere,name,source,map,build,ended,length_ms,spread}]"}"#,
        "{}",
    ),
    def(
        m::PROFILER_OPEN,
        "Open a recording (.h2perf), a lab bench's folder, a table of frames (.csv) or a trace (H2_TIMELINE's .json) from any path and show it. It is read off the window's thread: read profiler.status until `loading` is false. Nothing is copied",
        r#"{"path":"string"}"#,
        r#"{"id":"string"}"#,
        r#"{"path":"$OUT/frames.csv"}"#,
    ),
    def(
        m::PROFILER_COMPARE,
        "Two recordings side by side without changing the page: both spreads, and each cost's milliseconds a frame in both. An id or `live`. `loading` is true, and nothing else answered, while one is read: ask again",
        r#"{"recording":"string","against":"string","by?":"string"}"#,
        r#"{"loading":"boolean","spread?":"object|null","was?":"object|null","costs?":"[object]","lacks?":"string|null"}"#,
        r#"{"recording":"live","against":"1","by":"part"}"#,
    ),
    def(
        m::PROFILER_GOOD,
        "Make a kept recording the last good one of its level, which the level's others are held against (`good` false takes that back). It is the shown one unless `recording` names another, which is then shown",
        r#"{"recording?":"string","good?":"boolean"}"#,
        r#"{"good":"boolean"}"#,
        r#"{"recording":"1"}"#,
    ),
    def(m::PROFILER_RENAME, "Give a kept recording another name", r#"{"recording":"string","name":"string"}"#, r#"{"name":"string"}"#, r#"{"recording":"1","name":"Before the change"}"#),
    def(
        m::PROFILER_DELETE,
        "Delete a kept recording and its file. One opened from another folder is only forgotten",
        r#"{"recording":"string"}"#,
        r#"{"deleted":"string"}"#,
        r#"{"recording":"1"}"#,
    ),
    def(
        m::PROFILER_GO,
        "Go to an object a costly call was given (`object_a` or `object_b` of a call in profiler.frame): the World shows it where the game has it, or `tag` opens the tag it was made from. The game is asked at the next frame; the status bar says why when it leads nowhere. REFUSED with no game",
        r#"{"object":"string","tag?":"boolean"}"#,
        r#"{"asked":"boolean"}"#,
        r#"{"object":"0xe3d00161"}"#,
    ),
];

pub struct ProfilerApi;

/// Whether `method` changes no package and no document.
pub(super) fn reads(method: &str) -> bool {
    method.starts_with("profiler.")
}

impl Provider for ProfilerApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        reads(method).then(|| run(app, method, &P(params)))
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

/// A switch that need not be given.
fn flag(p: &P, key: &str) -> Result<Option<bool>, agent_proto::RpcError> {
    match p.0.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => p.bool(key).map(Some),
    }
}

fn kind(p: &P) -> Result<Option<Kind>, agent_proto::RpcError> {
    let Some(id) = p.opt_str("by")? else { return Ok(None) };
    Kind::parse(id).map(Some).ok_or_else(|| invalid("by is part, system, step, call, stage or crate"))
}

/// The recording `id` names, which has to be one of the list.
fn shown(p: &Profiler, id: &str) -> Result<Shown, agent_proto::RpcError> {
    if id == LIVE {
        return Ok(Shown::Live);
    }
    p.files.entry(id).map(|e| Shown::Kept(e.id.clone())).ok_or_else(|| invalid(format!("no recording {id} (profiler.recordings lists them)")))
}

fn needs_game(p: &Profiler) -> Result<(), agent_proto::RpcError> {
    if p.paired() { Ok(()) } else { Err(refused("no game is running (game.status says why)")) }
}

fn costs(told: &Told) -> Value {
    let row = |b: &perf_recording::costs::Beside| {
        let c = &b.cost;
        json!({"name": c.name, "of": c.of, "does": c.does, "ms": c.mean, "longest_ms": c.worst, "longest_frame": c.worst_at, "waits": c.waits, "was_ms": b.was, "change_ms": b.change()})
    };
    told.costs.iter().map(row).collect()
}

fn status(app: &mut App) -> Value {
    let now = Instant::now();
    let told = app.profiler.told();
    let p = &app.profiler;
    let trouble: serde_json::Map<String, Value> = [("frames", Reader::Frames), ("gpu", Reader::Gpu), ("totals", Reader::Moment), ("drawing", Reader::Drawing)]
        .into_iter()
        .filter_map(|(name, what)| Some((name.to_owned(), json!(p.trouble(what)?))))
        .collect();
    let beside: Vec<Value> = p.beside.iter().map(|b| json!({"name": b.name, "frame_ms": b.frame_ms, "fps": b.fps, "cpu_percent": b.cpu, "bytes": b.bytes})).collect();
    json!({
        "paired": p.paired(),
        "reading": p.paired() && p.wants(now),
        "held": p.held(),
        "recording_s": p.recording(now).map(|t| t.as_secs()),
        "sample": p.sample,
        "shown": match &p.shown { Shown::Live => LIVE, Shown::Kept(id) => id.as_str() },
        "against": told.key.against,
        "loading": p.showing().is_none(),
        "view": p.view.id(),
        "by": p.list().id(),
        "line_fps": p.line.fps(),
        "frame": p.picked,
        "map": p.showing().and_then(Recording::map),
        "build": p.showing().and_then(|r| r.build.as_deref()),
        "spread": told.spread,
        "was": told.was,
        "gpu": told.gpu,
        "over": told.over,
        "missed": told.missed,
        "trouble": trouble,
        "beside": beside,
    })
}

fn show(app: &mut App, p: &P) -> Reply {
    // Every param is checked before any of them acts; only whether there is
    // a hitch that way is not known until the recording shows.
    let recording = p.opt_str("recording")?.map(|id| shown(&app.profiler, id)).transpose()?;
    let against = match p.opt_str("against")? {
        None => None,
        Some("good") => Some(Against::Good),
        Some("nothing") => Some(Against::Nothing),
        Some(id) => match shown(&app.profiler, id)? {
            Shown::Kept(id) => Some(Against::Kept(id)),
            Shown::Live => return Err(invalid("against is a kept recording, good or nothing")),
        },
    };
    let view = p.opt_str("view")?.map(|v| View::parse(v).ok_or_else(|| invalid("view is frames, drawing or memory"))).transpose()?;
    let by = kind(p)?;
    let line = p.opt_u64("line_fps")?.map(|f| Line::of_fps(f).ok_or_else(|| invalid("line_fps is 30, 60 or 120"))).transpose()?;
    let lets_go = p.0.get("frame").is_some_and(Value::is_null);
    let frame = if lets_go { None } else { p.opt_u64("frame")? };
    let back = match p.opt_str("hitch")? {
        None => None,
        Some("next") => Some(false),
        Some("previous") => Some(true),
        Some(_) => return Err(invalid("hitch is next or previous")),
    };
    if back.is_some() && frame.is_some() {
        return Err(invalid("give one of frame or hitch"));
    }
    let (hold, sample, page) = (flag(p, "hold")?, flag(p, "sample")?, flag(p, "page")?);

    let p = &mut app.profiler;
    if let Some(n) = frame {
        let of = match recording.as_ref().unwrap_or(&p.shown) {
            Shown::Live => Some(p.live()),
            Shown::Kept(id) => p.files.get(id),
        };
        if of.is_none_or(|r| r.frame(n).is_none()) {
            return Err(refused(format!("the recording has no frame {n}, or is not read yet (profiler.status: `loading`)")));
        }
    }
    if let Some(what) = recording {
        p.show(what);
    }
    if let Some(what) = against {
        p.hold_against(what);
    }
    p.view = view.unwrap_or(p.view);
    p.kind = by.or(p.kind);
    p.line = line.unwrap_or(p.line);
    p.sample = sample.unwrap_or(p.sample);
    if let Some(on) = hold {
        p.hold(on);
    }
    if lets_go || frame.is_some() {
        p.pick(frame);
    }
    if let Some(back) = back {
        let n = p.next_hitch(back).ok_or_else(|| refused("no hitch that way"))?;
        p.pick(Some(n));
    }
    if page == Some(true) {
        app.open_page("profiler").map_err(refused)?;
    }
    Ok(status(app))
}

fn frames(app: &mut App, p: &P) -> Reply {
    let limit = p.opt_usize("limit")?.unwrap_or(FRAMES);
    let gpu = flag(p, "gpu")?.unwrap_or(false);
    let told = app.profiler.told();
    let r = here(&app.profiler)?;
    if gpu {
        let from = r.gpu.len().saturating_sub(limit);
        let list: Vec<Value> = r.gpu[from..].iter().map(|f| json!({"frame": f.number, "ms": f.ms, "stages": f.stages})).collect();
        return Ok(json!({"total": r.gpu.len(), "frames": list}));
    }
    let hitch = |n: u64| told.hitches.iter().any(|h| h.frame.number == n);
    let from = r.frames.len().saturating_sub(limit);
    let row = |f: &perf_recording::Frame| json!({"frame": f.number, "ms": f.ms, "busy_ms": f.busy_ms, "map": f.map, "tick": f.tick, "hitch": hitch(f.number), "causes": f.causes});
    let list: Vec<Value> = r.frames[from..].iter().map(row).collect();
    Ok(json!({"total": r.frames.len(), "frames": list}))
}

/// The shown recording, once it is read.
fn here(p: &Profiler) -> Result<&Recording, agent_proto::RpcError> {
    p.showing().ok_or_else(|| refused("the recording is still being read: ask again"))
}

fn frame(app: &App, p: &P) -> Reply {
    let n = p.opt_u64("frame")?.ok_or_else(|| invalid("frame is a frame's number"))?;
    let r = here(&app.profiler)?;
    let (Some(f), Some(laid)) = (r.frame(n), r.laid(n)) else {
        return Err(refused(format!("the shown recording has no frame {n} (profiler.frames lists them)")));
    };
    let bar = |b: &perf_recording::bars::Bar| json!({"name": b.name, "does": b.does, "from_ms": b.from, "ms": b.ms, "waits": b.waits});
    let rows: Vec<Value> = laid
        .rows
        .iter()
        .map(|r| json!({"name": r.name, "thread": r.lane.words(), "depth": r.depth, "bars": r.bars.iter().map(bar).collect::<Vec<_>>()}))
        .collect();
    Ok(json!({"frame": f, "rows": rows, "length_ms": laid.length, "placed": laid.placed}))
}

fn compare(app: &mut App, p: &P) -> Reply {
    let (a, b) = (shown(&app.profiler, p.str("recording")?)?, shown(&app.profiler, p.str("against")?)?);
    let kind = kind(p)?.unwrap_or(Kind::Part);
    let p = &mut app.profiler;
    let mut failed = None;
    for id in [&a, &b].into_iter().filter_map(|s| if let Shown::Kept(id) = s { Some(id) } else { None }) {
        if p.files.failed(id) {
            failed = Some(id.clone());
            p.files.again(id);
        } else {
            p.files.load(id);
        }
    }
    if let Some(id) = failed {
        return Err(refused(format!("recording {id} could not be read (the log says why)")));
    }
    let of = |s: &Shown| match s {
        Shown::Live => Some(p.live()),
        Shown::Kept(id) => p.files.get(id),
    };
    let (Some(now), Some(then)) = (of(&a), of(&b)) else { return Ok(json!({"loading": true})) };
    let told = Told::of(now, Some(then), Key { kind: Some(kind), line: p.line, ..Key::default() });
    Ok(json!({"loading": false, "spread": told.spread, "was": told.was, "costs": costs(&told), "lacks": told.lacks}))
}

fn run(app: &mut App, method: &str, p: &P) -> Reply {
    let now = Instant::now();
    match method {
        m::PROFILER_STATUS => Ok(status(app)),
        m::PROFILER_SHOW => show(app, p),
        m::PROFILER_WATCH => {
            let seconds = p.opt_u64("seconds")?.filter(|s| *s <= LONGEST_S).ok_or_else(|| invalid("seconds is 0 to 600"))?;
            needs_game(&app.profiler)?;
            app.profiler.watch(now, Duration::from_secs(seconds));
            Ok(json!({"seconds": seconds}))
        }
        m::PROFILER_FRAMES => frames(app, p),
        m::PROFILER_FRAME => frame(app, p),
        m::PROFILER_COSTS => {
            let by = kind(p)?;
            let was = app.profiler.kind;
            app.profiler.kind = by.or(was);
            let list = app.profiler.list();
            let told = app.profiler.told();
            app.profiler.kind = was;
            here(&app.profiler)?;
            Ok(json!({"by": list.id(), "costs": costs(&told), "lacks": told.lacks}))
        }
        m::PROFILER_HITCHES => {
            if flag(p, "clear")? == Some(true) {
                app.profiler.clear_hitches();
            }
            let row = |h: perf_recording::Hitch| json!({"frame": h.frame, "usual_ms": h.usual_ms, "at": h.at});
            Ok(json!({"hitches": app.profiler.hitches().into_iter().map(row).collect::<Vec<_>>()}))
        }
        m::PROFILER_DRAWING => {
            if flag(p, "look")? == Some(true) {
                needs_game(&app.profiler)?;
                app.profiler.show(Shown::Live);
                app.profiler.look_at_drawing();
            }
            let asked = app.profiler.asks_drawing();
            Ok(json!({"drawing": here(&app.profiler)?.drawing, "asked": asked}))
        }
        m::PROFILER_MEMORY => {
            let r = here(&app.profiler)?;
            Ok(json!({"memory": r.memory, "census": r.census, "targets": r.targets, "threads": r.threads, "cpu": r.cpu}))
        }
        m::PROFILER_RECORD => {
            let sample = flag(p, "sample")?;
            app.profiler.sample = sample.unwrap_or(app.profiler.sample);
            app.profiler.record(now).map_err(refused)?;
            Ok(json!({"recording": true}))
        }
        m::PROFILER_STOP => Ok(json!({"id": app.profiler.stop().map_err(refused)?})),
        m::PROFILER_KEEP => Ok(json!({"id": app.profiler.keep_last().map_err(refused)?})),
        m::PROFILER_RECORDINGS => {
            let files = &app.profiler.files;
            let row = |e: &crate::app::profiler::Entry| {
                let mut v = json!(e.head);
                (v["id"], v["path"], v["good"], v["elsewhere"]) = (json!(e.id), json!(e.path), json!(files.is_good(&e.id)), json!(e.elsewhere()));
                v
            };
            Ok(json!({"recordings": files.list().iter().map(row).collect::<Vec<_>>()}))
        }
        m::PROFILER_OPEN => {
            let path = Path::new(p.str("path")?);
            if !path.is_absolute() {
                return Err(invalid("path is absolute"));
            }
            if !path.exists() {
                return Err(invalid(format!("{} is not there", path.display())));
            }
            let id = app.profiler.files.open_elsewhere(path);
            app.profiler.show(Shown::Kept(id.clone()));
            Ok(json!({"id": id}))
        }
        m::PROFILER_COMPARE => compare(app, p),
        m::PROFILER_GOOD => {
            let good = flag(p, "good")?.unwrap_or(true);
            if let Some(id) = p.opt_str("recording")? {
                let what = shown(&app.profiler, id)?;
                app.profiler.show(what);
            }
            here(&app.profiler)?;
            app.profiler.mark_good(good).map_err(refused)?;
            Ok(json!({"good": good}))
        }
        m::PROFILER_RENAME => {
            let (id, name) = (p.str("recording")?, p.str("name")?);
            app.profiler.files.rename(id, name).map_err(refused)?;
            Ok(json!({"name": name.trim()}))
        }
        m::PROFILER_DELETE => {
            let id = p.str("recording")?;
            app.profiler.delete(id).map_err(refused)?;
            Ok(json!({"deleted": id}))
        }
        m::PROFILER_GO => {
            let object = p.str("object")?.to_owned();
            let tag = flag(p, "tag")?.unwrap_or(false);
            needs_game(&app.profiler)?;
            app.profiler.jump = Some(Jump { object, tag });
            Ok(json!({"asked": true}))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// A game of three frames, and a recording of it with the id `1`: what the
/// examples are run on.
#[cfg(test)]
pub(super) fn test_setup(app: &mut App, dir: &Path, method: &str) {
    use crate::app::profiler::Said;
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::fs::write(dir.join("out/frames.csv"), "frame,total_us,cpu_us\n1,8000,4000\n2,9000,4000\n").unwrap();
    let p = &mut app.profiler;
    // A folder of its method's: the thread of the app before this one may
    // still be writing its recording at the same path.
    p.open_files(dir.join(format!("profiler-{method}")));
    p.follow(Some(1));
    let spikes: Vec<Value> = (1..=3).map(|n| json!({"present": n, "ms": 8.0, "map": "example", "phases": {"cpu": 5.0, "encode": 2.0}})).collect();
    let window = json!({"frames": 3, "spikes": spikes});
    let mut kept = Recording { name: "Kept".into(), ended: 1, ..Recording::default() };
    kept.take_capture(&window);
    p.files.add(kept);
    if method == m::PROFILER_STOP {
        p.record(Instant::now()).unwrap();
    }
    p.take(Said::Frames(window));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::play::testing::Temp;

    fn set(name: &str) -> (Temp, App, Api) {
        let t = Temp::new(name);
        let mut app = App::new();
        test_setup(&mut app, &t.0, "");
        (t, app, Api::new())
    }

    #[test]
    fn show_changes_nothing_when_any_of_it_is_wrong() {
        let (_t, mut app, mut api) = set("profiler-show");
        for bad in [
            json!({"view": "memory", "by": "tag"}),
            json!({"view": "memory", "line_fps": 59}),
            json!({"view": "memory", "recording": "9"}),
            json!({"view": "memory", "against": "live"}),
            json!({"view": "memory", "frame": 1, "hitch": "next"}),
        ] {
            assert_eq!(api.call(&mut app, m::PROFILER_SHOW, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
        assert_eq!(api.call(&mut app, m::PROFILER_SHOW, json!({"view": "memory", "frame": 99})).unwrap_err().code, code::REFUSED);
        assert_eq!(app.profiler.view, View::Frames);
        let v = api.call(&mut app, m::PROFILER_SHOW, json!({"view": "memory", "frame": 2, "hold": true})).unwrap();
        assert_eq!((&v["view"], &v["frame"], &v["held"]), (&json!("memory"), &json!(2), &json!(true)));
        let v = api.call(&mut app, m::PROFILER_SHOW, json!({"frame": null})).unwrap();
        assert_eq!(v["frame"], Value::Null);
    }

    #[test]
    fn two_recordings_are_compared_and_the_page_stays() {
        let (_t, mut app, mut api) = set("profiler-compare");
        let v = api.call(&mut app, m::PROFILER_COMPARE, json!({"recording": "live", "against": "1"})).unwrap();
        assert_eq!((&v["loading"], &v["costs"][0]["change_ms"]), (&json!(false), &json!(0.0)));
        assert_eq!(app.profiler.shown, Shown::Live);
        let costs = api.call(&mut app, m::PROFILER_COSTS, json!({"by": "stage"})).unwrap();
        assert!(costs["lacks"].is_string(), "none, and why");
        assert_eq!(app.profiler.kind, None, "the page's own list is as it was");
    }

    #[test]
    fn a_look_is_asked_for_until_it_came_or_failed() {
        use crate::app::profiler::Said;
        let (_t, mut app, mut api) = set("profiler-look");
        let v = api.call(&mut app, m::PROFILER_DRAWING, json!({"look": true})).unwrap();
        assert_eq!((&v["asked"], &v["drawing"]), (&json!(true), &Value::Null));
        assert!(app.profiler.take_drawing_ask(), "the reader takes it");
        assert_eq!(api.call(&mut app, m::PROFILER_DRAWING, json!({})).unwrap()["asked"], true, "the game has not answered");
        app.profiler.take(Said::Failed { what: Reader::Drawing, why: "nothing is drawn".into() });
        assert_eq!(api.call(&mut app, m::PROFILER_DRAWING, json!({})).unwrap()["asked"], false);
        let status = api.call(&mut app, m::PROFILER_STATUS, json!({})).unwrap();
        assert_eq!(status["trouble"]["drawing"], "nothing is drawn");
    }

    #[test]
    fn what_needs_a_game_says_there_is_none() {
        let (_t, mut app, mut api) = set("profiler-none");
        app.profiler.follow(None);
        for (method, params) in [
            (m::PROFILER_WATCH, json!({"seconds": 5})),
            (m::PROFILER_RECORD, json!({})),
            (m::PROFILER_DRAWING, json!({"look": true})),
            (m::PROFILER_GO, json!({"object": "0xe3d00161"})),
        ] {
            assert_eq!(api.call(&mut app, method, params).unwrap_err().code, code::REFUSED, "{method}");
        }
        assert!(api.call(&mut app, m::PROFILER_FRAMES, json!({})).is_ok(), "the last game's strip stays");
    }
}
