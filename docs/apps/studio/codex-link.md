# Codex link: the account that makes Studio's pictures

Status: Built (headless and API; the menu's painting in a windowed Studio is not verified). Code: `crates/apps/studio/src/codex_link.rs`, `src/api/codex.rs`, `src/ui/codex_menu.rs`, `src/app/new_asset.rs`. Tests: `src/codex_link/tests.rs`, `src/api/tests/new_asset_tests.rs`. Switches: `H2_CODEX`, `H2_IMAGEGEN_CODEX_MODEL`, listed in [switches.md](../../runtime/switches.md).

```
Account menu ──► Codex ──┬─ Installed?  codex --version
                         ├─ Signed in?  codex login status      (the answer, never the credentials)
                         ├─ Sign in     codex login             (the CLI opens the browser)
                         ├─ Sign out    codex logout
                         ├─ Model       a picker: Default | gpt-6.2-astra | ...   saved in <data>/studio/codex.json
                         └─ Test        one 64 x 64 picture through the image source
```

Codex is the default image source ([image generation](agent-api/agent-api-media.md#generating-images)): the CLI on the user's ChatGPT sign-in draws, with no API key. The link is Studio's side of that account. Studio asks the CLI who is signed in and tells it to sign in or out. It never opens `~/.codex` for credentials, never stores a token and prints none.

## Pieces

| Piece | Where | Does |
|---|---|---|
| `Status`, `probe` | `codex_link.rs` | `--version` and `login status` read into installed, version, signed in, account kind (`chatgpt`, `api_key`, `other`) and a `fix` line for what to do next |
| `CodexLink` | `codex_link.rs`, `App::codex` | The program (`H2_CODEX`, default `codex`), the saved model, the cached status, an open sign-in. One per app, shared with the source and the provider |
| `Linked` | `codex_link.rs` | The `ImageSource` Studio uses unless `H2_IMAGEGEN` says another. Each run builds `CodexCli` from the link's program and model, so a model chosen in the menu is used by the next picture |
| `CodexProvider` | `codex_link.rs` | The same run as an `ai.*` provider: id `codex`, kind `image`, cloud, no dollar cost. The hub holds it from the first `ai.generate` or `ai.estimate` that names it |
| Menu | `ui/codex_menu.rs` | The **Codex** section under the Live account, with its own heading: a line on what it does, one status line (`Signed in with ChatGPT · codex-cli 9.9.9`), Sign in, Sign out or Cancel sign-in, the **Model** as a short picker (Default and the suggested models), then Test and New picture.... `shell.menus` lists it as `codex` (menu Account). The status is read on a thread (`refresh_if_stale`), so opening the menu never waits on the CLI |

## Rules

| Rule | Detail |
|---|---|
| Model | The saved model wins over `H2_IMAGEGEN_CODEX_MODEL`; neither set is Codex's own default. A name is letters, digits and `- . _ : /`, at most 80, not starting with `-`; anything else is refused |
| Sign in | `codex login` runs as a child with no pipes. A second press while one is open is `codex.busy`; Cancel kills it; one left open ten minutes is stopped. When it ends the cached status is dropped and read again |
| Sign out | `codex logout`, then a fresh status. Signed out already is not an error |
| Missing or signed out | Every action that would draw (`asset.new`, `codex.test`) is refused before a job with `codex.missing` or `codex.signed_out` and the fix in the message and in `data.fix`. A job that fails later says why (`missing`, `unauthenticated`, `quota`, `no_image`) and the same fix |
| Owner | `codex.sign_in`, `codex.sign_out` and `asset.new.keep` are `scope::OWNER_ONLY`: the Chat cannot change the owner's account |
| An API key | `codex login status` for a key reads `api_key`; the menu says pictures need a ChatGPT sign-in |
| Tests | `CodexLink::default` under `cfg(test)` points at a program that does not exist; tests give it a fake `codex` script. No test runs Codex or opens a browser |

## Methods

[agent-api-media.md](agent-api/agent-api-media.md#codex-and-new-picture) lists `codex.status`, `codex.model`, `codex.sign_in`, `codex.sign_out` and `codex.test`, and the `codex` row of `ai.providers`. Each menu button runs the same code as its method.

## Not verified

The menu painted in a windowed Studio. `codex login` through a real browser and `codex logout` against a real account. The wording of `codex login status` for accounts other than ChatGPT and an API key.
