//! The socket: one JSON-RPC line a request, answered in order, as the
//! game's agent does (docs/extensions/agent/agent-api.md). A thread reads
//! each connection and another writes it, so a client that does not read
//! its events holds up nobody else.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};

use agent_proto::host_window::{self, ResizeParams, WindowState};
use agent_proto::local_socket::{UnixStream, listen};
use agent_proto::picture as picture_wire;
use agent_proto::{At, Boundary, LoadState, Phase, Request, Response, RpcError, code};
use agent_proto_render::{FrameCaptureParams, ViewParams};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::picture::Pictures;
use crate::state::Shared;
use crate::wire::{self, State, method};

/// Lines waiting for a connection's writer at most: an event past it is
/// dropped, an answer waits.
const LINES: usize = 64;

/// What the connections answer from.
pub struct Server {
    pub shared: Arc<Shared>,
    pub pictures: Arc<Pictures>,
    connections: AtomicU64,
}

impl Server {
    pub fn new(shared: Arc<Shared>, pictures: Arc<Pictures>) -> Arc<Self> {
        Arc::new(Self {
            shared,
            pictures,
            connections: AtomicU64::new(0),
        })
    }

    /// Listens at `path` on a thread of its own.
    pub fn listen(self: &Arc<Self>, path: &Path) -> std::io::Result<()> {
        let listener = listen(path)?;
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("level-view socket".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let me = Arc::clone(&me);
                    // A thread that does not start drops the stream: the client
                    // reads the end of it.
                    let _ = std::thread::Builder::new()
                        .name("level-view connection".into())
                        .spawn(move || me.serve(stream));
                }
            })?;
        Ok(())
    }

    fn serve(&self, stream: UnixStream) {
        let conn = self.connections.fetch_add(1, Ordering::Relaxed) + 1;
        if let Ok(mut out) = stream.try_clone() {
            let (lines, queued) = sync_channel::<String>(LINES);
            let writer = std::thread::Builder::new()
                .name("level-view replies".into())
                .spawn(move || {
                    for mut line in queued {
                        line.push('\n');
                        if out.write_all(line.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            if writer.is_ok() {
                self.read(conn, stream, &lines);
            }
        }
        self.pictures.close_conn(conn);
        self.shared.poke();
    }

    fn read(&self, conn: u64, stream: UnixStream, lines: &SyncSender<String>) {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            if line.trim().is_empty() {
                continue;
            }
            let (response, start) = match serde_json::from_str::<Request>(&line) {
                Err(e) => (
                    Some(Response::err(
                        Value::Null,
                        RpcError::new(code::PARSE, e.to_string()),
                    )),
                    None,
                ),
                Ok(request) => {
                    let (answer, start) =
                        match self.answer(conn, &request.method, request.params, lines) {
                            Ok((value, start)) => (Ok(value), start),
                            Err(e) => (Err(e), None),
                        };
                    let response = request.id.map(|id| match answer {
                        Ok(value) => Response::ok(id, value),
                        Err(e) => Response::err(id, e),
                    });
                    (response, start)
                }
            };
            if let Some(text) = response.and_then(|r| serde_json::to_string(&r).ok())
                && lines.send(text).is_err()
            {
                return;
            }
            // The reply is on its way: the picture's frames may follow it.
            if let Some(id) = start {
                self.pictures.start(id);
                self.shared.poke();
            }
        }
    }

    /// One call's answer, and the picture whose frames start after it.
    fn answer(
        &self,
        conn: u64,
        name: &str,
        params: Value,
        lines: &SyncSender<String>,
    ) -> Result<(Value, Option<u64>), RpcError> {
        let plain = |value: Value| Ok((value, None));
        match name {
            method::OPEN => {
                let serial = self.shared.open(read(params)?)?;
                plain(json!(wire::Opened { serial }))
            }
            method::STATUS => plain(json!(self.shared.status())),
            method::BSP_PICTURE => {
                let pixels = self
                    .shared
                    .bsp_picture(read(params)?)?
                    .recv()
                    .map_err(|_| RpcError::new(code::SHUTDOWN, "level-view is closing"))??;
                plain(json!({"rgba": rgba_hex(&pixels)}))
            }
            method::LOOK => {
                self.shared.look(read(params)?)?;
                plain(json!({}))
            }
            method::PLACE => plain(json!({"placements": self.shared.place(read(params)?)?})),
            method::LIFE => plain(json!({"placements": self.shared.life(&read(params)?)?})),
            method::EYES => {
                self.shared.eyes(read(params)?)?;
                plain(json!({}))
            }
            method::BODIES => plain(json!({"bodies": self.shared.bodies(read(params)?)?})),
            method::IMAGE => {
                self.shared.image(&read(params)?)?;
                plain(json!({}))
            }
            method::DRESS => {
                self.shared.dress(&read(params)?)?;
                plain(json!({}))
            }
            method::AIR => {
                self.shared.air(read(params)?)?;
                plain(json!({}))
            }
            method::WATER => {
                self.shared.water(read(params)?)?;
                plain(json!({}))
            }
            method::GROUND => plain(json!({"blocks": self.shared.ground(&read(params)?)?})),
            method::PLANTS => plain(json!({"plants": self.shared.plants(&read(params)?)?})),
            method::STAND => plain(json!({"pieces": self.shared.stand(&read(params)?)?})),
            method::SPARE => {
                self.shared.spare();
                plain(json!({}))
            }
            agent_proto_render::method::RENDER_VIEW
            | agent_proto_render::method::RENDER_VIEW_LIVE => {
                let params: ViewParams = read(params)?;
                self.shared.view(&params)?;
                plain(if params.reset {
                    json!({"reset": true})
                } else {
                    json!({})
                })
            }
            host_window::method::RESIZE => {
                let request = read::<ResizeParams>(params)?.request()?;
                let Some(size) = request.size else {
                    return Err(RpcError::new(
                        code::UNAVAILABLE,
                        "level-view has no window to make fullscreen: give a size",
                    ));
                };
                self.shared.resize(size);
                plain(json!(WindowState {
                    width: size.0,
                    height: size.1,
                    fullscreen: false,
                    scale: 1.0
                }))
            }
            picture_wire::OPEN => {
                let params = read(params)?;
                let events = lines.clone();
                let opened = self.pictures.open(
                    conn,
                    &params,
                    Box::new(move |line| events.try_send(line).is_ok()),
                )?;
                let id = opened.id;
                Ok((json!(opened), Some(id)))
            }
            picture_wire::CLOSE => {
                let params: picture_wire::CloseParams = read(params)?;
                if self.pictures.close(params.id) {
                    self.shared.poke();
                    plain(json!({}))
                } else {
                    Err(RpcError::new(
                        code::GONE,
                        format!("no picture {} is open", params.id),
                    ))
                }
            }
            agent_proto_render::method::RENDER_CAPTURE => {
                let params: FrameCaptureParams = read(params)?;
                if params != FrameCaptureParams::default() {
                    return Err(RpcError::new(
                        code::INVALID_PARAMS,
                        "level-view captures the picture it shows and takes no params: set the look with level.look",
                    ));
                }
                let reply = self
                    .shared
                    .capture()?
                    .recv()
                    .map_err(|_| RpcError::new(code::SHUTDOWN, "level-view is closing"))??;
                plain(json!(reply))
            }
            agent_proto::method::STATUS => plain(json!(self.session())),
            agent_proto::method::METHODS => plain(json!(method::ALL)),
            _ => Err(RpcError::new(
                code::METHOD_NOT_FOUND,
                format!("level-view has no method {name}: it draws a level and runs no game"),
            )),
        }
    }

    /// `session.status` as the game answers it, for a process with no tick.
    fn session(&self) -> agent_proto::Status {
        let status = self.shared.status();
        let opening = status.state == State::Opening;
        // Read again, the level is still on show.
        let shown = status.state == State::Ready || status.shown.is_some();
        agent_proto::Status {
            at: At {
                tick: None,
                ticks: 0,
                activation: 0,
                map_ticks: 0,
                present: status.frames,
                map: status.name,
                mode: None,
                bsp: None,
                phase: if shown {
                    Phase::Gameplay
                } else {
                    Phase::Loading
                },
                paused: true,
                boundary: Boundary::Slice,
            },
            protocol: agent_proto::PROTOCOL,
            fps: None,
            controller: false,
            claimed: false,
            load: opening.then(|| LoadState {
                stage: status.stage.unwrap_or_else(|| "the map".into()),
                fraction: 0.0,
                elapsed_ms: self.shared.opening_for().as_millis() as u64,
            }),
        }
    }
}

/// Encode a picture on the socket thread, in one allocation.
fn rgba_hex(pixels: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(pixels.len() * 2);
    for &byte in pixels {
        hex.push(DIGITS[usize::from(byte >> 4)] as char);
        hex.push(DIGITS[usize::from(byte & 15)] as char);
    }
    hex
}

/// A call's params; none at all reads as `{}`.
fn read<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
}

#[cfg(test)]
#[test]
fn bsp_picture_rgba_is_lowercase_hex() {
    let bytes: Vec<u8> = (0..=255).collect();
    assert_eq!(rgba_hex(&bytes), agent_proto::raw::to_hex(&bytes));
}
