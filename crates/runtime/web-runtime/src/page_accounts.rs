//! The game's Live accounts in the browser (docs/apps/h2-web/web-play.md,
//! "Xbox Live"): the page's signed-in account comes in with the options
//! (`live_accounts`, the file `web/src/state/account.ts` `accountsFile`
//! builds) and is held in memory ([`live_hle::AccountsJson`]), since the
//! worker has no files. An account the visitor makes or recovers in Halo
//! 2's own sign-in (the "New Account" row, `live_hle::signin`) is saved
//! there; after a step the worker asks for it ([`take`], `h2rt_live_account`)
//! and the page keeps it as its signed-in account, as the site's own
//! sign-up does.

use std::cell::RefCell;

thread_local! {
    /// The accounts the Live HLE was made with.
    static ACCOUNTS: RefCell<Option<live_hle::AccountsJson>> = const { RefCell::new(None) };
}

/// The in-memory accounts file for the page's `live_accounts` bytes (empty:
/// no one signed in), kept for [`take`].
pub fn accounts(bytes: &[u8]) -> live_hle::AccountsJson {
    let json = live_hle::AccountsJson::new(bytes.to_vec());
    ACCOUNTS.with(|a| *a.borrow_mut() = Some(json.clone()));
    json
}

/// The accounts saved in game since the last call, as an accounts file (a
/// JSON array of entries, oldest first, each with its private key); `None`
/// when there are none or before [`accounts`]. Never logged.
pub fn take() -> Option<String> {
    ACCOUNTS.with(|a| {
        let saved = a.borrow().as_ref()?.take_saved();
        (!saved.is_empty()).then(|| format!("[{}]", saved.join(",")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry saved into the accounts (as the in-game sign-in does) comes
    /// out once, as an accounts file the page reads.
    #[test]
    fn a_saved_account_is_taken_once_as_a_file() {
        let json = accounts(b"");
        assert_eq!(take(), None, "nothing saved yet");
        let entry = live_hle::account_setup::LocalEntry {
            xuid: live_proto::Xuid(0x0009_0000_0000_0042),
            gamertag: "Visitor".into(),
            id: "acct:0009000000000042@live.test".into(),
            server: "https://live.example".into(),
            server_id: "live.test".into(),
            key: std::sync::Arc::new(live_proto::sign::KeyPair::generate()),
        };
        live_hle::account_setup::save_in(&json, &entry).unwrap();
        let text = take().expect("the saved account");
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file.as_array().map(Vec::len), Some(1));
        assert_eq!(file[0]["gamertag"], "Visitor");
        assert_eq!(file[0]["xuid"], "0009000000000042");
        assert_eq!(file[0]["key"]["d"], entry.key.private_jwk().d);
        assert_eq!(take(), None, "taken once");
        // The game reads it from the same accounts.
        assert_eq!(live_hle::account_setup::parse(&json.bytes()).unwrap().len(), 1);
    }
}
