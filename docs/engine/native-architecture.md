# Native game architecture

Status: Design. The desktop game still runs guest code. The table below maps the intended owners to the code that exists.
Code: [desktop entry](../../crates/apps/cli/src/main.rs), [boot](../../crates/apps/boot/src/lib.rs), [world](../../crates/engine/sim-world/src/lib.rs).
Tests: [tick comparison](../../crates/engine/sim-bridge/src/tick/differential.rs), [image checks](../../crates/apps/boot/src/registration/tests.rs).
Switch: none.

## One game session

The application builds a session from a level, rules and a seed. A session owns
one world, one simulation clock and the resources for that level. Starting a
second session in the same process gives it different players, queues, random
streams and clocks.

```text
                  main
                   │
          load level and rules
                   │
 input ───┐        ▼
 network ─┼─► commands for tick N
 replay ──┘        │
                   ▼
           session.advance
           ┌───────────────┐
           │ world         │◄── immutable level data
           │ ordered steps │
           └───────┬───────┘
                   │ completed tick
        ┌──────────┼─────────────┐
        ▼          ▼             ▼
   state hash   view data     events
   save/replay  scene, HUD    audio, feedback
   replication  renderer      host services
```

The desktop loop gathers input, advances the simulation for each due tick
and presents the latest completed state. Rendering twice between ticks
does not advance gameplay. The dedicated host runs the same tick without
a display, and Studio can build a scene without running a match.

## Follow one action

A player presses fire. The input adapter records a command for a particular
tick and player. A replay supplies that same command without a controller.

1. The weapon system checks ammunition and cooldown, spends the round
   and requests a projectile through the object system.
2. Physics advances the projectile. A hit identifies its target with a
   typed handle, valid for that object's lifetime.
3. Damage resolves the hit. Match rules award points from the result.
   The simulation records the outcome once, even with multiple local views.
4. The HUD reads ammunition and scores from the completed tick. Audio
   receives a shot event. Each camera builds its own view of the same world.

The order of writes belongs to the tick. A result needed by the next step
travels as a return value or through a store the step can read. Events
carry results out to independent consumers. A renderer cannot award a
point, and a sound device cannot change a simulation random stream.

## Package boundaries

Choose a package by the state it owns and what can be tested independently.
A feature's data, rules, operations and tests live together. A private
module is enough when splitting a package would force both halves to share
their mutable internals.

| Owner in the design | Public contract | Existing code to keep or separate |
|---|---|---|
| Application | Select a game, open a level, run a session and shut it down | Keep command parsing in `cli`. Move feature implementations out of `boot`. |
| Session | Own the clock, world, level lifetime and tick order | Keep scheduling in `sim-game`. Separate the host integration in `sim-bridge::tick` from `engine::sim_tick`. |
| World | Typed handles, stores, deterministic randomness, save and restore | Keep `sim-world` and `sim-section`. Move shared process state into the session that uses it. |
| Gameplay | Players, actors, objects, scripts, rules and their state transitions | Extend `sim-players`, `sim-ai`, `sim-objects`, `sim-script` and `sim-game`. Separate guest reads from the rules in `engine`. |
| Physics | Bodies, contact resolution and spatial queries | Keep `sim-havok` and `sim-collision`. Retire the guest conversions in `sim-collision-bridge` as callers take typed inputs. |
| Animation and effects | Animate a pose, advance an effect and publish visible state | Keep `sim-anim` and `sim-effects`. Replace reads in `engine::sim_anim` and `engine::sim_effects` with typed level and world data. |
| Presentation | Produce a scene per camera, then render it | Keep `frame-scene` and `native-render`. Replace the guest inputs of `scene-extract` with world views. |
| UI and sound | Own screen navigation, per-seat state, sound instances and playback requests | Use `ui-prim`, `hud-kit-core` and `sim-sound`. Keep guest dispatch in `screen-bridge` and audio adapters only during migration. |
| Multiplayer | Supply ordered input and replicate committed state | Keep replication in `sim-net` and transport in `live`. Socket timing stays outside the tick. |
| Platform | Devices, files, clocks and windows | The application passes the services each consumer needs. Gameplay tests use ordinary Rust values. |

The intended package graph has no general-purpose `engine` or `sim-bridge`
dependency. Shared types belong to the package that defines their meaning.
Use concrete Rust functions for fixed systems and small traits at genuine
substitution points such as storage and audio output.

## Removing the guest

A subsystem can migrate one operation at a time. Give the operation a
typed Rust interface and test it against ordinary inputs. While a guest
caller exists, a small adapter reads its arguments, calls the operation
and commits the result in the required order.

| Check | Evidence |
|---|---|
| Behaviour matches | Compare the adapter and the reference at calls, returns and relevant faults. Test the rules separately without an executable. |
| Native callers own the operation | Direct calls take typed arguments. The guest address, register layout and memory offsets stay in the adapter. |
| The lifted body is gone | Check installation in every profile and compare the actual image inventories, including retained indirect targets. |
| The adapter can go | All callers use the typed operation. Delete its registration, memory translation and any mirrored state. |
| The game runs independently | Load, play, save, restore and replay a match without a guest CPU, guest memory or a generated image. Check the host and local views against the same recorded inputs. |

A zero function count proves only the image check. The runtime dependency
check and the independent match run are separate requirements. Original
instructions remain useful in offline comparison tests. Imported assets
remain inputs to the game.

See [crate structure](../dev/crate-structure.md) for the current package
rules and [simulation ownership](sim-world/sim-world-design.md) for store
access and save boundaries.
