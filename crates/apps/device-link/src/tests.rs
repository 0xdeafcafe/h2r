//! Both ends over a real connection on this machine.

use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use crate::client::{Client, Full, NoLink, Stopped};
use crate::host::{App, Coming, Host, Next, Said, begin};
use crate::pairing::{HOLD, Kept, Listens, PAIR, STATE, Where, new};
use crate::store::tests::{Temp, bytes, want};
use crate::wire::{Bots, Level, Queue, Set, Start, State, Wishes};

fn app(temp: &Temp) -> App {
    App {
        shared: temp.0.join("shared"),
        private: temp.0.join("private"),
        places: temp.places(),
        commit: "abc1234".into(),
    }
}

/// An app that this computer is paired with, on this machine.
fn paired(temp: &Temp, held: Option<&str>) -> (Host, Kept) {
    let app = app(temp);
    let kept = new("Desk", Listens::Inside).unwrap();
    std::fs::create_dir_all(&app.shared).unwrap();
    std::fs::write(
        app.shared.join(PAIR),
        serde_json::to_vec(&kept.pair).unwrap(),
    )
    .unwrap();
    let host = begin(app, held.map(str::to_owned))
        .unwrap()
        .expect("a pairing was left");
    (host, kept)
}

fn at(temp: &Temp) -> Vec<SocketAddr> {
    let port = Where::read(&temp.0.join("shared").join(STATE))
        .unwrap()
        .port;
    vec![(Ipv4Addr::LOCALHOST, port).into()]
}

#[test]
fn nothing_listens_without_a_pairing() {
    let temp = Temp::new("alone");
    assert!(begin(app(&temp), None).unwrap().is_none());
    assert!(!temp.0.join("shared").join(STATE).exists());
}

#[test]
fn the_pairing_goes_to_the_apps_own_folder_and_lasts() {
    let temp = Temp::new("lasts");
    let (host, kept) = paired(&temp, None);
    assert!(
        !temp.0.join("shared").join(PAIR).exists(),
        "not left where others look"
    );
    assert!(temp.0.join("private").join(PAIR).is_file());
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let status = client.status().unwrap();
    assert_eq!((status.commit.as_str(), status.agent), ("abc1234", false));
    assert_eq!(status.state, State::Starting);
    assert!(status.whole >= status.free && status.free > 0);
    assert_eq!(host.next(|| true), Next::Go(Start::default()));
}

#[test]
fn another_computer_is_not_let_in() {
    let temp = Temp::new("stranger");
    let (_host, kept) = paired(&temp, None);
    let mut other = new("Other", Listens::Inside).unwrap();
    assert_eq!(
        Client::connect(&at(&temp), &other).err().unwrap().0,
        NoLink::Strange,
        "another device's pairing"
    );
    // It knows the device, and not the key.
    other.pin = kept.pin.clone();
    assert_eq!(
        Client::connect(&at(&temp), &other).err().unwrap().0,
        NoLink::Strange
    );
    let nobody = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert_eq!(
        Client::connect(&[nobody], &kept).err().unwrap().0,
        NoLink::Refused
    );
    let both = [nobody, at(&temp)[0]];
    assert!(
        Client::connect(&both, &kept).is_ok(),
        "the next address is tried"
    );
}

