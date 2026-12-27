# vr-grip

The VR grip document: the grip the right hand holds the equipped weapon by
(`VrGripDoc`, the `vr-grip` content item) and the wire types of the
`vr.grip`, `vr.grip.set` and `vr.grip.reset` agent calls. `sight` is a
weapon's scope (`VrSightDoc`, `content/vr/sights`). It depends on
`serde` only, so the renderer, Studio and the workspace read the document
without the agent API's socket code.

## Where it sits

The `formats` domain. `agent-proto` keeps the method names; it does not
re-export these types.

## Docs

- [VR head look](../../../docs/extensions/game/vr-head-look.md), "Editing the grip live"
- [Agent API input](../../../docs/extensions/agent/agent-api-input.md), "vr.grip"
