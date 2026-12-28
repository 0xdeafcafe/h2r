//! Presentation-only vocabulary and history for the isolated Console tour.

use serde_json::json;

use super::super::{MethodDef, P, Reply, def};
use crate::App;

pub(in crate::api) const METHOD: MethodDef = def(
    "tour.console",
    "Enable or clear a Game Console stand-in in --serve --isolated. Its completion names and replies are samples; it never connects to a game or runs a command. Open or fill the pane with shell.panel",
    r#"{"on":"boolean"}"#,
    r#"{"stand_in":"boolean"}"#,
    r#"{"on":true}"#,
);

pub(in crate::api) fn set(app: &mut App, params: &P) -> Reply {
    let on = params.bool("on")?;
    app.dialogs.game_stand_in = on;
    Ok(json!({"stand_in": on}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;

    #[test]
    fn console_stand_in_is_available_only_to_isolated_serve() {
        let mut app = App::new();
        let mut normal = Api::new();
        assert!(normal.methods().iter().all(|method| method.name != METHOD.name));
        assert!(normal.call(&mut app, METHOD.name, json!({"on": true})).is_err());
        assert!(!app.dialogs.game_stand_in);

        let mut isolated = Api::isolated();
        isolated.call(&mut app, METHOD.name, json!({"on": true})).unwrap();
        assert!(app.dialogs.game_stand_in);
        isolated.call(&mut app, METHOD.name, json!({"on": false})).unwrap();
        assert!(!app.dialogs.game_stand_in);
    }
}