#[test]
fn a_held_game_takes_its_files_and_then_starts() {
    let temp = Temp::new("held");
    let (host, kept) = paired(&temp, Some("The game's files are not here yet"));
    assert_eq!(
        host.next(|| true),
        Next::Wait("The game's files are not here yet".into())
    );
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let disc = bytes(3);
    let (file, blocks) = want("maps/a.map", &disc);
    let files = [file.clone()];
    let (lacks, free) = client.plan(Set::Disc, &files).unwrap();
    assert_eq!(lacks, ["maps/a.map"]);
    assert!(free > 0);

    // The first copy is stopped by the person.
    let stopped = client.put(&file, &blocks, &mut Cursor::new(&disc), |went, all| {
        assert_eq!(all, disc.len() as u64);
        went < 2 << 20
    });
    assert!(stopped.unwrap_err().is::<Stopped>());
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    assert!(
        client
            .commit(Set::Disc, &files, true)
            .unwrap_err()
            .to_string()
            .contains("whole")
    );
    let went = client
        .put(&file, &blocks, &mut Cursor::new(&disc), |_, _| true)
        .unwrap();
    assert!(
        went <= disc.len() as u64 - (1 << 20),
        "it went on where it was: {went}"
    );
    client.commit(Set::Disc, &files, true).unwrap();
    assert_eq!(
        client.plan(Set::Disc, &files).unwrap().0,
        Vec::<String>::new()
    );

    let how = Start {
        level: Some("lockout".into()),
        play: true,
        set: vec![("video.fps".into(), "60".into())],
        variant: Some("[variant]".into()),
        bots: Some(Bots {
            count: 5,
            difficulty: "heroic".into(),
        }),
        mission: Some("map = \"lockout\"".into()),
    };
    client.start(how.clone()).unwrap();
    assert_eq!(host.next(|| true), Next::Go(how.clone()));
    assert_eq!(client.status().unwrap().start, how);
    assert!(client.start(how).is_err(), "it has started");
    assert!(
        client
            .commit(Set::Disc, &files, true)
            .unwrap_err()
            .to_string()
            .contains("runs")
    );
    let play = [want("a.map", &disc)];
    client
        .put(&play[0].0, &play[0].1, &mut Cursor::new(&disc), |_, _| true)
        .unwrap();
    client
        .commit(Set::Play, &[play[0].0.clone()], false)
        .unwrap();
    let mut back = Vec::new();
    client.get(Set::Play, "a.map", &mut back).unwrap();
    assert_eq!(back, disc);
    assert!(client.get(Set::Play, "none", &mut back).is_err());
    assert_eq!(
        client.files(Set::Play).unwrap()[0].id,
        Some(file.id),
        "and the connection goes on after a refusal"
    );
}

#[test]
fn a_held_game_says_what_is_coming() {
    let temp = Temp::new("coming");
    let (host, kept) = paired(&temp, Some("not here"));
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let (small, large) = (bytes(1), bytes(3));
    let (a, a_blocks) = want("maps/a.map", &small);
    let (b, b_blocks) = want("h2data/b", &large);
    client.plan(Set::Disc, std::slice::from_ref(&a)).unwrap();
    client.plan(Set::Seed, std::slice::from_ref(&b)).unwrap();
    assert_eq!(host.coming(), None, "it was only asked what is there");
    client
        .put(&a, &a_blocks, &mut Cursor::new(&small), |_, _| true)
        .unwrap();
    client.after(vec!["Halo 1".into()]).unwrap();
    let coming = host.coming().unwrap();
    assert_eq!(coming.after, ["Halo 1"]);
    assert_eq!((coming.from.as_str(), coming.set), ("Desk", Set::Disc));
    assert_eq!((coming.path.as_str(), coming.came), ("maps/a.map", a.size));
    assert_eq!(coming.all, a.size + b.size);
    assert!(coming.goes_on);
    client
        .put(&b, &b_blocks, &mut Cursor::new(&large), |_, _| true)
        .unwrap();
    let coming = host.coming().unwrap();
    assert_eq!((coming.set, coming.came), (Set::Seed, coming.all));
    client.commit(Set::Disc, &[a], false).unwrap();
    client.start(Start::default()).unwrap();
    assert_eq!(host.coming(), None, "the game starts");
}

#[test]
fn a_start_the_computer_asked_to_hold_waits_for_it() {
    let temp = Temp::new("asked");
    let shared = temp.0.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join(HOLD), b"").unwrap();
    let (host, _) = paired(&temp, None);
    assert_eq!(host.next(|| true), Next::Wait("Waiting for Desk".into()));
    assert!(!shared.join(HOLD).exists(), "only that start");
}

