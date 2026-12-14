//! The replay page for a Director run (`director.replay`;
//! docs/apps/studio/director.md, "Replay").
//!
//! One self-contained HTML file from a `director-trace/1` JSONL: the game's
//! video on the left (a scrubber when there is none), what the Director
//! saw, said, called and got back on the right, in step with the video.
//! The trace is embedded as JSON in `replay/page.html`; the video is
//! referenced by a path. [`page`] is pure: no file is read or written here.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

/// Game ticks a second.
const TICKS_PER_S: i64 = 30;

/// The page template: `__TITLE__` is the run id, `__DATA__` the embedded JSON.
const PAGE: &str = include_str!("replay/page.html");

/// The run's video, as the page refers to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Video {
    /// The video's path as the page should load it (relative to the page);
    /// the page percent-encodes it.
    pub href: String,
    /// One `(frame, tick)` a video frame; wins over `start_tick`.
    pub frames: Option<Vec<(u32, u32)>>,
    /// The game tick of the video's first frame (default the first `obs` tick).
    pub start_tick: Option<u32>,
    /// Video frames a second (default 30).
    pub fps: Option<f32>,
}

/// A page and what it holds.
#[derive(Debug)]
pub struct Replay {
    pub html: String,
    pub cards: usize,
    pub decisions: usize,
}

/// The replay page for `trace` (the text of a run's JSONL file).
pub fn page(trace: &str, video: Option<&Video>) -> Result<String, String> {
    render(trace, video).map(|r| r.html)
}

/// [`page`], with the counts the method reports.
pub fn render(trace: &str, video: Option<&Video>) -> Result<Replay, String> {
    let rows = read_rows(trace)?;
    let mut data = build(&rows)?;
    let ticks = data["ticks"].clone();
    let (video_json, frames_json) = match video {
        None => (Value::Null, Value::Null),
        Some(v) => {
            let fps = v.fps.filter(|f| *f != 0.0).map_or(TICKS_PER_S as f64, f32_num);
            let start = v.start_tick.map_or_else(|| ticks[0].clone(), Value::from);
            let video = json!({"src": quote(&v.href), "fps": num(fps), "start_tick": start});
            let frames = v.frames.as_ref().map_or(Value::Null, |f| {
                let mut f = f.clone();
                f.sort_unstable();
                Value::Array(f.into_iter().map(|(a, b)| json!([a, b])).collect())
            });
            (video, frames)
        }
    };
    data.insert("video".into(), video_json);
    data.insert("frames".into(), frames_json);
    let cards = data["cards"].as_array().map_or(0, Vec::len);
    let decisions = data["marks"].as_array().map_or(0, Vec::len);
    let title = data["header"]["run"].as_str().unwrap_or("").to_owned();
    let blob = serde_json::to_string(&Value::Object(data))
        .map_err(|e| e.to_string())?
        .replace("</", "<\\/")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let html = PAGE
        .replace("__TITLE__", &escape(&title))
        .replace("__DATA__", &blob);
    Ok(Replay { html, cards, decisions })
}

/// A row: its line number in the file and its object.
struct Row {
    line: usize,
    m: Map<String, Value>,
}

impl Row {
    fn kind(&self) -> &str {
        self.m.get("kind").and_then(Value::as_str).unwrap_or("")
    }

    /// A key the row must have.
    fn req(&self, k: &str) -> Result<&Value, String> {
        self.m
            .get(k)
            .ok_or_else(|| format!("line {}: a {} row has no `{k}`", self.line, self.kind()))
    }

    fn get(&self, k: &str) -> Value {
        self.m.get(k).cloned().unwrap_or(Value::Null)
    }

    fn f64(&self, k: &str) -> Result<f64, String> {
        self.req(k)?
            .as_f64()
            .ok_or_else(|| format!("line {}: `{k}` is not a number", self.line))
    }

    fn int(&self, k: &str) -> Result<i64, String> {
        self.f64(k).map(|x| x as i64)
    }

    fn str(&self, k: &str) -> Result<&str, String> {
        self.req(k)?
            .as_str()
            .ok_or_else(|| format!("line {}: `{k}` is not a string", self.line))
    }

    fn array(&self, k: &str) -> Result<&Vec<Value>, String> {
        self.req(k)?
            .as_array()
            .ok_or_else(|| format!("line {}: `{k}` is not a list", self.line))
    }
}

