//! The agent's view of the menu pointer (docs/extensions/agent/agent-api-input.md,
//! "pointer"): `pointer.set`, `pointer.click`, `pointer.scroll` and
//! `pointer.state`. They drive the same `input::pointer` slots a mouse or a
//! VR hand does, so the [`crate::pointer_tap`] hit-tests, walks the focus and
//! presses A or B at the guest's own pad reads; nothing here writes the pad.

use std::sync::Arc;

use agent::{Access, Agent};
use agent_proto::{Boundary, RpcError, code, method};
use guest_layout::memory::GuestMemory;
use input::pointer::{Button, HANDS, PointerId, Pointers, SLOTS};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::pointer_tap::{self, TapShared, Under};

type Slots = Pointers<SLOTS>;

/// Which pointer: the mouse, or a VR hand.
#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Debug)]
enum Which {
    #[serde(rename = "mouse")]
    Mouse,
    #[serde(rename = "hand0")]
    Hand0,
    #[serde(rename = "hand1")]
    Hand1,
}

impl Which {
    fn id(self) -> PointerId {
        match self {
            Self::Mouse => PointerId::Mouse,
            Self::Hand0 => PointerId::Hand(0),
            Self::Hand1 => PointerId::Hand(1),
        }
    }
}

fn name(id: PointerId) -> String {
    match id {
        PointerId::Mouse => "mouse".into(),
        PointerId::Hand(h) => format!("hand{h}"),
    }
}

fn id_of(which: Option<Which>) -> PointerId {
    which.map_or(PointerId::Mouse, Which::id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    pointer: Option<Which>,
    /// `null` (or absent) takes the pointer off the screen.
    pos: Option<[f32; 2]>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Btn {
    Primary,
    Secondary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClickParams {
    pointer: Option<Which>,
    button: Btn,
    pos: Option<[f32; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollParams {
    pointer: Option<Which>,
    notches: f32,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct StateParams {
    pos: Option<[f32; 2]>,
}

fn bad(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}

fn parse<T: for<'a> Deserialize<'a>>(v: Value) -> Result<T, RpcError> {
    serde_json::from_value(v).map_err(|e| bad(e.to_string()))
}

fn check_pos(pos: Option<[f32; 2]>) -> Result<(), RpcError> {
    match pos {
        Some([x, y]) if !((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)) => Err(bad(
            "pos is [u, v] in 0 to 1 over the presented frame, top-left origin",
        )),
        _ => Ok(()),
    }
}

fn kind_name(k: pointer_tap::Kind) -> &'static str {
    match k {
        pointer_tap::Kind::Row => "row",
        pointer_tap::Kind::Button | pointer_tap::Kind::Panel(_) => "button",
        pointer_tap::Kind::Tabs => "tabs",
    }
}

fn under_json(u: &Option<Under>) -> Value {
    match u {
        None => Value::Null,
        Some(u) => json!({
            "target": u.target.token, "screen": u.target.id, "widget": u.widget,
            "kind": kind_name(u.kind), "list": u.list, "row": u.row, "rect": u.rect,
        }),
    }
}

fn under_at(m: &dyn GuestMemory, shared: &TapShared, pos: Option<[f32; 2]>) -> Option<Under> {
    pointer_tap::hit(m, pos?, shared.output())
}

fn set(slots: &Slots, shared: &TapShared, m: &dyn GuestMemory, p: SetParams) -> Result<Value, RpcError> {
    check_pos(p.pos)?;
    slots.set_pos(id_of(p.pointer), p.pos);
    Ok(json!({ "under": under_json(&under_at(m, shared, p.pos)) }))
}

fn scroll(slots: &Slots, p: ScrollParams) -> Result<Value, RpcError> {
    let id = id_of(p.pointer);
    if !p.notches.is_finite() || p.notches.abs() > 100.0 {
        return Err(bad("notches is a finite number, at most 100 either way"));
    }
    if !slots.menu_up() {
        return Err(RpcError::new(code::UNAVAILABLE, "no menu takes the pointer"));
    }
    if slots.active() != id {
        return Err(RpcError::new(
            code::UNAVAILABLE,
            format!("{} is not the active pointer; set or click it first", name(id)),
        ));
    }
    slots.add_scroll(id, p.notches);
    Ok(json!({ "pointer": name(id), "notches": p.notches }))
}

fn state(slots: &Slots, shared: &TapShared, m: &dyn GuestMemory, p: StateParams) -> Result<Value, RpcError> {
    check_pos(p.pos)?;
    let active = slots.active();
    let pos = p.pos.or_else(|| slots.pos(active));
    let pointers: Vec<Value> = std::iter::once(PointerId::Mouse)
        .chain((0..HANDS as u8).map(PointerId::Hand))
        .map(|id| {
            json!({
                "pointer": name(id), "pos": slots.pos(id),
                "primary": slots.held(id, Button::Primary),
                "secondary": slots.held(id, Button::Secondary),
            })
        })
        .collect();
    let focus = crate::ui_audit::pointed(m).map(|f| {
        json!({ "target": f.target.token, "screen": f.target.id, "widget": f.leaf,
                "list": f.list, "row": f.row })
    });
    Ok(json!({
        "menu_up": slots.menu_up(), "active": name(active), "pointers": pointers,
        "under": under_json(&under_at(m, shared, pos)), "focus": focus,
        "pending": shared.pending(),
    }))
}

/// A button the agent holds down until the click is answered or dropped.
struct Held<'a> {
    slots: &'a Slots,
    id: PointerId,
    button: Button,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.slots.set_button(self.id, self.button, false);
    }
}

/// A click the tap has been given: answered once the tap has held and
/// released the pulse, or has given up walking the focus to the widget.
struct Click {
    shared: Arc<TapShared>,
    reads: u64,
    delivered: u64,
    result: Value,
}

impl Click {
    /// `None` until the tap has read the press and either finished or dropped it.
    fn poll(&self) -> Option<Value> {
        if self.shared.reads() <= self.reads {
            return None;
        }
        let done = self.shared.delivered() > self.delivered;
        if !done && self.shared.pending() {
            return None;
        }
        let mut v = self.result.clone();
        v["delivered"] = json!(done);
        if !done {
            v["reason"] = json!("the focus did not reach the widget, or the screen changed");
        }
        Some(v)
    }
}

/// Checks the click and presses the button. The caller keeps `Held` until the
/// click is answered.
fn begin_click<'a>(
    slots: &'a Slots,
    shared: &Arc<TapShared>,
    m: &dyn GuestMemory,
    p: ClickParams,
) -> Result<(Click, Held<'a>), RpcError> {
    check_pos(p.pos)?;
    let id = id_of(p.pointer);
    let owner = crate::ui_audit::pointed(m)
        .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "no menu takes the pointer"))?;
    if shared.pending() {
        return Err(RpcError::new(code::BUSY, "the pointer has input in flight"));
    }
    let (button, result) = match p.button {
        Btn::Secondary => (
            Button::Secondary,
            json!({ "button": "secondary", "pointer": name(id), "target": owner.target.token,
                    "widget": null, "row": owner.row }),
        ),
        Btn::Primary => {
            let pos = p.pos.or_else(|| slots.pos(id)).ok_or_else(|| {
                bad("the pointer has no position; pass pos or call pointer.set first")
            })?;
            let u = pointer_tap::hit(m, pos, shared.output())
                .ok_or_else(|| RpcError::new(code::GONE, "nothing is under the pointer"))?;
            (
                Button::Primary,
                json!({ "button": "primary", "pointer": name(id), "target": u.target.token,
                        "widget": u.widget, "row": u.row }),
            )
        }
    };
    let click = Click {
        shared: shared.clone(),
        reads: shared.reads(),
        delivered: shared.delivered(),
        result,
    };
    if p.pos.is_some() {
        slots.set_pos(id, p.pos);
    }
    slots.set_button(id, button, true);
    Ok((click, Held { slots, id, button }))
}