#[test]
fn the_log_is_followed_from_any_line() {
    let temp = Temp::new("log");
    let (host, kept) = paired(&temp, None);
    for n in 0..5 {
        host.tail().add(&format!("line {n}"));
    }
    let client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let mut got = Vec::new();
    let (late, end) = (host.clone(), Instant::now() + Duration::from_secs(20));
    client
        .log(3, |line| {
            if line.n == 4 {
                late.tail().add("a later one");
            }
            got.push((line.n, line.text));
            got.len() < 3 && Instant::now() < end
        })
        .unwrap();
    assert_eq!(
        got,
        [
            (3, "line 3".into()),
            (4, "line 4".into()),
            (5, "a later one".into())
        ]
    );
}

#[test]
fn the_games_agent_is_reached_both_ways() {
    let temp = Temp::new("agent");
    let (host, kept) = paired(&temp, None);
    let connect = || Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    assert!(connect().agent().is_err(), "no game yet");
    let socket: PathBuf = temp.0.join("a.sock");
    let game = UnixListener::bind(&socket).unwrap();
    host.runs(socket, "stamp".into());
    let answers = thread::spawn(move || {
        let (stream, _) = game.accept().unwrap();
        let mut to = stream.try_clone().unwrap();
        writeln!(to, "an event nobody asked for").unwrap();
        for line in BufReader::new(stream).lines() {
            writeln!(to, "you said {}", line.unwrap()).unwrap();
        }
    });
    let status = connect().status().unwrap();
    assert!(status.agent && status.state == State::Runs && status.module == "stamp");
    let (mut reads, mut writes, ends) = connect().agent().unwrap();
    writes.write_all(b"hello\n").unwrap();
    let mut lines = String::new();
    reads.read_line(&mut lines).unwrap();
    reads.read_line(&mut lines).unwrap();
    assert_eq!(lines, "an event nobody asked for\nyou said hello\n");
    ends.end();
    answers.join().unwrap();
}

/// As in the Apple TV and iPhone apps: no socket has a file.
#[test]
fn a_game_inside_the_app_is_reached_without_a_file() {
    let temp = Temp::new("inside");
    let (host, kept) = paired(&temp, None);
    let connect = || Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let game = PathBuf::from("inside:device-link-test");
    host.runs(game.clone(), "stamp".into());
    assert!(!connect().status().unwrap().agent, "it does not listen yet");
    assert!(connect().agent().is_err());
    let knocks = agent_proto::local_socket::inside::listen(&game);
    let answers = thread::spawn(move || {
        let stream = knocks.recv().unwrap();
        let mut to = stream.try_clone().unwrap();
        for line in BufReader::new(stream).lines() {
            writeln!(to, "you said {}", line.unwrap()).unwrap();
        }
    });
    assert!(connect().status().unwrap().agent);
    let (mut reads, mut writes, ends) = connect().agent().unwrap();
    writes.write_all(b"hello\n").unwrap();
    let mut line = String::new();
    reads.read_line(&mut line).unwrap();
    assert_eq!(line, "you said hello\n");
    ends.end();
    answers.join().unwrap();
}

#[test]
fn a_pairing_taken_back_ends_every_connection() {
    let temp = Temp::new("unpair");
    let (_host, kept) = paired(&temp, None);
    let mut other = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    other.status().unwrap();
    let port = at(&temp);
    Client::connect(&port, &kept)
        .map_err(|e| e.1)
        .unwrap()
        .unpair()
        .unwrap();
    assert!(other.status().is_err());
    assert!(!temp.0.join("private").join(PAIR).exists());
    assert!(Client::connect(&port, &kept).is_err());
}

