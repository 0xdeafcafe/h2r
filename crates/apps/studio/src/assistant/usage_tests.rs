//! The plans of the programs, from lines like theirs. No test here starts a
//! real one.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::connect::SIGNED_IN;
use super::*;

const CLAUDE: Choice = Choice::ALL[0];
const OPENAI: Choice = Choice::ALL[1];
const RUSH: Choice = Choice::ALL[2];
/// 1 January 2027, 02:00 at Greenwich.
const NEW_YEAR: u64 = 1_798_768_800;

/// What `claude -p /usage` prints, with `report` in it.
fn printed(report: Value) -> String {
    let lines = [
        json!({"type": "system", "subtype": "init", "tools": []}),
        json!({"type": "assistant", "message": {"content": []}, "usage_report": report}),
        json!({"type": "result", "subtype": "success", "is_error": false}),
    ];
    lines.map(|l| l.to_string()).join("\n")
}

fn week(percent: f64) -> Meter {
    Meter::new(Span::Minutes(WEEK), None, percent, None)
}

fn read(usages: &mut Usages, choice: Choice, machine: &Machine) -> Usage {
    let ready = Standing::Ready(SIGNED_IN);
    let began = Instant::now();
    loop {
        usages.poll();
        let usage = usages.of(choice, &ready, machine, Path::new("/nowhere"));
        if usage.state != State::Looking {
            return usage;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_limits_of_a_claude_plan_are_read_as_they_are_listed() {
    let limits = json!([
        {"kind": "session", "group": "session", "percent": 23, "resets_at": "2027-01-01T02:00:00+00:00", "scope": null, "severity": "normal", "is_active": false},
        {"kind": "weekly_all", "group": "weekly", "percent": 84, "resets_at": "2027-01-01T03:00:00.5+01:00", "scope": null, "severity": "warning", "is_active": true},
        {"kind": "weekly_scoped", "group": "weekly", "percent": 20, "resets_at": null, "scope": {"model": {"display_name": "Fable"}}, "severity": "normal", "is_active": false},
        {"kind": "cinder_cove", "group": "other", "percent": 1, "severity": "normal"},
    ]);
    let all = claude(&printed(json!({"rate_limits": {"limits": limits}}))).unwrap();
    let names: Vec<_> = all.iter().map(|m| (m.name(), m.share(), m.level)).collect();
    let of = |name: &str, share: &str, level| (name.to_owned(), share.to_owned(), level);
    let want =
        [of("5 hours", "23%", Level::Fine), of("This week", "84%", Level::High), of("Week, Fable", "20%", Level::Fine), of("Cinder cove", "1%", Level::Fine)];
    assert_eq!(names, want);
    assert_eq!(all.iter().map(|m| m.resets).collect::<Vec<_>>(), [Some(NEW_YEAR), Some(NEW_YEAR), None, None]);
    let usage = Usage { meters: all, at: Some(1), state: State::Read };
    assert_eq!(usage.lead().unwrap().words(), "84% of this week");
    assert!(usage.used_up().is_none());
}

#[test]
fn a_plan_that_says_nothing_says_why() {
    let why = |out: &str| claude(out).unwrap_err();
    assert_eq!(why(&printed(json!({"rate_limits": null}))), "Claude Code could not get the limits of your plan");
    assert_eq!(why(&printed(json!({"rate_limits": {"limits": []}}))), "Your Claude plan has no limits to show");
    let old = why("{\"type\":\"result\",\"result\":\"Unknown command: /usage for sam@example.com\"}\nnot json");
    assert_eq!(old, "Claude Code did not say how much is used. An update to it may help", "and what it did say is not quoted");
}

#[test]
fn the_limit_that_stops_everything_leads_and_that_of_one_model_does_not() {
    let fable = Meter::new(Span::Minutes(WEEK), Some("Fable".into()), 100.0, None);
    let hours = Meter { leads: true, ..Meter::new(Span::Minutes(FIVE_HOURS), None, 40.0, None) };
    let mut usage = Usage { meters: vec![hours, week(62.0), fable], ..Usage::default() };
    assert_eq!(usage.lead().unwrap().words(), "40% of 5 hours", "the one the program shows");
    assert!(usage.used_up().is_none());
    usage.meters[1] = week(100.0);
    assert_eq!(usage.used_up().unwrap().used_up(), "Week used up");
    assert_eq!(week(99.7).share(), "99%");
    assert!(!week(99.7).is_used_up());
}

#[test]
fn the_limits_of_a_codex_plan_are_its_own_and_then_those_of_a_model() {
    let main = json!({
        "limitId": "codex", "limitName": null, "planType": "pro",
        "primary": {"usedPercent": 5, "windowDurationMins": 300, "resetsAt": NEW_YEAR},
        "secondary": {"usedPercent": 15, "windowDurationMins": 10_080, "resetsAt": NEW_YEAR},
    });
    let spark = json!({"limitId": "spark", "limitName": "Spark", "primary": {"usedPercent": 1, "windowDurationMins": 2_880}, "secondary": null});
    let all = codex(&json!({"rateLimits": main, "rateLimitsByLimitId": {"codex": main, "spark": spark}})).unwrap();
    assert_eq!(all.iter().map(Meter::name).collect::<Vec<_>>(), ["5 hours", "This week", "2 days, Spark"]);
    assert_eq!(all[1].resets, Some(NEW_YEAR));
    assert!(codex(&json!({"rateLimits": {"primary": null, "secondary": null}})).is_err());
}

/// An app server that answers what it is asked, and says other things
/// between.
struct Server {
    says: VecDeque<Value>,
    told: Arc<Mutex<Vec<Value>>>,
    limits: Value,
}

impl Pipe for Server {
    fn write(&mut self, line: &str) -> Result<(), String> {
        let line: Value = serde_json::from_str(line).unwrap();
        match line["method"].as_str() {
            Some("initialize") => self.says.push_back(json!({"id": line["id"], "result": {}})),
            Some("account/rateLimits/read") => {
                self.says.push_back(json!({"method": "configWarning", "params": {}}));
                self.says.push_back(json!({"id": line["id"], "method": "item/tool/call", "params": {}}));
                let mut answer = self.limits.clone();
                answer["id"] = line["id"].clone();
                self.says.push_back(answer);
            }
            _ => {}
        }
        self.told.lock().unwrap().push(line);
        Ok(())
    }
    fn read(&mut self) -> Option<Came> {
        Some(self.says.pop_front().map_or_else(|| Came::End(String::new()), |l| Came::Line(l.to_string())))
    }
    fn interrupt(&mut self) {}
}

fn server(limits: Value) -> (Starter, Arc<Mutex<Vec<Value>>>) {
    let told = Arc::new(Mutex::new(Vec::new()));
    let theirs = told.clone();
    let start: Starter = Arc::new(move |start: &Start| {
        assert_eq!(start.args, ["app-server"]);
        Ok(Box::new(Server { says: VecDeque::new(), told: theirs.clone(), limits: limits.clone() }) as Box<dyn Pipe>)
    });
    (start, told)
}

#[test]
fn codex_is_asked_for_its_limits_and_for_nothing_else() {
    let ask = |start: &Starter| ask_codex(start, Path::new("/apps/codex"), Path::new("/nowhere"));
    let (start, told) = server(json!({"result": {"rateLimits": {"primary": {"usedPercent": 15, "windowDurationMins": 10_080}}}}));
    assert_eq!(ask(&start).unwrap()[0].words(), "15% of this week");
    let methods: Vec<_> = told.lock().unwrap().iter().map(|l| l["method"].as_str().unwrap().to_owned()).collect();
    assert_eq!(methods, ["initialize", "initialized", "account/rateLimits/read"]);
    let (start, _) = server(json!({"error": {"code": -32600, "message": "no plan for sam@example.com"}}));
    assert_eq!(ask(&start).unwrap_err(), "Codex could not get the limits of your plan");
    let gone: Starter = Arc::new(|_: &Start| Err("no such file".to_owned()));
    assert_eq!(ask(&gone).unwrap_err(), "Codex did not start");
}

#[test]
fn a_key_and_this_computer_have_no_plan() {
    let why = |choice, standing| no_plan(choice, &standing);
    assert_eq!(why(OPENAI, Standing::Ready(KEYED)).unwrap(), "A key has no plan to use up. OpenAI bills what you make with it.");
    assert_eq!(why(CLAUDE, Standing::Ready(KEYED)).unwrap(), "A key has no plan to use up. Anthropic bills what you make with it.");
    assert_eq!(why(Choice::OLLAMA, Standing::Ready(HERE)).unwrap(), "Runs here, with nothing to use up.");
    assert!(why(RUSH, Standing::Ready(SIGNED_IN)).is_some());
    assert_eq!(why(CLAUDE, Standing::Ready(SIGNED_IN)), None);
}

#[test]
fn a_plan_is_asked_once_and_again_after_an_answer() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let machine = Machine {
        usage: Arc::new(move |_, program, _| {
            assert_eq!(program, PathBuf::from("/apps/claude"));
            match count.fetch_add(1, Ordering::Relaxed) {
                2 => Err("Claude Code did not start".to_owned()),
                n => Ok(vec![week(10.0 * (n + 1) as f64)]),
            }
        }),
        ..Machine::signed_in_stand_in()
    };
    let mut usages = Usages::default();
    let nobody = usages.of(CLAUDE, &Standing::SignedOut, &machine, Path::new("/nowhere"));
    assert!(matches!(nobody.state, State::Not(_)) && nobody.meters.is_empty());
    assert_eq!(asked.load(Ordering::Relaxed), 0, "nothing is asked of one that is not connected");
    for _ in 0..3 {
        assert_eq!(read(&mut usages, CLAUDE, &machine).meters, [week(10.0)]);
    }
    assert_eq!(asked.load(Ordering::Relaxed), 1);

    // An answer ended, but the last look was only now.
    usages.moved(CLAUDE);
    assert_eq!(read(&mut usages, CLAUDE, &machine).meters, [week(10.0)]);
    let Some(earlier) = Instant::now().checked_sub(SOON * 2) else { return };
    usages.known.get_mut(&CLAUDE).unwrap().asked = earlier;
    assert_eq!(read(&mut usages, CLAUDE, &machine).meters, [week(20.0)]);

    // One that fails says why, and what was read before stays.
    usages.again(CLAUDE);
    let failed = read(&mut usages, CLAUDE, &machine);
    assert_eq!(failed.state, State::Not("Claude Code did not start".to_owned()));
    assert_eq!(failed.meters, [week(20.0)]);
    assert_eq!(asked.load(Ordering::Relaxed), 3);
}

#[test]
fn what_codex_says_during_an_answer_moves_the_limit_it_names() {
    let mut usages = Usages::default();
    usages.heard(OPENAI, vec![week(50.0)]);
    assert!(usages.known.is_empty(), "one limit would pass for all there are");
    let hours = Meter::new(Span::Minutes(FIVE_HOURS), None, 5.0, Some(NEW_YEAR));
    usages.came(OPENAI, Ok(vec![hours.clone(), Meter { resets: Some(NEW_YEAR), ..week(15.0) }]));
    usages.heard(OPENAI, codex_limit(&json!({"primary": {"usedPercent": 16, "windowDurationMins": 10_080}, "secondary": null})));
    assert_eq!(usages.known[&OPENAI].usage.meters, [hours, Meter { resets: Some(NEW_YEAR), ..week(16.0) }]);
}

#[test]
fn a_time_to_come_is_said_with_its_day_unless_it_is_today() {
    const NOON: u64 = 1_798_804_800;
    assert!(dates::coming(NOON, NOON - 3 * 86_400).starts_with("Fri 1 Jan, "));
    assert!(dates::coming(NOON, NOON).starts_with("at "));
    assert_eq!(dates::from_iso("2027-01-01T02:00:00Z"), Some(NEW_YEAR));
    assert_eq!(dates::from_iso("2026-12-31T21:30:00-04:30"), Some(NEW_YEAR));
    assert!(["", "tomorrow", "2027-13-01T02:00:00Z", "2027-01-01T02:00:00"].iter().all(|t| dates::from_iso(t).is_none()));
}
