//! `theater.state_track` (docs/extensions/agent/agent-api-modes.md, "Theater
//! transport"): the state track Theater plays, as a film file holds it or
//! as the game being recorded writes it (`record::GameFiles::record_state`).

use super::{Mode, Session};
use agent_proto::{RpcError, code, theater as api};
use serde_json::{Value, json};
use std::path::Path;

impl Session {
    pub(super) fn state_track(&self, p: api::StateTrack) -> Result<Value, RpcError> {
        match &p.path {
            Some(path) => film_track(Path::new(path), p.tick, p.detail),
            None => Ok(self.recording_track()),
        }
    }

    /// The game being recorded's track: frames taken, ticks held, blocks
    /// written, the open block and what the capture could not record.
    fn recording_track(&self) -> Value {
        let s = self.lock();
        let Mode::Record(rec) = &s.mode else {
            return json!({ "recording": null });
        };
        let Some(game) = rec.game.as_ref() else {
            return json!({ "recording": null });
        };
        let gaps = game.capture.gaps;
        json!({
            "recording": game.path.display().to_string(),
            "frames": game.state_frames,
            "held": game.state_held,
            "blocks": game.state_blocks,
            "open": game.state.count(),
            "next_tick": game.state.next_tick(),
            "stopped": game.state_stopped,
            "gaps": {
                "unplaced_effects": gaps.unplaced_effects,
                "clipped_nodes": gaps.clipped_nodes,
                "no_stream": gaps.no_stream,
            },
        })
    }
}

/// A film file's track: its blocks and ticks, and the frame at `tick`.
fn film_track(path: &Path, tick: Option<u32>, detail: bool) -> Result<Value, RpcError> {
    let unavailable = |e: String| RpcError::new(code::UNAVAILABLE, e);
    let file = std::fs::File::open(path).map_err(|e| unavailable(format!("{}: {e}", path.display())))?;
    let mut reader = film::file::FilmReader::open(file).map_err(|e| unavailable(format!("{e:#}")))?;
    let blocks = reader.state_blocks.clone();
    let (Some(first), Some(last)) = (blocks.first().copied(), blocks.last().copied()) else {
        return Ok(json!({ "blocks": 0, "frame": null }));
    };
    let tick = tick.unwrap_or(first.first);
    let block = reader.state_block_at(tick).ok_or_else(|| {
        RpcError::new(
            code::INVALID_PARAMS,
            format!("the state track holds ticks {} to {}", first.first, last.end() - 1),
        )
    })?;
    let frames = reader.read_state(&block).map_err(|e| unavailable(format!("{e:#}")))?;
    let frame = frames
        .get((tick - block.first) as usize)
        .ok_or_else(|| unavailable(format!("state block at tick {} is short", block.first)))?;
    let frame = if detail {
        serde_json::to_value(frame).map_err(|e| unavailable(e.to_string()))?
    } else {
        json!({
            "tick": frame.tick,
            "objects": frame.objects.len(),
            "players": frame
                .players
                .iter()
                .map(|p| json!({ "id": p.id, "name": p.name, "team": p.team, "unit": p.unit }))
                .collect::<Vec<_>>(),
            "events": frame.events.len(),
            "effects": frame.effects.len(),
            "sounds": frame.sounds.len(),
        })
    };
    Ok(json!({
        "blocks": blocks.len(),
        "first": first.first,
        "last": last.end() - 1,
        "stored_bytes": blocks.iter().map(|b| u64::from(b.len)).sum::<u64>(),
        "frame": frame,
    }))
}