pub fn install(agent: &Agent) {
    let shared = TapShared::global();
    let slots = input::pointer::global();
    {
        let shared = shared.clone();
        agent.add_game_method(method::POINTER_SET, Access::Act, move |params, ctx| {
            let p: SetParams = parse(params)?;
            ctx.read_guest(|m| set(slots, &shared, m, p))?
        });
    }
    agent.add_game_method(method::POINTER_SCROLL, Access::Act, move |params, _| {
        scroll(slots, parse(params)?)
    });
    {
        let shared = shared.clone();
        agent.add_game_method(method::POINTER_STATE, Access::Read, move |params, ctx| {
            let p: StateParams = if params.is_null() { StateParams::default() } else { parse(params)? };
            ctx.read_guest(|m| state(slots, &shared, m, p))?
        });
    }
    agent.add_game_method(method::POINTER_CLICK, Access::Act, move |params, ctx| {
        let p: ClickParams = parse(params)?;
        if ctx.at.boundary != Boundary::Tick || ctx.at.paused {
            return Err(RpcError::new(code::UNAVAILABLE, "requires a running game tick"));
        }
        let (click, held) = ctx.read_guest(|m| begin_click(slots, &shared, m, p))??;
        let mut held = Some(held);
        ctx.defer_for(
            agent::DEFER_TICKS_MAX,
            agent::MenuPad::TIMEOUT,
            Box::new(move |_| {
                let v = click.poll()?;
                held.take();
                Some(Ok(v))
            }),
        );
        Ok(Value::Null)
    });
}

#[cfg(test)]
#[path = "pointer_agent_tests.rs"]
mod tests;
