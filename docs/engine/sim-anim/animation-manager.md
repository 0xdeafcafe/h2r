# Animation channel manager and graph lookup

Every manager and graph row (114 bodies, with the
unit pose, aim and first-person filter entries) replaces its guest body
outright and owns its Rust continuations. The group's hooks
(`sim_bridge::sim_native`, `install_anim_bodies`) are `replaces_guest`,
name no resume site and install whatever the image exports: the lift leaves
every row's body out.

The channel manager selects, advances and blends the channels on a guest
object. Its entry points and graph helpers are registered by
`crates/engine/engine/src/sim_anim/manager.rs`. Each body declares its
entry, instruction range and return selectors.

The phase 1d hooks install with the animation group.
See [switches.md](../../runtime/switches.md).

## Calls and continuations

Rust continuations cover ABI entry points for channel advance (`1c66a0`), base-pose
sampling (`1c6f60`), channel selection for sampling (`1cd590`) and the
graph entries below. A continuation receives the live CPU and guest memory
after each callout. A segment that declines panics with its entry and
reason. The differential tests call the lifted entries directly as the
reference.

`sim_anim::manager_channels` computes the loop-frame interval, playback
rate class and channel mix on transient values gathered from the current
frame. Threshold reads follow the guest's comparison order. The adapter
reads the channel again after a callback.

The first-person row uses `engine::animation_manager` to initialise its
weapon manager, resolve named tracks, bind channels and set frames. The
unit and first-person rows share typed channel reset, tick, absolute frame
advance and manager update. The update rereads clip identity after event
callbacks and rereads the loop start before dispatching the wrapped interval.

The operations run on any `players_phases::Host`: the first-person row's
callout handle or a plain `Cx`. They also hold the manager's small leaves
(the timers `1d9320` and `1cd4e0`, the channel test `b6760`, the graph
`1cc2d0` and the node lookup `1cbde0`), and `animation_manager::GUEST_CALLS`
lists what they still call in the guest.

The pose entry `1cd510` selects a bound override, a fully weighted
secondary, or a primary clip. The sampling entry `1cd590` can also mix
the secondary and primary, in that order. The typed selection in
`sim_anim::manager_channels` uses the adapter's live channel and threshold
reads. The adapter checks the live pose mask again after an override
sample before calling the translation helper.

The event dispatcher `1c7450` walks typed frame, sound and effect
records over the half-open window `[low, high)`. Resource references
filter on object flags and playback direction. Each callback gets its
own record in the guest frame. The dispatcher reloads the endpoints and
reads subsequent records after the callback.

The object consumer `bf600`
routes sound, effect and biped events. The first-person callbacks `166d50`
and `166d62` select a hand for the sound consumer `166cd1`. Its slot
records the sound handle and current frame after playback starts.
The World holds a decoded event payload while its source bytes are valid.

Channel advance can write the packed clip at channel `+4`, playback flags
at `+0x11`, event masks at
`+0x14` and `+0x16`, and speed at `+0x18`. It checks the saved clip
against the live channel before calling `1c6560` to commit the frame at
`+0x1c`. The comparison includes the stack slots holding the saved clip,
frame intervals, callback arguments and return addresses.

Each segment commits its CPU and ordered stores. A call or tail jump to
another manager row runs the callee in the same invocation
(`sim_bridge::sim_native::run_rows`, `impl.sim.anim-direct`, on): the
retail return address stays on the guest stack, as the retail call leaves
it, and the callee's return to it resumes the caller there. A row whose
point another feature hooks too is called through its chain. A call to a
guest callee, and with the switch off every call, goes through a runner
continuation (`port_callout::finish`): the segment's return address is
replaced by the continuation's token, and the return resumes the same row
in Rust at the selector the segment named, so no row resumes in guest
text. A direct callee's tail jump to guest code becomes its caller's call. The channel
and graph records stay in guest RAM across callbacks, including the resource
request and RNG paths. A callback can replace a channel or change an alias
before the caller reads it again.

A declined segment panics (`anim <entry>: float at <pc>`, or `anim <entry>:
fault at <pc>: <why>` with the access the plan refused, from
`sim_native::take_decline`); no guest runs it.
`sim_native::plan` indexes long store logs by physical address so reads
through guest aliases see pending channel copies.

