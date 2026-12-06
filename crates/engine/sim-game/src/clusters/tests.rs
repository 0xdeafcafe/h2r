use super::*;

/// `count` clusters, each cluster's row its own bit.
struct OneHot(i32);

impl Rows for OneHot {
    fn count(&self) -> i32 {
        self.0
    }
    fn row(&self, cluster: u16) -> Option<Vec<u32>> {
        let mut row = vec![0; words(self.0).max(0) as usize];
        let c = usize::from(cluster);
        row.get_mut(c / 32).map(|w| *w = 1 << (c % 32))?;
        Some(row)
    }
}

#[test]
fn the_record_round_trips() {
    let mut s = State::default();
    s.players[0] = 8;
    s.second[15] = 0xffff_ffff;
    s.active[3] = 5;
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    assert_eq!(bytes.len(), 3 * WORDS * 4);
    let mut r = Reader::new(&bytes);
    assert_eq!(State::read(&mut r), Ok(s));
    assert_eq!(r.end(0), Ok(()));
}

#[test]
fn words_round_up_to_32_clusters() {
    assert_eq!(
        [words(0), words(1), words(32), words(33), words(64)],
        [0, 1, 1, 2, 2]
    );
    assert_eq!(words(-40), -1);
}

#[test]
fn a_row_joins_a_set_without_touching_the_others() {
    let mut s = State::default();
    s.second[0] = 4;
    s.add_row(Which::Players, &OneHot(64), 3);
    s.add_row(Which::Players, &OneHot(64), 40);
    assert_eq!(
        (s.players[0], s.players[1], s.players[2]),
        (1 << 3, 1 << 8, 0)
    );
    assert_eq!(s.second[0], 4);
    s.clear(Which::Players);
    assert_eq!(s.players, [0; WORDS]);
}

#[test]
fn no_clusters_make_no_words() {
    let mut s = State::default();
    s.add_row(Which::Second, &OneHot(0), 3);
    s.add_row(Which::Second, &OneHot(-40), 3);
    assert_eq!(s.second, [0; WORDS]);
    s.players[0] = 9;
    s.gather_active(-40, Some(&[0; WORDS]));
    assert_eq!(
        s.active, [0; WORDS],
        "a negative union count writes nothing"
    );
}

#[test]
#[should_panic(expected = "rep movs copy")]
fn a_negative_copy_panics_by_name() {
    State::default().gather_active(-40, None);
}

#[test]
#[should_panic(expected = "a set holds")]
fn a_count_past_the_set_panics_by_name() {
    State::default().add_row(Which::Players, &OneHot(33 * 32), 0);
}

#[test]
fn the_active_set_is_the_players_joined_with_the_ai() {
    let mut s = State::default();
    s.players[0] = 1 << 3;
    s.active[5] = 0xdead;
    let mut ai = [0; WORDS];
    ai[1] = 1 << 8;
    s.gather_active(64, Some(&ai));
    assert_eq!((s.active[0], s.active[1]), (1 << 3, 1 << 8));
    assert_eq!(s.active[5], 0xdead, "words past the count stay");
    s.gather_active(64, None);
    assert_eq!((s.active[0], s.active[1]), (1 << 3, 0));
}

#[test]
fn the_override_adds_its_cluster_and_listeners_hear_changes() {
    let before = State::default();
    let mut s = before;
    s.players[0] = 1 << 3;
    s.gather_active(64, None);
    s.add_active_row(&OneHot(64), 33);
    assert_eq!((s.active[0], s.active[1]), (1 << 3, 1 << 1));
    assert_eq!(
        s.changed_since(&before),
        Changed {
            players: true,
            active: true
        }
    );
    assert_eq!(s.changed_since(&s), Changed::default());
    let mut only_second = before;
    only_second.second[0] = 1;
    assert_eq!(
        only_second.changed_since(&before),
        Changed::default(),
        "the second set tells no one"
    );
}
