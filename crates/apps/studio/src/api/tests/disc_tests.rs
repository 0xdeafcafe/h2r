use super::*;
use crate::app::{disc_search::Grouping, tag_tests};

#[test]
fn filters_grouping_and_value_hits_open_the_right_map_and_field() {
    let t = Temp::new("disc-value-results");
    let (mut app, _, bytes) = tag_tests::app(&t.0);
    std::fs::write(t.path("other.map"), bytes).unwrap();
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("example".into()));
    let mut api = Api::new();
    let result = call(
        &mut api,
        &mut app,
        m::DISC_SEARCH,
        json!({
            "query":"blstr group:weap in:oth", "grouping":"level"
        }),
    );
    assert_eq!(result["total"], 1);
    assert_eq!(result["tags"][0]["name"], "blaster");
    assert_eq!(result["groups"]["other"][0], result["tags"][0]);
    assert_eq!(app.disc.grouping, Grouping::Level);
    for grouping in ["folders", "kind", "used_by"] {
        let found = call(
            &mut api,
            &mut app,
            m::DISC_SEARCH,
            json!({"grouping":grouping}),
        );
        assert_eq!(found["total"], 1);
        assert!(!found["groups"].as_object().unwrap().is_empty());
    }
    assert!(
        api.call(&mut app, m::DISC_SEARCH, json!({"grouping":"unknown"}))
            .is_err()
    );
    let values = call(
        &mut api,
        &mut app,
        m::DISC_VALUES,
        json!({"query":"in:other group:weap 9"}),
    );
    let hit = values["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["field"] == "parts[1].value")
        .unwrap();
    let opened = call(
        &mut api,
        &mut app,
        m::DISC_OPEN,
        json!({
            "map":hit["map"], "tag":hit["tag"], "field":hit["field"]
        }),
    );
    assert_eq!(opened["name"], "blaster");
    assert_eq!(opened["map"], "other");
    assert_eq!(app.browsing(), Some("other"));
    assert_eq!(app.loaded_map(), Some("example"));
    assert_eq!(app.disc.browse_field.as_ref().unwrap().2, "parts[1].value");
    // A stale cross-map selection never changes the currently inspected tag.
    assert!(
        api.call(
            &mut app,
            m::DISC_OPEN,
            json!({"map":"example","tag":hit["tag"],"field":"no_such_field"})
        )
        .is_err()
    );
    assert_eq!(app.browsing(), Some("other"));
    call(
        &mut api,
        &mut app,
        m::DISC_OPEN,
        json!({"map":"example","tag":hit["tag"],"field":hit["field"]}),
    );
    assert!(app.browsing().is_none());
    assert_eq!(app.nav_location().path.as_deref(), Some("parts[1].value"));
}

#[test]
fn favourite_recent_and_reference_rows_round_trip_as_destinations() {
    let t = Temp::new("disc-relations");
    let mut app = tag_tests::placement_app(&t.0);
    let mut api = Api::new();
    let weapon = tag_tests::weap_id().0;
    call(&mut api, &mut app, m::DISC_OPEN, json!({"tag":weapon}));
    call(
        &mut api,
        &mut app,
        m::DISC_FAVOURITE,
        json!({"tag":weapon,"on":true}),
    );
    let saved = call(&mut api, &mut app, m::DISC_SAVED, json!({}));
    assert_eq!(saved["favourites"][0], saved["recents"][0]);
    assert_eq!(saved["favourites"][0]["tag"], weapon);
    let links = call(
        &mut api,
        &mut app,
        m::DISC_REFERENCES,
        json!({"tag":weapon}),
    );
    let link = links["uses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["field"] == "model")
        .unwrap();
    let target = call(
        &mut api,
        &mut app,
        m::DISC_OPEN,
        json!({"map":link["map"],"tag":link["tag"]}),
    );
    assert_eq!(target["group"], "hlmt");
    let reverse = call(
        &mut api,
        &mut app,
        m::DISC_REFERENCES,
        json!({"tag":link["tag"]}),
    );
    assert!(
        reverse["used_by"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["tag"] == weapon && r["field"] == "model")
    );
    let orphans = call(
        &mut api,
        &mut app,
        m::DISC_UNREFERENCED,
        json!({"query":"group:hlmt"}),
    );
    assert!(
        orphans["tags"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["tag"] != link["tag"])
    );
    call(
        &mut api,
        &mut app,
        m::DISC_FAVOURITE,
        json!({"tag":weapon,"on":false}),
    );
    assert_eq!(
        call(&mut api, &mut app, m::DISC_SAVED, json!({}))["favourites"],
        json!([])
    );
}
