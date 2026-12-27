# crates/apps

What links a binary: the composition root, the desktop shell, the `h2` command line, the editor and the embedded hosts for Apple devices and the Xbox. An app crate may depend on every other domain and nothing depends on it, so this is where the whole game is wired together. The rules are in [crate-structure.md](../../docs/dev/crate-structure.md) and are checked by `cargo xtask crate-graph layers --check`.

| Crate | What it is |
|---|---|
| [`app`](app/) | The host shell: window, presentation, input, audio device and guest-thread lifecycle. |
| [`app-icon`](app-icon/) | The dock icon for the unbundled Mac windows. |
| [`boot`](boot/) | The composition root: runs a built module with the kernel, the hooks and every feature attached. |
| [`cli`](cli/) | The `h2` binary and all its commands. |
| [`device-link`](device-link/) | What a person's computer and the game on their own device say to each other. |
| [`device-play`](device-play/) | Playing on a person's own iPhone, iPad, Apple TV, Quest or Xbox, and following the game there. |
| [`h2host`](h2host/) | The Rust half of the tvOS and iOS apps. |
| [`level-view`](level-view/) | One level drawn by the renderer in a process of its own, with no game: Studio's World before the game is up. |
| [`live-mirror`](live-mirror/) | The editor's live object and player stream from a paired game: sample store and interpolation. |
| [`studio`](studio/) | The `h2studio` binary: the editor suite on Dear ImGui and wgpu. |
| [`studio-proto`](studio-proto/) | The studio agent API's names, short forms and client. |
| [`studio-web`](studio-web/) | Studio in the browser: the wasm module of the editor at /editor/. |
| [`uwp-host`](uwp-host/) | The Xbox (UWP, Dev Mode) app and the Mac-side packaging helpers. |
