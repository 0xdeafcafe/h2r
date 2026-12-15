use super::*;

#[test]
fn buckets_are_ordered_and_tight() {
    let mut last = 0;
    for i in 0..BUCKETS {
        let floor = bucket_floor(i);
        assert!(i == 0 || floor > last, "bucket {i}");
        assert_eq!(bucket(floor), i, "floor of {i}");
        last = floor;
    }
    for ns in [
        1u64,
        15,
        16,
        17,
        31,
        32,
        1_000,
        33_333,
        1_000_000,
        123_456_789,
    ] {
        let i = bucket(ns);
        assert!(bucket_floor(i) <= ns, "{ns}");
        if i + 1 < BUCKETS {
            assert!(ns < bucket_floor(i + 1), "{ns}");
            // Within about 6% of the value.
            assert!((bucket_floor(i + 1) - bucket_floor(i)) as f64 <= 0.07 * ns as f64 + 1.0);
        }
    }
}

#[test]
fn quantiles_read_the_histogram() {
    let mut h = Histogram::new();
    for us in 1..=100u64 {
        h.add(us * 1000);
    }
    let s = h.summary();
    assert_eq!(s.n, 100);
    assert!((s.p50_us - 50.0).abs() < 3.0, "{s:?}");
    assert!((s.p95_us - 95.0).abs() < 5.0, "{s:?}");
    assert_eq!(s.max_us, 100.0);
    assert!((s.mean_us - 50.5).abs() < 1e-9);
}

#[test]
fn a_tick_sums_its_calls() {
    let mut r = Row::new();
    // Tick 1: two bots, 10 and 20 µs; tick 2: 30 µs; a late call for tick 1.
    r.add(1, 10_000, Some(2));
    r.add(1, 20_000, Some(0));
    r.add(2, 30_000, None);
    r.add(1, 5_000, None);
    r.add(3, 1_000, None);
    assert_eq!(r.calls.n, 5);
    // Ticks 1 and 2 are closed; 3 is open.
    assert_eq!(r.ticks.n, 2);
    assert_eq!(r.ticks.max, 35_000);
    assert_eq!(r.max_calls_in_tick, 2);
    assert_eq!((r.allocations, r.counted), (2, 2));
}

#[test]
fn nested_spans_take_the_outer_tick() {
    std::thread::spawn(|| {
        let outer = span_at(Stage::Think, 77);
        assert_eq!(TICK.with(Cell::get), Some(77));
        {
            let inner = span(Stage::ThinkMind);
            assert_eq!(inner.open.as_ref().map(|o| o.tick), Some(77));
        }
        assert_eq!(TICK.with(Cell::get), Some(77));
        drop(outer);
        assert_eq!(TICK.with(Cell::get), None);
        assert!(span(Stage::NavQuery).open.is_none());
    })
    .join()
    .unwrap();
}

#[test]
fn stage_names_round_trip() {
    for s in Stage::ALL {
        assert_eq!(Stage::from_name(s.name()), Some(s));
        assert_eq!(Stage::ALL[s as usize], s);
    }
}

/// What a span costs the stage it times: the micro bench behind the
/// overhead `bots.timing` documents.
#[test]
fn a_span_costs_little() {
    let n = 100_000u64;
    let t = std::time::Instant::now();
    std::thread::spawn(move || {
        let _outer = span_at(Stage::Maintenance, u64::MAX / 2);
        for _ in 0..n {
            let _s = span(Stage::Build);
        }
    })
    .join()
    .unwrap();
    let ns = t.elapsed().as_nanos() as f64 / n as f64;
    eprintln!("bench: one span {ns:.0} ns");
    let v = view(false);
    assert!(
        v.stages
            .iter()
            .any(|s| s.stage == "build" && s.per_call.n >= n)
    );
}
