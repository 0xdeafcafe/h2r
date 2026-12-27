use super::doc::*;

fn invented() -> Cinematic {
    let mut c = Cinematic::new("The Arrival!", "example");
    c.points = vec![
        Point {
            name: "wide".into(),
            position: [0.0, 0.0, 2.0],
            orientation: [0.0; 3],
        },
        Point {
            name: "close".into(),
            position: [4.0, 0.0, 1.0],
            orientation: [3.0, 0.0, 0.0],
        },
    ];
    c.flags = vec![Flag {
        name: "anchor".into(),
        position: [10.0, 0.0, 0.0],
        facing: [std::f32::consts::FRAC_PI_2, 0.0],
    }];
    c.shots = vec![
        Shot::Cut {
            point: "wide".into(),
            ticks: 60,
            travel: 0,
        },
        Shot::Cut {
            point: "close".into(),
            ticks: 30,
            travel: 15,
        },
        Shot::Animation {
            source: "dolly.jma".into(),
            anchor: Some("anchor".into()),
            keys: (0..12)
                .map(|k| Key {
                    position: [k as f32, 0.0, 0.0],
                    orientation: [0.0; 3],
                })
                .collect(),
        },
    ];
    c.titles = vec![Title {
        name: "chapter".into(),
        text: "Arrival".into(),
        tick: 60,
        seconds: [0.5, 2.0, 0.5],
    }];
    c
}

#[test]
fn the_script_is_named_after_the_title() {
    assert_eq!(script_name("The Arrival!"), "the_arrival");
    assert_eq!(script_name("  3 ships  "), "cine_3_ships");
    assert_eq!(
        script_name("a very long title that goes on and on"),
        "a_very_long_title_that_g"
    );
    assert_eq!(
        Cinematic::new("The Arrival!", "example").source_path(),
        "cinematics/example/the_arrival.cine.yaml"
    );
}

#[test]
fn the_source_reads_back_to_the_same_document() {
    let c = invented();
    c.check().unwrap();
    let text = c.to_yaml();
    assert!(text.contains("kind: animation"), "{text}");
    assert_eq!(Cinematic::parse(&text).unwrap(), c);
    assert!(
        Cinematic::parse("format: 1\ntitle: x\nscript: x\nmap: m\nfov: 3\n").is_err(),
        "an unknown key"
    );
}

#[test]
fn it_compiles_to_a_cutscene_timed_shot_by_shot() {
    let c = invented();
    let out = c.compiled();
    assert_eq!(c.ticks(), 102);
    // The animation's twelve keys sampled at 0, 5, 10 and its last, 11.
    let samples: Vec<&str> = out.points[2..].iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        samples,
        [
            "the_arrival_2_0",
            "the_arrival_2_1",
            "the_arrival_2_2",
            "the_arrival_2_3"
        ]
    );
    assert_eq!(out.shot_of, [0, 1, 2, 2, 2, 2]);
    // Anchored: the flag's yaw turns +x into +y.
    let p = out.points[3].position;
    assert!(
        (p[0] - 10.0).abs() < 1e-5 && (p[1] - 5.0).abs() < 1e-5,
        "{p:?}"
    );
    let want = "(script static void the_arrival
    (cinematic_start)
    (camera_control true)
    (camera_set wide 0)
    (sleep 60)
    (camera_set close 15)
    (cinematic_set_title chapter)
    (sleep 30)
    (camera_set the_arrival_2_0 0)
    (camera_set the_arrival_2_1 5)
    (sleep 5)
    (camera_set the_arrival_2_2 5)
    (sleep 5)
    (camera_set the_arrival_2_3 1)
    (sleep 2)
    (camera_control false)
    (cinematic_stop)
)
";
    assert_eq!(out.source, want);
}

#[test]
fn a_document_that_cannot_compile_says_why() {
    let mut c = invented();
    c.shots.push(Shot::Cut {
        point: "absent".into(),
        ticks: 30,
        travel: 0,
    });
    assert!(
        c.check()
            .unwrap_err()
            .contains("no camera point \"absent\"")
    );
    let mut c = invented();
    c.points[1].name = "WIDE".into();
    assert!(c.check().unwrap_err().contains("named twice"));
    let mut c = invented();
    c.titles[0].tick = 500;
    assert!(c.check().unwrap_err().contains("past the cinematic's end"));
    let mut c = invented();
    c.flags[0].position[2] = f32::NAN;
    assert!(c.check().unwrap_err().contains("not finite"));
}

#[test]
fn what_starts_it_is_kept_and_checked() {
    let mut c = invented();
    assert!(!c.to_yaml().contains("start:"), "an event is the default");
    for start in [
        Start::Level,
        Start::Script {
            script: "level_intro".into(),
        },
    ] {
        c.start = start;
        assert_eq!(Cinematic::parse(&c.to_yaml()).unwrap(), c);
    }
    for script in ["", "The_Arrival", "the_arrival_end"] {
        c.start = Start::Script {
            script: script.into(),
        };
        assert!(c.check().unwrap_err().starts_with("start: "), "{script:?}");
    }
}

#[test]
fn the_end_script_has_a_name_of_its_own() {
    let mut c = invented();
    assert_eq!(c.end_script(), "the_arrival_end");
    c.script = "a".repeat(NAME_MAX);
    assert_eq!(c.end_script(), format!("{}_end", "a".repeat(27)));
    c.script = format!("{}_end", "a".repeat(27));
    assert_eq!(c.end_script(), format!("{}_end2", "a".repeat(26)));
}

#[test]
fn the_player_and_the_bars_are_put_back() {
    let mut c = invented();
    let plain = c.compiled();
    assert!(plain.world.is_empty());
    c.watching = Watching {
        player: Watcher::Hidden,
        bars: true,
    };
    for doc in [c.clone(), c.with_timeline(c.to_timeline())] {
        let made = doc.compiled();
        let lines: Vec<&str> = made.source.lines().map(str::trim).collect();
        let on = [
            "(cinematic_show_letterbox true)",
            "(player_enable_input false)",
            "(object_hide (list_get (players) 0) true)",
            "(object_hide (list_get (players) 1) true)",
        ];
        assert_eq!(lines[3..7], on);
        let off = [
            "(cinematic_show_letterbox false)",
            "(player_enable_input true)",
            "(object_hide (list_get (players) 0) false)",
            "(object_hide (list_get (players) 1) false)",
        ];
        for source in [&made.source, &made.end_source] {
            let lines: Vec<&str> = source.lines().map(str::trim).collect();
            let at = lines.len() - 3 - off.len();
            assert_eq!(lines[at..at + off.len()], off, "{source}");
        }
        // The bars are only seen. The rest changes a match.
        let world: Vec<&str> = made.world.iter().map(|(_, call)| call.as_str()).collect();
        assert_eq!(world, on[1..]);
    }
    let read = Cinematic::parse(&c.to_yaml()).unwrap();
    assert_eq!(read, c);
}

#[test]
fn a_long_wait_is_more_than_one_call() {
    let mut c = invented();
    c.titles.clear();
    c.shots = vec![Shot::Cut {
        point: "wide".into(),
        ticks: 70_000,
        travel: 0,
    }];
    let source = c.compiled().source;
    let waits: Vec<&str> = source.lines().filter(|l| l.contains("(sleep ")).collect();
    assert_eq!(
        waits,
        ["    (sleep 32767)", "    (sleep 32767)", "    (sleep 4466)"]
    );
}