#[test]
fn an_app_that_wakes_listens_again() {
    let temp = Temp::new("woke");
    let (host, kept) = paired(&temp, None);
    host.woke();
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(mut client) = Client::connect(&at(&temp), &kept) {
            client.status().unwrap();
            break;
        }
        assert!(Instant::now() < end, "it never came back");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn what_is_coming_is_said_by_its_name() {
    let coming = |set, path: &str, came, goes_on| Coming {
        from: "Desk".into(),
        set,
        path: path.into(),
        came,
        all: 5_400_000_000,
        goes_on,
        after: Vec::new(),
    };
    for (of, said) in [
        (
            coming(Set::Disc, "maps/03a_oldmombasa.map", 1_200_000_000, true),
            "Receiving Halo 2 from Desk\n<03a_oldmombasa>\n1.2 GB of 5.4 GB\nThe game starts once this is here",
        ),
        (
            coming(Set::Seed, "h2data/tags/tags/halo1/a.scenario", 0, true),
            "Receiving Halo 1's maps from Desk\n0.0 GB of 5.4 GB\nThe game starts once this is here",
        ),
        (
            coming(Set::Disc, "default.xbe", 0, true),
            "Receiving Halo 2 from Desk\n0.0 GB of 5.4 GB\nThe game starts once this is here",
        ),
        (
            coming(Set::Disc, "maps/lockout.map", 5_400_000_000, true),
            "Everything needed is here. Starting soon.",
        ),
        (
            coming(Set::Disc, "maps/lockout.map", 2_000_000_000, false),
            "Lost Desk. Waiting for it to go on.\nHalo 2 is needed: 2.0 GB of 5.4 GB is here\nIf ick has stopped too, press Play there again",
        ),
    ] {
        assert_eq!(of.words(|stem| format!("<{stem}>")), said);
    }
    let level =
        coming(Set::Disc, "maps/lockout.map", 1_200_000_000, true).said(|_| "Lockout".into());
    assert_eq!(
        level.parts(),
        "Receiving Halo 2 from Desk\tLockout\t1.2 GB of 5.4 GB\tThe game starts once this is here"
    );
    assert_eq!(
        Said::plain("One.\nTwo.\nThree.").parts(),
        "One.\t\t\tTwo.\nThree."
    );
    let mut more = coming(Set::Disc, "maps/lockout.map", 1_200_000_000, true);
    more.after = vec!["Halo 1".into(), "Halo 3".into(), "the Map Pack".into()];
    let said = more.words(|_| "Lockout".into());
    assert!(said.ends_with("\nAfter that: Halo 1, Halo 3, the Map Pack"), "{said}");
    // What the headset's card has room for.
    assert!(said.lines().count() <= 5 && said.lines().all(|l| l.len() <= 47), "{said}");
    let level = Coming {
        all: 40_000_000,
        ..coming(Set::Play, "lockout.map", 10_000_000, true)
    };
    assert_eq!(
        level.words(|stem| format!("<{stem}>")),
        "Receiving the level from Desk\n<lockout>\n25%"
    );
}

#[test]
fn what_follows_comes_while_the_game_plays_and_keeps_what_came_before() {
    let temp = Temp::new("follows");
    let (host, kept) = paired(&temp, Some("not here"));
    let connect = || Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let (small, large) = (bytes(1), bytes(3));
    let (disc, disc_blocks) = want("maps/a.map", &small);
    let (seed, seed_blocks) = want("h2data/b", &large);
    // Some of what follows came first, in a copy that was cut off.
    let mut client = connect();
    let cut = client.put(&seed, &seed_blocks, &mut Cursor::new(&large), |went, _| went < 2 << 20);
    assert!(cut.is_err());
    let mut client = connect();
    client.put(&disc, &disc_blocks, &mut Cursor::new(&small), |_, _| true).unwrap();
    client.commit(Set::Disc, std::slice::from_ref(&disc), true).unwrap();
    client.start(Start::default()).unwrap();
    let seeds = std::slice::from_ref(&seed);
    let mut left = 0;
    client
        .put(&seed, &seed_blocks, &mut Cursor::new(&large), |_, all| {
            left = all;
            true
        })
        .unwrap();
    assert!(left <= large.len() as u64 - (2 << 20), "the disc's files took none of it away: {left}");
    assert!(client.commit(Set::Seed, seeds, false).is_err(), "it is read while the game starts");
    host.runs(temp.0.join("none.sock"), String::new());
    client.commit(Set::Seed, seeds, false).unwrap();
    assert!(client.commit(Set::Disc, &[disc], true).is_err(), "the disc is open");
}

#[test]
fn a_game_that_runs_takes_new_maps_and_keeps_the_ones_it_has() {
    let temp = Temp::new("new-maps");
    let (host, kept) = paired(&temp, Some("not here"));
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let (menu, map) = (bytes(1), bytes(2));
    let (has, has_blocks) = want("maps/mainmenu.map", &menu);
    let (new, new_blocks) = want("maps/lockout.map", &map);
    let (other, other_blocks) = want("maps/mainmenu.map", &map);
    client
        .put(&has, &has_blocks, &mut Cursor::new(&menu), |_, _| true)
        .unwrap();
    client
        .commit(Set::Disc, std::slice::from_ref(&has), false)
        .unwrap();
    let queue = Queue {
        left: vec!["shared".into(), "lockout".into()],
        levels: vec![
            Level {
                name: "lockout".into(),
                needs: vec!["shared".into(), "lockout".into()],
            },
            Level {
                name: "ascension".into(),
                needs: vec!["ascension".into()],
            },
        ],
        full: None,
    };
    assert_eq!(queue.ready(), 1);
    assert!(queue.lacks("Lockout") && !queue.lacks("ascension") && !queue.lacks("shared"));
    client.queue(queue.clone()).unwrap();
    client.start(Start::default()).unwrap();
    host.runs(temp.0.join("none.sock"), String::new());

    let following = host.following();
    assert_eq!(following.queue, queue);
    assert!(!following.comes, "nobody sends");
    assert_eq!(client.watch().unwrap(), Wishes::default());
    assert!(host.following().comes);
    let wishes = Wishes {
        plays: true,
        picked: vec!["lockout".into()],
    };
    host.wishes(wishes.clone());
    assert_eq!(client.watch().unwrap(), wishes);

    let maps = temp.places().content.join("disc/maps");
    client.plan(Set::Disc, std::slice::from_ref(&new)).unwrap();
    client
        .put(&new, &new_blocks, &mut Cursor::new(&map), |went, _| {
            assert!(!maps.join("lockout.map").exists(), "not until it is whole");
            went < u64::MAX
        })
        .unwrap();
    client
        .commit(Set::Disc, std::slice::from_ref(&new), false)
        .unwrap();
    assert_eq!(std::fs::read(maps.join("lockout.map")).unwrap(), map);
    let following = host.following();
    assert_eq!(following.queue.left, ["shared"]);
    assert!(
        following.queue.lacks("lockout"),
        "what it needs is not there"
    );
    assert_eq!(following.now, None);

    client
        .put(&other, &other_blocks, &mut Cursor::new(&map), |_, _| true)
        .unwrap();
    for (files, only) in [(&other, false), (&new, true)] {
        let refused = client
            .commit(Set::Disc, std::slice::from_ref(files), only)
            .unwrap_err();
        assert!(refused.to_string().contains("runs"), "{refused:#}");
    }
    assert!(
        client
            .remove(Set::Disc, vec!["maps/lockout.map".into()])
            .is_err()
    );
    assert_eq!(std::fs::read(maps.join("mainmenu.map")).unwrap(), menu);

    // Another start without the computer still knows what is not there.
    let again = crate::store::Store::new(temp.places());
    assert_eq!(again.queue().left, ["shared"]);
}

#[test]
fn blocks_go_packed_and_arrive_as_they_were() {
    let temp = Temp::new("packed");
    let (_host, kept) = paired(&temp, Some("It waits"));
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    // The first block repeats itself, and the last two do not.
    let mut map = vec![7; 1 << 20];
    while map.len() < 3 << 20 {
        let more = crate::parts::Id::of(&map.len().to_le_bytes());
        map.extend_from_slice(&more.0);
    }
    let (file, blocks) = want("maps/a.map", &map);
    let went = client
        .put(&file, &blocks, &mut Cursor::new(&map), |_, all| {
            assert_eq!(all, map.len() as u64, "what is told is of the file");
            true
        })
        .unwrap();
    assert_eq!(went, map.len() as u64);
    let sent = client.sent();
    assert!((2 << 20..(2 << 20) + 5000).contains(&sent), "{sent}");
    client
        .commit(Set::Disc, std::slice::from_ref(&file), true)
        .unwrap();
    let there = temp.places().content.join("disc/maps/a.map");
    assert_eq!(std::fs::read(there).unwrap(), map);
}

#[test]
fn a_full_disk_stops_a_file_and_keeps_the_whole_ones() {
    let temp = Temp::new("full");
    let (host, kept) = paired(&temp, None);
    let connect = || Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let mut client = connect();
    let one = bytes(1);
    let (small, small_blocks) = want("maps/a.map", &one);
    client
        .put(&small, &small_blocks, &mut Cursor::new(&one), |_, _| true)
        .unwrap();
    client
        .commit(Set::Disc, std::slice::from_ref(&small), false)
        .unwrap();
    host.takes_at_most(2 << 20);
    let many = bytes(40);
    let (large, large_blocks) = want("maps/b.map", &many);
    let mut went = 0;
    let stopped = client.put(&large, &large_blocks, &mut Cursor::new(&many), |n, _| {
        went = n;
        // The device answers while the computer still sends.
        thread::sleep(Duration::from_millis(5));
        true
    });
    let held = one.len() as u64;
    assert_eq!(
        stopped.unwrap_err().downcast_ref::<Full>(),
        Some(&Full { held })
    );
    assert!(went < many.len() as u64, "not all of it went: {went}");
    assert_eq!(host.following().queue.full, Some(held));
    let said = Said::full(held).words();
    assert!(said.starts_with("This device is full at 1"), "{said}");
    assert!(
        said.lines().all(|l| l.len() <= 47),
        "the headset's card has no more room"
    );
    let incoming = temp.places().content.join("incoming");
    let parts = std::fs::read_dir(incoming).unwrap().count();
    assert_eq!(parts, 0, "half a file is of no use");
    let there = temp.places().content.join("disc/maps/a.map");
    assert_eq!(std::fs::read(there).unwrap(), one);

    // Somebody makes room, and a computer sends again.
    host.takes_at_most(u64::MAX);
    let mut client = connect();
    client.queue(Queue::default()).unwrap();
    assert_eq!(host.following().queue.full, None);
    client
        .put(&large, &large_blocks, &mut Cursor::new(&many), |_, _| true)
        .unwrap();
}

#[test]
fn an_app_of_another_version_is_known_for_one() {
    let temp = Temp::new("version");
    let (_host, kept) = paired(&temp, None);
    let old = paired_link::tls::Speaks {
        alpn: b"h2dev/1",
        ..crate::SPEAKS
    };
    let (why, said) = Client::connect_to(old, at(&temp)[0], &kept).err().unwrap();
    assert_eq!(why, NoLink::Version);
    assert!(said.contains("another version"), "{said}");
}

#[test]
fn a_connection_that_ends_is_told_from_a_refusal() {
    let temp = Temp::new("ends");
    let (_host, kept) = paired(&temp, None);
    let mut client = Client::connect(&at(&temp), &kept).map_err(|e| e.1).unwrap();
    let refused = client.get(Set::Play, "none", &mut Vec::new()).unwrap_err();
    assert!(!refused.is::<crate::client::Lost>(), "{refused:#}");
    client.ends().end();
    let lost = client.status().unwrap_err();
    assert!(lost.is::<crate::client::Lost>(), "{lost:#}");
}