The XBE loader maps each image page as its own mapping
(`runtime::loader::load_xbe_with`), so a body's text, or a load or store,
can cross from one mapping into the next. The plan takes the text page
by page into at most six physical spans, and splits such a load or store
at the page boundary. The kernel maps committed virtual memory page by
page as well.

Every native kernel that compares or indexes physical
ranges takes them through `sim_native::spans::Spans` (one lookup per
page) or `runtime::Guest::contiguous_physical` (adjacent mappings whose storage
runs on). A plan with an access trap installed declines.

## Graph lookup

`1daea0` resolves a packed clip reference, `1dd9d0` walks its preload
dependencies and `1ddb40` constructs the sampling view. The preload
arm decodes clip links and resource indices into a bounded Rust table.
It checks live residency as it follows links and stops at the first cache
request. The next segment reads the graph and current link again.

Writes through physical aliases and changes of guest view or simulation epoch
invalidate the table. Blocks with staged writes use the ordered walk.

The sampling wrappers consume the 12-byte view from `1ddb40`: the
resource data and sizes pointers, node count, frame-info type and frame
count. The typed resource lookup at `1dd7c0` resolves inline data or calls
the cache at `1237e0` and reads the live resource offset on return. The
view stores interleave with register pops, so writes through an alias of
the saved stack frame affect the returned registers.

Action lookup (`1db170`) searches weapon type +4 and overlay lookup
(`1dbc80`) searches weapon type +12. Their typed path cursor (`2963f0`) tries
exact names and `any` through the mode, weapon class and weapon type
blocks. After a match the lookup preloads the clip, then visits the
requested and selected states in the local and inherited graphs.

The transition install (`1cd070`, `animation_manager/transition.rs`) selects
an action clip (`1cc3f0`), finds a transition (`1ccda0`) and an overlay
(`1cccd0`), sets the clip up on a channel (`1cb410`) and predicts the state
(`1ce180`). The select, find, overlay, rearm and predict steps are declared
guest calls; the channel bookkeeping around them is typed.
The weapon state setter `1058b0` reaches the install at its address (`ANIMATION_INSTALL`), which the manager's own body answers.

A request (`1236f0`) ages a resident entry or queues the resource. Get
(`1237e0`) cancels a pending request, resolves or loads the entry and
returns its data address.

The World holds decoded resource handles, ages
and block indices (`manager/resource/state.rs`), each with the physical
address it was read at. A guest write, through any alias, drops the values
on the pages it wrote; the write-watch subscription and the pages it
watches stay (`manager/watch.rs`, `Watch::drain`). A new guest view, a
simulation epoch change or a full table drops them all. The cache still calls the datum services, block allocator, clock, I/O
submission and thread wait services. The data store's size, retail's carve
`123230` and the store sized to the loaded map, is
[animation-cache.md](animation-cache.md).

The World holds decoded signed name blocks for `1dd560`
(`manager/graph/lookup.rs`). A write through a physical alias, a new
guest view or a simulation epoch change invalidates the blocks. They
are derived data outside the World save and hash.

The Rust binary search uses the same midpoints for duplicate and unordered keys.
Blocks with pending writes use ordered reads from the segment journal.

The manager's graph handle is `mgr+0x68`. `1cb0d0` sets it for objects
(`object_new` at `b7f40` and `b8100`, after checking the graph's node count
against the model's) and `Manager::initialize_weapon` for first-person
slots. The action names (`1cc2f0`) index the tag table with it unchecked,
as retail does. `H2_ANIM_GRAPH_TRACE=1` (`manager/graph_trace.rs`) prints
each bind with its owner and verdict, and stops at `1cc2f0` on a handle
that is not a live `jmad`, naming the manager's last bind.

## Verification

The lifted differential `every_manager_entry_and_return_site` checks the
body inventory and return selectors against the original control-flow
graphs. At each reached boundary it compares transfers, registers, flags
and all fixture RAM, including bytes outside the predicted write set.
For the six arm entries it also checks that predicting leaves RAM intact
and compares the prediction to the lifted result.

The `H2_XBE` action and overlay differential follows both versions through the named
searches and preload entry, stubbing the cache request at its call
boundary. The pose and event cases also exercise callback edits to the
pose mask and event records. The chained lookup case exercises a shared
preload hook. The cumulative timing gate is in [sim-rewrite.md](../sim-rewrite.md).