fn read_rows(trace: &str) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for (i, line) in trace.lines().enumerate() {
        let line_no = i + 1;
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let v: Value =
            serde_json::from_str(text).map_err(|e| format!("line {line_no}: not JSON: {e}"))?;
        let Value::Object(m) = v else {
            return Err(format!("line {line_no}: not a JSON object"));
        };
        if !m.get("kind").is_some_and(Value::is_string) {
            return Err(format!("line {line_no}: no `kind`"));
        }
        rows.push(Row { line: line_no, m });
    }
    Ok(rows)
}

/// A whole number as an integer, else a float.
fn num(x: f64) -> Value {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9e15 {
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

fn f32_num(x: f32) -> f64 {
    x.to_string().parse().unwrap_or(x as f64)
}

/// Python's truthiness, for the `a or b` the script leans on.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn or_else(v: Value, default: Value) -> Value {
    if truthy(&v) { v } else { default }
}

/// Run milliseconds to game ticks, through the obs rows (`t` seconds,
/// `tick`), with the game's 30 ticks a second beyond them.
struct Clock {
    pts: Vec<(f64, i64)>,
}

impl Clock {
    fn new(obs: &[&Row]) -> Result<Clock, String> {
        let mut pts = Vec::new();
        for o in obs {
            pts.push((o.f64("t")? * 1000.0, o.int("tick")?));
        }
        pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        Ok(Clock { pts })
    }

    fn tick(&self, ms: f64) -> i64 {
        let pts = &self.pts;
        let hz = TICKS_PER_S as f64;
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
            return (ms * hz / 1000.0) as i64;
        };
        if ms <= first.0 {
            return first.1 - ((first.0 - ms) * hz / 1000.0) as i64;
        }
        if ms >= last.0 {
            return last.1 + ((ms - last.0) * hz / 1000.0) as i64;
        }
        let (mut lo, mut hi) = (0, pts.len() - 1);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if pts[mid].0 <= ms {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let ((m0, t0), (m1, t1)) = (pts[lo], pts[hi]);
        (t0 as f64 + (t1 - t0) as f64 * (ms - m0) / (m1 - m0)) as i64
    }

    fn of(&self, r: &Row, k: &str) -> Result<i64, String> {
        Ok(self.tick(r.f64(k)?))
    }
}

/// The object under `k`, or an empty one.
fn sub(m: &Map<String, Value>, k: &str) -> Map<String, Value> {
    match m.get(k) {
        Some(Value::Object(o)) => o.clone(),
        _ => Map::new(),
    }
}

fn at(m: &Map<String, Value>, k: &str) -> Value {
    m.get(k).cloned().unwrap_or(Value::Null)
}

/// What the page needs of an observation: the pace line and a summary.
fn slim_obs(o: &Row) -> Result<Value, String> {
    let pace = sub(&o.m, "pace");
    let threat = sub(&o.m, "threat");
    let team = sub(&o.m, "team");
    let players: Vec<Value> = match o.m.get("players") {
        Some(Value::Array(ps)) => ps
            .iter()
            .map(|p| {
                let p = match p {
                    Value::Object(p) => p.clone(),
                    _ => Map::new(),
                };
                json!({
                    "id": at(&p, "id"),
                    "alive": at(&p, "alive"),
                    "hp": at(&p, "hp"),
                    "shield": at(&p, "shield"),
                    "zone": at(&p, "zone"),
                    "vehicle": at(&p, "vehicle"),
                })
            })
            .collect(),
        _ => Vec::new(),
    };
    Ok(json!({
        "t": o.req("t")?,
        "tick": o.req("tick")?,
        "phase": o.get("phase"),
        "wave": o.get("wave"),
        "round": o.get("round"),
        "now": at(&pace, "now"),
        "avg": at(&pace, "avg_30s"),
        "target": at(&pace, "target"),
        "live": at(&threat, "live"),
        "mine": at(&threat, "mine"),
        "engaging": at(&threat, "engaging"),
        "lives": at(&team, "lives"),
        "score": at(&team, "score"),
        "players": players,
        "events": or_else(o.get("events"), json!([])),
        "gaps": or_else(o.get("gaps"), json!([])),
    }))
}

/// Card kinds in the order cards of one tick sort.
fn order_of(kind: &str) -> u8 {
    match kind {
        "plan" => 0,
        "push" => 1,
        "words" => 2,
        "decision" => 3,
        "gate" => 4,
        "turn" => 5,
        "outcome" => 6,
        "reaction" => 7,
        "fallback" => 8,
        _ => 9,
    }
}

struct Card {
    key: f64,
    order: u8,
    json: Map<String, Value>,
}

/// A card: `body` first, then the kind, tick and order on top.
fn card(r: &Row, tick: Value, body: Map<String, Value>) -> Result<Card, String> {
    let key = tick
        .as_f64()
        .ok_or_else(|| format!("line {}: the tick is not a number", r.line))?;
    let order = order_of(r.kind());
    let mut json = body;
    json.insert("kind".into(), r.kind().into());
    json.insert("tick".into(), tick);
    json.insert("order".into(), order.into());
    Ok(Card { key, order, json })
}

fn body(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// A row's keys but `kind`, as a card's body.
fn rest(r: &Row) -> Map<String, Value> {
    r.m.iter()
        .filter(|(k, _)| k.as_str() != "kind")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// The data the page embeds: the run, the pace line and the cards.
fn build(rows: &[Row]) -> Result<Map<String, Value>, String> {
    let run = rows
        .iter()
        .find(|r| r.kind() == "run")
        .ok_or("no run row: not a director-trace/1 file")?;
    let obs: Vec<&Row> = rows.iter().filter(|r| r.kind() == "obs").collect();
    let clock = Clock::new(&obs)?;
    let mut obs_by_tick: HashMap<i64, Value> = HashMap::new();
    let mut pace = Vec::new();
    for o in &obs {
        let slim = slim_obs(o)?;
        obs_by_tick.insert(o.int("tick")?, slim.clone());
        pace.push(slim);
    }
    let mut ticks = Vec::new();
    for o in &obs {
        ticks.push(o.int("tick")?);
    }
    let last_tick = ticks.iter().copied().max().unwrap_or(0);
    let first_tick = ticks.iter().copied().min().unwrap_or(0);

    // Pushes first, so a decision can name its trigger.
    let mut pushes: HashMap<String, &Row> = HashMap::new();
    for r in rows.iter().filter(|r| r.kind() == "push") {
        pushes.insert(r.req("id")?.to_string(), r);
    }
    let mut applies: HashMap<String, HashMap<String, Value>> = HashMap::new();
    for r in rows.iter().filter(|r| r.kind() == "apply") {
        applies
            .entry(r.req("decision")?.to_string())
            .or_default()
            .insert(r.req("index")?.to_string(), r.req("applied")?.clone());
    }
    // The decisions by id (a later row replaces an earlier one, keeping the
    // earlier one's place), and the tick each was answered at.
    let mut decision_ids: Vec<String> = Vec::new();
    let mut decisions: HashMap<String, &Row> = HashMap::new();
    for r in rows.iter().filter(|r| r.kind() == "decision") {
        let id = r.req("id")?.to_string();
        if decisions.insert(id.clone(), r).is_none() {
            decision_ids.push(id);
        }
    }
    let mut decision_tick: HashMap<String, i64> = HashMap::new();
    for (id, r) in &decisions {
        decision_tick.insert(id.clone(), clock.of(r, "replied_ms")?);
    }

    let mut cards: Vec<Card> = Vec::new();
    for r in rows {
        match r.kind() {
            "plan" => {
                let p = match r.req("plan")? {
                    Value::Object(p) => p.clone(),
                    _ => return Err(format!("line {}: `plan` is not an object", r.line)),
                };
                cards.push(card(
                    r,
                    r.req("tick")?.clone(),
                    body(vec![
                        ("reason", r.req("reason")?.clone()),
                        ("id", at(&p, "id")),
                        ("note", at(&p, "note")),
                        ("target", at(&p, "pace_target")),
                        ("threat_points", at(&p, "threat_points")),
                        ("verbs", at(&p, "verbs")),
                    ]),
                )?);
            }
            "push" => {
                let obs = r
                    .req("tick")?
                    .as_f64()
                    .and_then(|t| obs_by_tick.get(&(t as i64)))
                    .cloned()
                    .unwrap_or(Value::Null);
                cards.push(card(
                    r,
                    r.req("tick")?.clone(),
                    body(vec![
                        ("id", r.req("id")?.clone()),
                        ("trigger", r.req("trigger")?.clone()),
                        ("mid_turn", r.req("mid_turn")?.clone()),
                        ("bytes", r.req("bytes")?.clone()),
                        ("obs", obs),
                    ]),
                )?);
            }
            "words" => {
                let mut items = or_else(r.get("items"), json!([]));
                let list = items
                    .as_array_mut()
                    .ok_or_else(|| format!("line {}: `items` is not a list", r.line))?;
                let tick = if let Some(first) = list.first() {
                    clock.tick(ms_of(first, r)?)
                } else {
                    match pushes.get(&r.req("push")?.to_string()) {
                        Some(p) => p.int("tick")?,
                        None => first_tick,
                    }
                };
                for it in list.iter_mut() {
                    let t = clock.tick(ms_of(it, r)?);
                    if let Value::Object(o) = it {
                        o.insert("tick".into(), t.into());
                    }
                }
                cards.push(card(
                    r,
                    tick.into(),
                    body(vec![
                        ("push", r.req("push")?.clone()),
                        ("items", items),
                        ("error", r.get("error")),
                    ]),
                )?);
            }
            "decision" => {
                let id = r.req("id")?.to_string();
                let tick = decision_tick[&id];
                let p = pushes.get(&r.get("push").to_string());
                let reply = sub(&r.m, "reply");
                let actions = reply
                    .get("actions")
                    .ok_or_else(|| format!("line {}: `reply` has no `actions`", r.line))?
                    .clone();
                let push_tick = match p {
                    Some(p) => p.req("tick")?.clone(),
                    None => Value::Null,
                };
                cards.push(card(
                    r,
                    tick.into(),
                    body(vec![
                        ("id", r.req("id")?.clone()),
                        ("source", r.req("source")?.clone()),
                        ("push", r.get("push")),
                        ("trigger", r.req("trigger")?.clone()),
                        ("latency_ms", r.req("latency_ms")?.clone()),
                        ("actions", actions),
                        ("why", at(&reply, "why")),
                        ("push_tick", push_tick),
                    ]),
                )?);
            }
            "gate" => {
                let key = r.req("decision")?.to_string();
                let tick = decision_tick.get(&key).copied().unwrap_or(last_tick);
                let ap = applies.get(&key);
                let mut vs = Vec::new();
                for v in r.array("verdicts")? {
                    let Value::Object(v) = v else {
                        return Err(format!("line {}: a verdict is not an object", r.line));
                    };
                    let mut applied = at(v, "applied");
                    if !truthy(&applied) {
                        let index = v
                            .get("index")
                            .ok_or_else(|| format!("line {}: a verdict has no `index`", r.line))?;
                        applied = ap
                            .and_then(|a| a.get(&index.to_string()))
                            .cloned()
                            .unwrap_or(Value::Null);
                    }
                    let mut v = v.clone();
                    v.insert("applied".into(), applied);
                    vs.push(Value::Object(v));
                }
                cards.push(card(
                    r,
                    tick.into(),
                    body(vec![("decision", r.req("decision")?.clone()), ("verdicts", vs.into())]),
                )?);
            }
            "turn" => cards.push(card(
                r,
                clock.of(r, "ended_ms")?.into(),
                body(vec![
                    ("push", r.req("push")?.clone()),
                    ("length_ms", r.req("length_ms")?.clone()),
                    ("acts", r.req("acts")?.clone()),
                    ("reply", r.req("reply")?.clone()),
                    ("interrupted", r.req("interrupted")?.clone()),
                ]),
            )?),
            "outcome" => {
                let base = decision_tick
                    .get(&r.req("decision")?.to_string())
                    .copied()
                    .unwrap_or(first_tick);
                let tick = num(base as f64 + r.f64("after_s")? * TICKS_PER_S as f64);
                cards.push(card(r, tick, rest(r))?);
            }
            "reaction" => {
                let base = decision_tick
                    .get(&r.req("decision")?.to_string())
                    .copied()
                    .unwrap_or(first_tick);
                cards.push(card(r, (base + 5 * TICKS_PER_S).into(), rest(r))?);
            }
            "fallback" => cards.push(card(
                r,
                r.req("tick")?.clone(),
                body(vec![("why", r.req("why")?.clone()), ("push", r.get("push"))]),
            )?),
            "score" => cards.push(card(r, (last_tick + 1).into(), rest(r))?),
            // run, obs, apply and session rows have no card of their own.
            _ => {}
        }
    }
    cards.sort_by(|a, b| a.key.total_cmp(&b.key).then(a.order.cmp(&b.order)));

    // An accepted verdict counts as applied only when it changed the game
    // (it carries what was applied, or an `apply` row does); an accepted
    // `wait` changes nothing and counts as waited.
    let mut applied = 0;
    let mut waited = 0;
    let mut refused = 0;
    for r in rows.iter().filter(|r| r.kind() == "gate") {
        let ap = applies.get(&r.req("decision")?.to_string());
        for v in r.array("verdicts")? {
            let Value::Object(v) = v else { continue };
            let changed = truthy(&at(v, "applied"))
                || v.get("index")
                    .is_some_and(|i| ap.is_some_and(|a| a.contains_key(&i.to_string())));
            match v.get("kind").and_then(Value::as_str) {
                Some("ok" | "clipped") if changed => applied += 1,
                Some("ok" | "clipped") => waited += 1,
                Some("refused" | "stale") => refused += 1,
                Some(_) => {}
                None => return Err("a gate verdict has no `kind`".into()),
            }
        }
    }
    let mut lat: Vec<f64> = Vec::new();
    for id in &decision_ids {
        let r = decisions[id];
        if r.str("source")? == "rush" {
            lat.push(r.f64("latency_ms")?);
        }
    }
    lat.sort_by(f64::total_cmp);
    let median = if lat.is_empty() {
        Value::Null
    } else {
        let m = lat.len() / 2;
        if lat.len() % 2 == 1 { num(lat[m]) } else { num((lat[m - 1] + lat[m]) / 2.0) }
    };
    let score = rows.iter().find(|r| r.kind() == "score");
    let seconds = match (score, obs.last()) {
        (Some(s), _) => s.req("seconds")?.clone(),
        (None, Some(o)) => o.req("t")?.clone(),
        (None, None) => 0.into(),
    };
    let turns = rows.iter().filter(|r| r.kind() == "turn").count();
    let mut marks = Vec::new();
    for id in &decision_ids {
        let d = decisions[id];
        let gate = rows
            .iter()
            .find(|r| r.kind() == "gate" && r.m.get("decision") == d.m.get("id"));
        let mut kinds: Vec<&str> = Vec::new();
        if let Some(g) = gate {
            for v in g.array("verdicts")? {
                kinds.push(v.get("kind").and_then(Value::as_str).unwrap_or(""));
            }
        }
        let bad = |k: &&str| matches!(*k, "refused" | "stale");
        let state = if kinds.is_empty() {
            "none"
        } else if kinds.iter().all(bad) {
            "refused"
        } else if kinds.iter().any(bad) {
            "mixed"
        } else {
            "ok"
        };
        marks.push(json!({
            "tick": decision_tick[id],
            "id": d.req("id")?,
            "source": d.req("source")?,
            "state": state,
        }));
    }
    let mut out = Map::new();
    out.insert("run".into(), Value::Object(run.m.clone()));
    out.insert(
        "header".into(),
        json!({
            "run": run.req("run")?,
            "agent": run.get("agent"),
            "model": run.get("model"),
            "effort": run.get("effort"),
            "session": run.get("session"),
            "source": run.req("source")?,
            "seconds": seconds,
            "turns": turns,
            "applied": applied,
            "waited": waited,
            "refused": refused,
            "median_latency_ms": median,
        }),
    );
    out.insert("pace".into(), pace.into());
    out.insert("marks".into(), marks.into());
    out.insert(
        "cards".into(),
        Value::Array(cards.into_iter().map(|c| Value::Object(c.json)).collect()),
    );
    out.insert("ticks".into(), json!([first_tick, last_tick]));
    Ok(out)
}

/// The `at_ms` of a words item.
fn ms_of(item: &Value, r: &Row) -> Result<f64, String> {
    item.get("at_ms")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("line {}: a words item has no numeric `at_ms`", r.line))
}

/// Percent-encodes a path as `urllib.parse.quote` does: letters, digits
/// and `_.-~/` stay.
fn quote(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
pub(crate) mod tests;
