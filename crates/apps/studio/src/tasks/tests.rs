use super::*;

fn dir() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("ick-task-").tempdir().unwrap()
}

fn job(name: &str) -> &'static Task {
    jobs::ALL.iter().find(|task| task.name == name).unwrap()
}

#[test]
fn the_tools_are_enough_for_every_job() {
    let mut wrong = Vec::new();
    for task in &jobs::ALL {
        let dir = dir();
        let went = run(task, dir.path(), task.play).unwrap();
        println!("{}", line(&went));
        assert!(went.wrong.is_some() || went.calls > 0 && went.bytes > 0, "{went:?}");
        wrong.extend(went.wrong.map(|why| format!("{}: {why}", task.name)));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn no_job_is_done_by_a_player_that_does_nothing() {
    for task in &jobs::ALL {
        let dir = dir();
        let went = run(task, dir.path(), |_| Ok("All of it is done.".into())).unwrap();
        assert!(went.wrong.is_some(), "{} asks for nothing", task.name);
        assert_eq!((went.calls, went.bytes), (0, 0), "looking at the level is not the player's");
    }
}

#[test]
fn a_right_answer_with_something_beside_it_is_not_done() {
    let dir = dir();
    let task = job("heavier-warthog");
    let went = run(task, dir.path(), |hands| {
        (task.play)(hands)?;
        hands.change("while I am here", json!([{"id": level::GHOST, "path": "turn_rate", "times": 2}]))?;
        Ok("I also made the Ghost turn quicker.".into())
    });
    let wrong = went.unwrap().wrong.unwrap();
    assert!(wrong.contains("also changed") && wrong.contains("ghost turn_rate"), "{wrong}");
}

#[test]
fn two_steps_are_not_one() {
    let dir = dir();
    let went = run(job("two-in-one-step"), dir.path(), |hands| {
        for (id, times) in [(level::GHOST, 1.1), (level::WARTHOG, 0.9)] {
            hands.change("a speed", json!([{"id": id, "path": "maximum_forward_speed", "times": times}]))?;
        }
        Ok("Done.".into())
    });
    assert!(went.unwrap().wrong.unwrap().contains("one Undo"));
}

#[test]
fn the_jobs_have_names_of_their_own_and_plain_words() {
    let names: BTreeSet<&str> = jobs::ALL.iter().map(|task| task.name).collect();
    assert_eq!(names.len(), 20);
    for task in &jobs::ALL {
        assert!(task.name.len() <= 24 && task.name.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{}", task.name);
        // The owner knows no ids: a player has to find them.
        assert!(!task.asks.contains(['\\', '[', '_']) && !task.asks.contains("0x"), "{}", task.asks);
    }
}

#[test]
fn numbers_are_the_same_when_they_are_near_enough() {
    assert!(alike(&json!([0.1f32, 2]), &json!([0.1, 2.0])));
    assert!(!alike(&json!(12), &json!(12.5)));
    assert!(!alike(&json!([1, 2]), &json!([1, 2, 3])));
    assert!(!alike(&json!(1), &json!("1")));
    assert!(alike(&Value::Null, &Value::Null));
}

#[test]
fn the_sum_counts_every_job() {
    let went = |name, wrong: Option<&str>| Went { name, wrong: wrong.map(str::to_owned), calls: 3, bytes: 500, failed: 1, took: Duration::from_millis(1500) };
    let all = [went("a", None), went("b", Some("it is not"))];
    let said = total(&all);
    assert!(said.starts_with("1 of 2 done, 6 calls (2 refused or failed), 1000 bytes read, 3.0 s."), "{said}");
    assert!(line(&all[1]).ends_with("\n    it is not"));
    let report = report(&all);
    assert_eq!((&report["done"], &report["of"], &report["tasks"][1]["wrong"]), (&json!(1), &json!(2), &json!("it is not")));
}

/// A player that is a program: it reads the words, calls nothing, and says
/// something. That it is judged at all is what is tried here.
#[cfg(unix)]
#[test]
fn an_outside_player_is_given_the_words_and_judged_by_what_it_did() {
    let words = |script: &str| ["sh", "-c", script].map(str::to_owned);
    let task = job("only-a-question");
    let play = |script: &str| {
        let dir = dir();
        run(task, dir.path(), |hands| outside::play(hands, dir.path(), task.asks, &words(script), Duration::from_secs(20))).unwrap()
    };
    let right = play("read asked; case \"$asked\" in *'spawn points'*) test -S \"$H2_STUDIO\" && echo '2 spawn points, 12 shots';; esac");
    assert_eq!(right.wrong, None);
    let gone = play("cat >/dev/null; exit 3");
    assert!(gone.wrong.unwrap().contains("ended with"));
}
