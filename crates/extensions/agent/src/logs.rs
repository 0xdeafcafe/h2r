//! `log.read`: the recent log lines (docs/runtime/logging/logging.md, "Reading the
//! log"). The lines are `logging`'s bounded ring; a read changes nothing.

use std::sync::Arc;

use agent_proto::{RpcError, code};
use logging::ring::{Query, Ring};

use crate::{Access, Agent};

/// The method's name.
pub const METHOD: &str = "log.read";

/// Registers `log.read` on `agent`, over the process-wide ring.
pub fn install(agent: &Agent) {
    install_over(agent, logging::ring());
}

fn install_over(agent: &Agent, ring: Arc<Ring>) {
    agent.add_method(METHOD, Access::Read, move |params| {
        let q: Query = if params.is_null() {
            Query::default()
        } else {
            serde_json::from_value(params)
                .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("log.read: {e}")))?
        };
        if let Some(level) = &q.level
            && logging::ring::parse_level(level).is_none()
        {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                format!("log.read: level {level:?} is not error, warn, info, debug or trace"),
            ));
        }
        Ok(serde_json::to_value(ring.read(&q)).expect("a reply serialises"))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::Object;
    use logging::ring::{Reply, RingLayer};
    use tracing_subscriber::layer::SubscriberExt;

    struct NoGuest;
    impl crate::Reader for NoGuest {
        fn status(&mut self) -> crate::GameStatus {
            crate::GameStatus::default()
        }
        fn objects(&mut self) -> Result<Vec<Object>, String> {
            Ok(Vec::new())
        }
    }

    fn call(a: &Agent, id: u32, params: &str) -> serde_json::Value {
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let conn = a.connect(tx);
        a.submit(
            conn,
            &format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"log.read","params":{params}}}"#),
        );
        a.between_slices(&mut NoGuest, 0);
        let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn log_read_filters_the_ring_and_polls_from_next() {
        let ring = Arc::new(Ring::new(8));
        let sub = tracing_subscriber::registry().with(RingLayer::new(ring.clone()));
        tracing::subscriber::with_default(sub, || {
            tracing::info!(target: "native_lights", "loaded 3");
            tracing::warn!(target: "gap", "menus: no row; it draws as nothing");
            tracing::warn!(target: "sim", "slow tick");
        });
        let a = Agent::new();
        install_over(&a, ring);

        let all: Reply = serde_json::from_value(call(&a, 1, "{}")["result"].clone()).unwrap();
        assert_eq!(all.entries.len(), 3);

        let warns: Reply =
            serde_json::from_value(call(&a, 2, r#"{"level":"warn","target":"gap"}"#)["result"].clone())
                .unwrap();
        assert_eq!(warns.entries.len(), 1);
        assert_eq!(warns.entries[0].message, "menus: no row; it draws as nothing");

        let after: Reply =
            serde_json::from_value(call(&a, 3, &format!(r#"{{"since":{}}}"#, all.next))["result"].clone())
                .unwrap();
        assert!(after.entries.is_empty());

        let bad = call(&a, 4, r#"{"level":"loud"}"#);
        assert_eq!(bad["error"]["code"], code::INVALID_PARAMS);
    }
}
