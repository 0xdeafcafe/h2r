//! `live.*` and `forge.upload` over a fake Live and a vault in memory: no
//! network and no Keychain. The sign-in key is in no answer.

use std::sync::Arc;

use super::*;
use crate::app::live_account::tests::{Fake, account};

fn signed_out() -> (Temp, App, Api, Arc<Fake>) {
    let t = Temp::new("live-account");
    let mut app = app(&t);
    let (live, _, fake) = account();
    app.live_account = live;
    (t, app, Api::new(), fake)
}

#[test]
fn sign_in_status_and_sign_out() {
    let (_t, mut app, mut api, _) = signed_out();
    let v = call(&mut api, &mut app, m::LIVE_STATUS, json!({}));
    assert_eq!(v["signed_in"], false);
    // A wrong code is refused with Live's line.
    let e = api
        .call(&mut app, m::LIVE_SIGN_IN, json!({"gamertag": "Maker", "code": "000000"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.starts_with("Wrong code"), "{}", e.message);
    let v = call(&mut api, &mut app, m::LIVE_SIGN_IN, json!({"gamertag": "Maker", "code": "123-456"}));
    assert_eq!(v["signed_in"], true);
    assert_eq!(v["gamertag"], "Maker");
    // Nothing of the key is shown.
    let text = v.to_string();
    for word in ["key", "\"d\"", "private", "secret"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    call(&mut api, &mut app, m::LIVE_SIGN_OUT, json!({}));
    assert_eq!(call(&mut api, &mut app, m::LIVE_STATUS, json!({}))["signed_in"], false);
    // Signing out twice is not an error.
    assert_eq!(call(&mut api, &mut app, m::LIVE_SIGN_OUT, json!({}))["signed_in"], false);
}

#[test]
fn a_variant_uploads_to_the_signed_in_account_and_each_refusal_is_one_line() {
    let (t, mut app, mut api, fake) = signed_out();
    forge_tests::open_castle(&mut api, &mut app);
    // Signed out.
    let e = api.call(&mut app, m::FORGE_UPLOAD, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.starts_with("Sign in to Live first"), "{}", e.message);
    call(&mut api, &mut app, m::LIVE_SIGN_IN, json!({"gamertag": "Maker", "code": "123456"}));

    // A picture that is not a PNG, and one that is not there.
    let gif = t.path("preview.gif");
    std::fs::write(&gif, b"GIF89a").unwrap();
    for (preview, want) in [(gif, "not a PNG"), (t.path("none.png"), "Can't read the preview")] {
        let e = api
            .call(&mut app, m::FORGE_UPLOAD, json!({"preview": preview.display().to_string()}))
            .unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains(want), "{}", e.message);
        assert!(!e.message.contains('\n'));
    }
    assert!(fake.sent.lock().unwrap().is_empty(), "nothing was sent");

    // The document, and a picture.
    let png = t.path("preview.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nthe keep").unwrap();
    let v = call(&mut api, &mut app, m::FORGE_UPLOAD, json!({"preview": png.display().to_string()}));
    assert_eq!(v["name"], "Castle");
    assert_eq!(v["created"], true);
    assert_eq!(v["gamertag"], "Maker");
    {
        let sent = fake.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let doc: Value = serde_json::from_str(&sent[0].0).unwrap();
        assert_eq!(doc["title"], "Castle");
        assert_eq!(sent[0].1, Some(b"\x89PNG\r\n\x1a\nthe keep".len()));
    }

    // Live's own refusal reaches the caller whole.
    *fake.refuse_with.lock().unwrap() = Some("Live refused: the name may not hold a link".into());
    let e = api.call(&mut app, m::FORGE_UPLOAD, json!({})).unwrap_err();
    assert_eq!(e.message, "Live refused: the name may not hold a link");
}

#[test]
fn nothing_to_upload_without_an_open_variant() {
    let (_t, mut app, mut api, _) = signed_out();
    call(&mut api, &mut app, m::LIVE_SIGN_IN, json!({"gamertag": "Maker", "code": "123456"}));
    let e = api.call(&mut app, m::FORGE_UPLOAD, json!({})).unwrap_err();
    assert_eq!(e.message, "No Forge variant is open");
}
