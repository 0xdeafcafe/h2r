# Sketch to block-out, block-out to concepts, concept to look

Status: In progress. The Sketch read slice is built (`plan.underlay`, `plan.sketch`, `plan.draft`, `review.add` kind `plan_read`, `plan.generate {draft}` and its Accept), and so are its direct-manipulation gestures (the Plan tool, `app::plan_marks`), not yet tried in a window. The concept flow's board is built ([The board](#the-board), [Spend](#spend)): views x candidates, the owner's key, picks and Accept, and settling a paid hold. Depth and normal passes and a scoped agent session are proposed. The Material look and Lighting slices of the look flow are built ([Material look](#material-look), [Lighting](#lighting)); secondary-view overrides, a picked sky, bitmaps and props are proposed.
Code: `crates/apps/studio/src` (native Rust and Dear ImGui; `concepts.rs`, `concepts/passes.rs`, `app/concepts.rs`, `api/concepts.rs`, `ui/concepts.rs`, `ai/budget.rs`; `look.rs`, `look/light.rs`, `app/look.rs`, `api/look.rs`, `ui/look.rs`), `crates/tools/plan-gen`, `crates/tools/blockout-build` (`mood.rs`), `content/blockout/materials.yaml`.
Switch: none.

```text
Owner's sketch   → agent reads a gridded sheet → owner approves the marks
                 → plan-gen → inspect proposed brushes → Accept block-out
Block-out        → pinned camera and surface passes → image source paints clay
                 → compare paintings → owner chooses → Accept concept set
Chosen paintings → measure visible regions → rank materials → optional agent edits
                 → preview exact look patch → Accept look
```

Models read the sketch, paint a view or suggest a look. Studio owns coordinates, identity, ranking, validation and edits. The owner chooses and accepts in the native window. Only the sketch flow changes geometry.

## Implementation boundary

| Piece | Code and contract |
|---|---|
| Plan source | `api/plan.rs` and `app/blockout_plan.rs`. `plan.get {map?}` reads the saved plan. `plan.set {plan,map?}` writes it immediately and classifies tips as `makes`, `unsupported`, `unread`. `plan.check {plan?,map?}` runs the generator without saving. Success includes changed brush IDs, unsupported marks, unread marks and conflicts. A refusal names the problem. |
| Plan proposal | `plan.generate {seed?,only?,draft?,map?}` returns an ID and ready/refused state. `plan.result {id?}` includes the receipt and build check for a ready proposal, with empty `renders`. `plan.accept {id}` checks the open map, the block-out revision and a draft's digest and approval, writes `blockout.yaml`, `plan.receipt.json` and a draft's `plan.yaml`, `sketch.png` and `sketch.yaml` as one block-out undo step (`app/blockout.rs::Blockout::commit_with`), and reports that the map build waits for `blockout.build`. The last accepted receipt is read from `plan.receipt.json`. `plan.discard {id}` drops the proposal. |
| Plan draft | `app/plan_draft.rs` holds one draft a package: the decoded, staged sketch, its calibration (`plan-gen/src/sketch.rs`), the staged plan, its lineage and the owner's approval. `viewport/blockout.rs::paint_plan` draws the sketch, a scale bar and the draft's marks in the Plan layer. Tests `api/tests/plan_draft_tests.rs`, `plan-gen/src/sketch.rs`. |
| Plan drawing and generation | `viewport/blockout.rs::paint_plan` draws marks and labels. `plan-gen/src/generate.rs` makes cover and high ground from four axis-aligned corners, and a footpath ramp from two east/west endpoints. Height, dimensions and hundredth-unit precision must also validate. Tip classification alone does not establish buildability. |
| Cameras and surfaces | `api/view.rs` takes colour snapshots, including `projection: "ortho"` with `axis` and `span`. `viewport/blockout_textured.rs` names the disc maps a pick's shader is read from. In `blockout-build/src/build.rs` the build emits geometry, material indices and each drawn face's owner and role (`Built::owners`; a cut's cap is the cutter's). A snapshot has no brush-role legend; the concept passes (`concepts/passes.rs`) have one. |
| Source document | `blockout-build/src/doc.rs` defines map, base, grid, materials and ordered brushes. `Brush.faces` maps **roles** to materials. A face uses its brush override, then the level default, with a wall fallback for ceilings and a dev fallback. The starter catalogue has three sets of eight picks. Its role descriptions are prose. |
| Light | `content-kit/src/stage/layout.rs::Lights` has sun, fill, flat and dark fields. `blockout.yaml`'s `mood` (`blockout-build/src/mood.rs`) sets the sun, the fill and the sky over the template's; the build (`starter_map::Template::lit_layout`) and the Quick preview (`viewport/blockout_textured.rs::lights`) read it ([blockout.md](blockout.md#mood)). |
| Image source | `imagegen.rs::ImageSource` takes a `GenRequest` with prompt, ordered reference paths, optional edit files, size and work directory. There is no request seed, quality or depth condition. Codex CLI attaches references. OpenAI sends references to its edits endpoint and selects a supported size from the requested aspect. Its configured model and quality are source settings. |
| Image API | `api/image_gen.rs` accepts up to ten references on `image.generate`, a bitmap slot or a size, and optional review metadata. An ordinary start checks busy. `image.variations {bitmap,image?,n?}` starts 1–8 edits of a bitmap. It does not take a kept painting path. Image Accept handles slot edits and job provenance. |
| Accounting and policy | `ai/jobs.rs` runs the separate AI job hub with cache, slots, budget and provenance. `ai/budget.rs` has approximate provider/model/tier prices, monthly caps and a spend ledger. Ordinary `image.generate` does not use this accounting. `ai/policy.rs` permits disc pixels for a cloud provider. Concepts need their own stricter input check. |
| Cards and review | `api/reference.rs` implements list, read, check and capture. Brief assembly and approved-card review are designs in [visual-bible.md](visual-bible.md). `api/review.rs` handles image, screen, tag and `plan_read` items. `review.add` requires kind, title and note. The socket's `review.resolve` and the panel give image, screen and tag verdicts; a `plan_read`, `concept_set` or `look_proposal` verdict is the panel's alone (`Kind::owner_only`). |

## Ownership and Accept

| Owner | Holds | Lifetime |
|---|---|---|
| Studio draft for one package | Sketch bytes and calibration, editable plan, views, keep flags, choices and editable look | Local, outside every package. Editing, approving a read, generating, keeping, dropping and discarding write no package file. Discard drops only the draft. |
| Job store | Pinned inputs, estimates, candidates, renders, reviews, job outcomes and spend | Local. Pin pending review inputs against eviction. After release, unkept images are eligible for cache eviction. Spend survives discard and undo. |
| Map package, under `sources/<map>/` | Sources and outputs named in the current Accept preview | Durable. Kept artwork and pass PNGs travel via the package's Git LFS rules. Use package-relative paths in the manifest and sidecars. |

The sketch, concept and look benches use a scoped agent session. Agents stage drafts, inspect results and request review. Studio binds the package, flow and revision to the review target. Only the window can approve, choose or accept.

Exclude direct writers and verdict paths from this session, including raw `plan.set`, `plan.accept`, `image.apply`, `image.accept` and `review.resolve`. Enforce owner authority for these targets across all sockets, chat tools and generic action forwarding. Built: `review.resolve` refuses a `plan_read`, `concept_set` or `look_proposal` item on every socket and chat tool, since all of them call the same method, and `look.accept` is always refused. Not built: the scoped session itself, so `plan.set` and `plan.accept` stay open to the socket.

The scoped session's design is [Studio agent](studio-agent.md), "Fence 3: the scope".

Accept rechecks the proposal ID, open package, source and destination digests, including externally changed files, under one package edit lock. Stage new bytes with a recoverable transaction recording prior bytes or absence. Publish sources, outputs and receipt as one undo command.


A failed or interrupted commit restores the prior state before reopen. Mark the review accepted only after publication. A repeated Accept returns the original receipt without another edit.

Undo and redo restore the full file set and ownership receipt together, refresh the World and invalidate dependent proposals. A changed destination blocks replay and names the conflict.

Discard, changes requested and stale proposals never publish.

A revised draft gets a new review. A missing cached input requires recapture or regeneration.

### Proposed API and review targets

| Agent entry | Local result | Owner action |
|---|---|---|
| `plan.underlay {map,image,scale,origin,turn}`, `plan.sketch {draft,grid}`, `plan.draft {draft,plan}` (built) | Calibrated sheet, staged marks and validation. `review.add` with kind `plan_read` pins the draft digest. | Approve read or request corrections. |
| `plan.generate {draft}`, `plan.result {id}` (built, without the overlay render or the `blockout_proposal` queue kind) | Ready or refused. Ready includes a top-view overlay and pinned `will_write`. Queue kind `blockout_proposal`. | Accept geometry or discard. |
| `concept.estimate {map?,views?,…}`, `concept.generate {estimate,request_id}`, `concept.result {set}`, `concept.cancel {set}` (built, [The board](#the-board)) | The agent can recommend cells and leave a typed `concept_set` review. | Key, picks, Keep, review kept files and Accept set. |
| `concept.settle {dispatch,outcome}` (built; refused from the socket) | The agent reads a cell's `billing` unknown and its `dispatch`. | Settle the paid hold as charged or not billed. |
| `look.measure {map?,set?,swatches?}`, `look.suggest`, `look.draft {look}`, `look.generate {draft}`, `look.result {id}`, `look.discard {id}` (built for the key view, [Material look](#material-look)); `look.accept` refuses the socket | Queue kind `look_proposal` with the proposal ID, the exact patch and before/after previews. | Confirm each outline, Accept look or request changes. |

Supply `title`, `note` and the typed target on each `review.add`. The agent can observe a verdict with `review.wait {id}`. An expired wait or changes requested leaves the draft unpublished.

## Flow 1: sketch to block-out

| In the Plan bench | Contract |
|---|---|
| Import and calibrate | Accept an owner's PNG or JPEG up to 4096 pixels per side. Decode into a bounded buffer, normalise orientation and stage a PNG. Two distinct in-bounds pixel centres and a positive finite length give world units per pixel. Anchor the lower-left centre at the chosen world origin, flip image Y, then rotate in quarter turns about that origin. Show a scale bar. |
| Read | Proposed `plan.sketch {draft,grid}` returns a local sheet path, image digest and pixel-to-world transform. Label the grid in world units. An owner-requested agent read sends only this original sheet and returns typed marks to the draft. Sketch origin and read provenance belong to Studio's draft envelope. The plan parser rejects extra top-level fields. |
| Correct | Overlay the marks on the same transform. Drag a rectangle for a region, click endpoints for a path, click for a point. Pick a tip, move a handle or delete a mark. Use the same mark operations for the API and gestures. Draft undo restores marks. Built (`app::plan_marks`, `ui/screens/world/blockout/plan.rs`; tests in `api/tests/plan_draft_tests.rs`, not yet run on a window): the **Plan** tool of block-out mode turns the World's camera straight down and brings the Plan bench (`plan:<map>`) forward. Region drags a rectangle, Path clicks points (a double-click or Enter ends it), Point clicks; a press on a mark's handle carries it, Delete removes the picked mark. Each gesture is a `plan_marks::Op`, the one `plan.place` takes, staged as `plan.draft` stages a plan. Points land on hundredths, the frame grows to hold every mark, and a new cover, high-ground or footpath mark takes the study's sizes. The draft's Undo and Redo step its marks while the tool is on or the bench is in front. The bench lists the marks as makes, unsupported or unread, picks a tip from a picker dialog, imports the sketch and sets its two-point scale, and has Generate, Accept and Discard. |
| Check and approve | Run `plan.check` with the staged plan. List each omitted mark with its reason. Preserve ambiguous notes for the owner. The owner compares the sheet and marks, then approves their digest, including sketch, transform and plan. Studio identifies an imported read by its draft lineage. Removing optional agent metadata cannot waive approval. Any edit invalidates approval. |
| Generate and inspect | Feed the approved staged value directly to `plan_gen::generate` with the current document and prior accepted receipt. Display the changed brushes over the sketch, the build check, conflicts, unsupported and unread marks. A refusal or failed candidate build check blocks Accept and leaves the marks editable. A hand-drawn draft skips read approval. |
| Accept | Write `sketch.png`, `sketch.yaml` (transform and read digests), `plan.yaml`, `blockout.yaml` and the generation receipt together. Check both the approved read and the block-out revision. An unsupported-only read offers no geometry change. The owner sees precisely which files and brushes the proposal affects. |

## Flow 2: block-out to concepts

The board is a row a view. The top view is orthographic, straight down and fitted to the block-out's bounds; eye views are given in full or taken from the World's camera. The block-out document has no starts or saved cameras, so the default board is the top view, a fitted three-quarter `overview` and the World's camera. Each view pins its camera (projection, eye, direction, field of view or span, near/far), raster dimensions, renderer version and source revision.

| Local pass | Contract |
|---|---|
| Clay | Render the visible structure in neutral role colours with a plain background. Exclude retail textures, sky, decals, UI and labels. This pass is the sole image input. Send it through `ImageSource` with the concept framing instruction. Ordinary `compose_prompt` calls references style examples and asks to avoid copying the subject. |
| ID + legend | At face emission retain `doc.brushes[f.owner].id` and the computed role for every drawn polygon. A cut cap takes the cutter's ID. Keep the pair through triangulation and batching. Rasterise with the same camera, coverage and depth test as clay. Integer IDs use nearest samples, with no blending or colour conversion. Background and unsupported geometry have reserved IDs. |
| Depth and normals | The first board needs only clay and IDs. For registration refinements, save linear depth with its units and clip range, and normals with their coordinate space. Use silhouettes and depth/normal breaks for alignment checks. Missing coverage remains unknown. |

**Steering.** Use original art direction informed only by Bungie-era Halo 1–3. Card evidence follows the visual bible's narrower capture rule, original Xbox Halo 2, and its cited public Bungie sources. Send approved, current card text and rules, bounded biome/mood/time text and the view constraint to preserve the clay composition. Send no retail picture, arbitrary path or unclassified input. Verify the staged clay digest and renderer recipe before dispatch. Refuse missing approved cards unless the request explicitly sets `unbriefed: true`. Show **Unbriefed** on the board and in provenance.

**Generation.** `concept.estimate` and `concept.generate` take the same views, candidate count, source, applicable quality, cards and steering. Estimate freezes that request and reports total images, hits and new calls. Generate takes its digest and a request ID. Each cell has a distinct address (view and sample ID), so sibling candidates do not collapse into one cache hit. Reuse a completed sample only for identical source/model/configuration, prompt, image digests, size, brief and cell address. Persist the returned bytes. Repeating a provider call need not reproduce them.

| Limit | Board behaviour |
|---|---|
| Images | Default 3 views × 3 candidates = 9 per set. Above 9 requires owner `confirm` bound to this estimate. At most 6 views × 4 candidates = 24. Acquire a set slot before dispatch. A retry or “more like this” with new samples consumes the same allowance and needs a fresh estimate. |
| Codex, default | Select `codex` explicitly for concepts, even when a Keychain API key exists; no source picks OpenAI from a key. Codex CLI uses the owner's ChatGPT sign-in and plan allowance. No per-image money, USD estimate, cap or ledger charge. On `GenError::Quota`, stop scheduling and show the allowance error. Switching to paid generation requires an explicit new request. |
| OpenAI, opt-in | Paid API request using the owner's key. Pin the effective model (default `gpt-image-1`), size and explicit quality for both quote and dispatch. Include image input in the reservation for the effective configuration. The dated price table alone cannot guarantee a bill. Apply the 2 USD set estimate threshold only here. Over the threshold or monthly cap, show each exceeded limit and require the owner's confirmation. Refuse an unpriced configuration. Display estimates as estimates. |
| Concurrent runs and faults | Dispatch one image at a time. Reserve estimated paid spend against the set and shared monthly budget before sending. Count other in-flight reservations. Settle once per dispatch ID, with actual cost if known or a labelled estimate. Unknown billing after timeout or cancellation retains its reservation pending reconciliation. Verified hits make no provider call or charge. |

`concept.result {set}` reports each cell as queued, running, ready, failed or cancelled, with its source and reason. Cancel stops queued dispatches and accounts for work already sent. Preserve completed cells on quota, missing sign-in or partial failure.


Retrying the same request ID resumes its record. Ambiguous submissions require owner review before another charge.

```text
Concepts · quarry        Codex · ChatGPT allowance       3 views × 3
View       Clay        Candidate 1       Candidate 2       Candidate 3
red base   [source]    [painting] Keep   [painting] Key    quota
                       Compare clay / painting · Show region outlines
Kept 2     Key: red base / 2      Override: centre / 1     Accept set
```

Keep and Drop edit the review selection. Only the owner chooses one key and at most one override (pick) per other view, and choosing also keeps the cell.

| Rule | Board behaviour |
|---|---|
| A pick | Waits for a key; refused in the key's view or for another view's painting |
| A new key | Replaces the old one, and takes over its view's pick |
| Clearing the key | Refused while a pick is left |
| Dropping a chosen cell | Refused until its key or pick is cleared or replaced |

**Accept set** publishes a manifest, the kept PNGs and provenance, and the chosen IDs atomically. Accepting a gallery without a key saves the set only. Starting a look requires an accepted key.

```text
concepts/chosen.yaml                  accepted set ID, key and override IDs
concepts/<set>/set.yaml               revision, cameras, brief, steering, source,
                                      output and pass digests, adherence version
concepts/<set>/<view>/                clay, ID + legend, any additional passes used
concepts/<set>/<view>/<sample>.png    kept painting and adjacent .prov.json
```

Store all passes needed to remeasure a kept view, once per view. Record origin, prompt, revised prompt when available, model, input/output digests and accounting basis.

An old set remains viewable if the block-out changes. Measuring it against new geometry requires new passes and a new pick.

## Flow 3: chosen concept to look

A painted pixel has no brush ID. The ID buffer identifies the frontmost **source** surface at that pixel. Use a painting for regional evidence only where the source projection still fits it.

| Step | Rule |
|---|---|
| Register | Compare the raw painting with its pinned clay canvas. Equal aspect allows one recorded uniform resize. A crop, letterbox, aspect mismatch or missing pass prevents automatic sampling. Show the outline overlay at the actual comparison scale. |
| Score adherence | Extract structural contours from the source passes. Extract strong contours from the painting after fixed smoothing and non-maximum suppression. At a fixed comparison resolution, match nearby contours with compatible orientation in both directions. Report matched/source and matched/painting edge fractions and their harmonic mean. Freeze resolution, filters and pixel tolerance with the fixtures. Empty contours yield “insufficient evidence”. Texture and illumination can still fool this score. |
| Qualify each region | Use the visible mask for one `(brush ID, role)`. Require the owner to confirm its outline until held-out fixtures establish the local false-match rate. Score its supported outline locally, erode the sampling mask by the match tolerance, and require minimum remaining samples and boundary coverage. Report coverage and reasons for every skip. A high frame score never promotes a failed local mask. Tiny, occluded, mixed or shifted regions abstain. An unregistered painting can guide mood by eye. |
| Manual swatch | For a shifted painting, the owner can pair a swatch polygon drawn on the art with a slot picked on clay. Store both digests, painting coordinates and slot. Label the correspondence manual. Fully occluded slots are unavailable. |
| Rank | Measure a colour histogram over qualified interior pixels. Compare with starter swatches rendered locally under the same preview light using the share-weighted mean nearest-swatch distance in Oklab, averaged in both directions. Use fixed histogram bins and material ID as the tie-break. Filter by resolvable shader and a curated role-to-pick list. Skip missing swatches. Lit colours are evidence for a shortlist, never a recovered base texture. |
| Combine picks | Pool qualified key-view samples by role for the proposed level defaults. Record the contributing brush IDs and pixel counts. The key supplies the mood. Show every brush inheriting a changed default, including unseen brushes and ceilings inheriting walls. Secondary picks supply overrides only for brush-role regions they see and qualify. Two secondary views disagreeing on a region leave it pending for owner selection. A group is a display grouping only. |
| Scope a change | The writable address is a whole brush role. Carry a face ordinal within the pinned build alongside each ID. Compare visible ordinals with the complete affected-face list, including ceiling fallback. Highlight all faces the edit affects. If a secondary view sees only part of that role and the patch would also repaint hidden faces, withhold the override. A region with no separable write address is reported, never expanded to a whole group. |
| Refine | `look.measure` returns ranked candidates, coverage and skips. `look.suggest` returns a deterministic draft. An agent may refine materials; a change outside the shortlist cites the chosen view's region and a reason. `light` gives the key's sun and fill ([Lighting](#lighting)); a sun or fill the key did not measure needs a reason. Prop and bitmap notes wait for their slices. |

```yaml
# Staged look.yaml fragment. Each row resolves against the pinned source.
defaults: {floor: starter/forerunner_floor}
overrides:
  - {brush: b14, role: wall, material: starter/human_concrete, view: red-base}
suggestions:
  - {brush: b14, note: "Stack crates at the ramp foot"}
```

**Proposal.** Validate the draft against the chosen manifest, source document and local material inventory. Apply a typed patch to a copy. A look writes level `materials` and the mood's `sun` and `fill`; brush `faces` wait for overrides. Compare the remaining document values, including brush order and geometry, for exact equality. Build-check the candidate. A missing brush, impossible role, unresolved material or invalid source refuses the patch by row.

**Hand edits.** Compare current values with the last accepted receipt per address, including absent entries. On first use, preserve explicit authored values. Later, preserve changed or deleted values as conflicts. Show the effective before/after for inherited roles too. Suppress a default or wall fallback change that would override a protected effective value. A conflict stays in the receipt and out of the patch.

**Review.** Proposed `look.generate {draft}` and `look.result {id}` expose the exact patch, conflicts, skipped regions, impacted faces and file list. Draw original, candidate and painting from the pinned camera with a wipe. Changing a material in the bench regenerates and invalidates the prior review. Accept writes the reviewed `look.yaml`, patched `blockout.yaml` and per-address receipt as one package undo step. Draft preview refreshes immediately. Building the playable map remains a separate action.

**Mood and suggestions.** The key's sun and fill are proposed with its materials and written by the same Accept ([Lighting](#lighting)). The preview and the build read the same validated `mood`, and the template's flat and dark stay. The sky's tint is reported; a sky is set by hand (`mood.sky`), and fog is refused. Starting a suggested bitmap job requires a separate spend decision and a review that names its target slot. Prop suggestions identify a location. Neither places content on look Accept.

## The board

The built part of Flow 2: the pinned views of the followed block-out, `n` Codex candidates of each view's clay, the comparison, and the owner's choice and Accept.

```text
concept.estimate → each view's passes drawn and staged, request frozen (digest)
concept.generate → cells painted view-major on a thread: cache hit or one source call each
concept.result   → views, cells, paintings, adherence; read back from the package after Accept
History     → a row a view: clay, then its paintings · Key · Pick · Keep/Drop · Settle · Accept
Accept           → package files + .gitattributes rule, one block-out undo step
```

| Piece | Code and contract |
|---|---|
| Views | `views: [{name, top \| overview \| world \| eye+look/forward, width?, height?}]`, 1 to 6, names `A-Z a-z 0-9 _ -`, each once; `view` is one eye view named `eye`. Default: `top`, `overview`, `world` (`app::concepts::ViewAsk::board`). A view that sees no structure is refused. A cell's address is `<view>/<sample>`. |
| Passes | `concepts/passes.rs` draws clay and ID on the CPU from the build's faces and owners with one camera, coverage and depth test per view (`RECIPE` pins it). `Eye::top` is orthographic, straight down, its span the bounds' with a tenth to spare; `Eye::overview` looks at the bounds' centre from beyond a corner and above. Clay: four role greys under one fixed light, plain background. ID: `id = brush index × 4 + role + 1`, `0` background, stored as RGB; `legend.json` names each ID drawn. Default raster 768×512. |
| Request | `concepts.rs`. Each view's clay is its edit input with a fully editable mask; `references` is empty. The prompt is the brief's text, else the `Unbriefed` line, then `FRAMING` (keep the composition, Bungie-era Halo 1–3 only, no text), then steering (`biome`, `mood`, `time`, 200 characters each, refused when `reference_kit::brief::leak` finds a path, picture name or digest); a top view adds `TOP_FRAMING` (a plan seen from above). A brief must have no proposed card and the cards' current index revision. |
| Count | `candidates` per view, 3 by default; images = views × candidates; above 9 needs `confirm` (`concept.confirm`); 24 at most. |
| Source | Codex whatever the Keychain holds (`H2_IMAGEGEN=fake` swaps the fake in). No USD estimate and no ledger entry: provenance records `{basis: chatgpt_allowance, usd: null}`. `source: "openai"` is the paid run ([Spend](#spend)); nothing switches to it. |
| Cache | `<cache>/studio/concepts/stage/` holds each view's staged passes; `samples/<key>/` each painting, keyed by `concepts::sample_key` (source, prompt, clay and mask digests, size, brief, cell address). Generate refuses a changed block-out or any view's staged pass gone or changed. A quota, sign-in or missing-generator error marks the later cells `not sent`; cells done stay. Cancel marks queued cells cancelled; a sent cell finishes. |
| Adherence | `concepts/adherence.rs` (`adherence/1`), each painting against its own view's passes. ID-boundary contours against the painting's blurred Sobel contours after non-maximum suppression, at 256 px wide, 2 px and 30° tolerance; matched fractions both ways and their harmonic mean. Another aspect is unregistered; no contours is insufficient evidence. Shown, never a gate. |
| Owner | `app::concepts::ConceptAction` (Key, Pick, Keep, Accept, Settle) from History's `concept_set` item (`ui/concepts.rs`, a table of views × candidates). An agent's `review.resolve` accepting it and its `concept.settle` are refused. |
| Accept | Rechecks each staged and cached digest and that `concepts/<set>/set.yaml` is absent, then writes the files below and records them with their prior bytes as one block-out undo step (`Blockout::commit_files`). Only views with a kept painting are written. Undo and redo refuse a file changed since. A repeated Accept answers its receipt. |
| Reopen | `concept.result {set, map}` for a set not in the session reads `set.yaml`, checks each pass and painting digest (`verified`), and answers the key and picks from its `choice`, and `chosen` when `chosen.yaml` names the set. |

```text
sources/<map>/concepts/chosen.yaml              {set, key: <view>/<sample>, overrides: [<view>/<sample>]}, only with a key
sources/<map>/concepts/<set>/set.yaml           revision, views (camera, renderer, pass digests, prompt, size),
                                                brief or unbriefed, steering, source, adherence version,
                                                choice {key, overrides}, samples
sources/<map>/concepts/<set>/<view>/clay.png, id.png, legend.json      once per view with a kept painting
sources/<map>/concepts/<set>/<view>/<sample>.png and <sample>.prov.json (role key, pick or kept)
.gitattributes                                  + sources/*/concepts/**/*.png through Git LFS
```

The `.yaml` files hold JSON text, which YAML reads. Tests: `concepts/tests.rs` (passes of each view, adherence, request rules) and `api/tests/concepts_tests.rs` (the fixtures below, on `imagegen::fake::FakeSource`).

## Spend

`source: "openai"` on `concept.estimate` and `concept.generate` is the only paid source. Codex stays the default and never falls back to it: a Codex quota stops the set, and the paid run is a new request.

```text
estimate → quality required; model = H2_IMAGEGEN_MODEL or gpt-image-1; price + clay input per call
         → quote = calls (images not cached) x per-call; over 2 USD or the cap (spent + held) needs confirm
generate → quote recomputed: changed → refused; each call's quote held (reserve) against the month's cap
thread   → picture → one ledger line · quota/sign-in/missing → hold released · other error → hold kept (unknown)
cancel   → queued cells' holds end at once; the call in flight finishes and is charged
```

| Piece | Code and contract |
|---|---|
| Quote | `app/concepts.rs::Paid`. `ai/budget.rs::PRICES` for `(openai, model, quality)` plus `INPUT_PRICES` for the clay input, both dated `PRICES_DATED`. A configuration absent from either table is refused (`concept.unpriced`). The quote is an estimate, labelled so; the ledger records it per image. |
| Pinning | Model and quality are in the estimate's digest, in each sample's cache key (`openai/<model>/<quality>`) and in the provenance. A Codex painting is never a hit for an OpenAI request. |
| Limits | `budget::SET_THRESHOLD_USD` (2) and the provider's monthly cap, which counts the ledger and every hold. `budget::exceeded` lists each limit passed; `confirm` is bound to the estimate's digest. The owner sets the cap in Settings > Assistant, **OpenAI, most a month**, which also says what is spent this month (`ui/screens/settings/spending.rs`). |
| Reservation | `budget::reserve_many` (`<ai root>/reservations.jsonl`), under a lock, holds every uncached call of the set before the thread starts, or none. A hold is keyed by its dispatch ID, `<set>/<view>/<sample>`. It ends charged (`budget::charge`, once per ID, with its ledger line, kind `concept-image`), released, or unknown. |
| Faults | A quota, sign-in or missing-generator answer was not billed: released. Any other error, or no picture, may have been billed: the hold stays (`unknown`), the cells after it are not sent, and a later generate for the same dispatch ID is refused, as is one held by another run of the program. The owner settles it (`App::concept_settle`, calling `budget::resolve`): **Charged** writes one ledger line at the hold's quote, **Not billed** releases it. The board shows both on an unknown cell and on any hold another run left. `concept.settle` from the socket is refused (`concept.owner_only`); a hold of a call in flight in this run is refused too. |
| Hits | A cell cached at generate time is not held. One cached since is released without a call. Neither is charged. |


## Material look

The built slice of Flow 3: the accepted key concept measured region by region, the level's default materials ranked from it, and the owner's Accept of the exact patch.

```text
look.measure  → key read back and checked, passes drawn again, regions qualified, roles ranked
look.suggest  → each role's nearest pick (deterministic)
look.draft    → a staged look checked row by row against the key
look.generate → the exact patch, conflicts, impacts, files and previews (same draft, same proposal)
History  → painting · before · after · outlines with Confirm outline · Accept (owner only)
Accept        → look.yaml, look.receipt.json and blockout.yaml (materials and mood), one block-out undo step
```

| Piece | Code and contract |
|---|---|
| Key | `app/look.rs::App::look_key`. `concepts/chosen.yaml` names the set and key; `set.yaml` pins the passes and the painting by digest. The passes are drawn again from the pinned camera (`concepts/passes.rs`, which also keeps each pixel's face ordinal); a different ID pass, clay or legend means the geometry changed (`look.stale`). Materials alone do not change the passes. |
| Region | `look/region.rs` (`look-local/1`), at the adherence comparison raster. A supported outline pixel borders the background or another ID across a clay step of 4 or more: the seam of two coplanar floors is not one. A region abstains, naming why, when under half of what its faces cover alone shows (occluded), under 24 pixels (tiny), under 16 supported outline pixels, with no painting contour near it, with over 25 % of its samples on painting contours (texture-heavy), under 70 % of its supported outline matched within 2 px (shifted), under 30 % of its outline supported, or under 24 samples after a 2 px erosion. An unregistered painting samples nothing. |
| Manual swatch | `look::ManualSpec`: a polygon on the painting (painting pixels) paired with a `(brush, role)` the key view shows; another slot is unavailable. It stands for that slot's automatic samples, is labelled manual, and `look.yaml` pins the painting's and the clay's digests beside it. |
| Rank | `look/colour.rs`. Oklab histograms over 8 bins a side; the share-weighted mean nearest-bin distance, both ways, averaged; material name breaks ties. Candidates are the role's `fits` in `materials.yaml` that resolve; a pick with no swatch is listed as missing. Swatches are read from the disc's shaders (base map, else the set's map; `look-swatch/1`). |
| Draft | `look::LookDoc`, `look::check`, `look::check_light`. `defaults` by role (Decision 2), and `sun` and `fill` ([Lighting](#lighting)). A pick outside the role's five nearest needs a reason and a qualified region of the key. `overrides`, `mood`, `sky`, `fog`, `lights`, `bitmaps`, `props` and `suggestions` are refused by row with why. |
| Patch | `look/patch.rs`. Writes level `materials` (`plan`) and `mood.sun` and `mood.fill` (`with_mood`); brushes, faces and geometry are compared for equality and the candidate is checked and build-checked. Hand edits follow [Hand edits](#flow-3-chosen-concept-to-look): authored or hand-edited values are conflicts, and a default change that would repaint a face following a kept value (a ceiling following its brush's own wall) is suppressed. Impacts list every face whose effective material changes, visible in the key or hidden. |
| Review | The painting, before and after share the pinned camera. Each surface has its outline and **Confirm outline** in one row. Fold a section with Space or the arrow keys. Patch compares the old and new values. Kept explains which settings stay. Repaints counts all affected faces and those hidden from the camera. Skipped regions list their reasons. |
| Owner | `app::look::LookAction` (Confirm, Accept, Discard) from History's `look_proposal` item (`ui/look.rs`). Accept needs every contributing outline confirmed; it rechecks the document's revision, `blockout.yaml`'s bytes, the prior `look.yaml` and receipt, and the key's digests. A repeated Accept answers its receipt. |

```text
sources/<map>/look.yaml           version, set, key, painting digest, constants' versions,
                                  defaults {role: {material, reason, region, evidence}}, manual swatches,
                                  sun, fill, light (the measurement, look-light/1)
sources/<map>/look.receipt.json   proposal, addresses {materials.<role> | mood.sun | mood.fill: value}, conflicts
sources/<map>/blockout.yaml       the level's materials and mood patched
```

The receipt carries every address a look has written, so the next look tells its own values from hand edits. Building the playable map stays `blockout.build`.

## Lighting

The key sets the level's sun and fill as well as its materials (Decision 2). `look::light` measures them from the painting. They are proposed in the same look and written by the same Accept.

```text
look.measure  → light: the role, lit and shaded sides, sun:fill ratio, sun and fill, sky tint
look.suggest  → sun and fill beside the defaults (none when the light abstains)
look.generate → mood.sun and mood.fill in the patch; previews lit by each document's lights
Accept        → blockout.yaml's mood with the materials, one undo step
```

| Piece | Code and contract |
|---|---|
| Model | The stage's day bay (`content_kit::stage::light`): a face takes `fill * up + sun * max(n . s, 0)`, `up = 0.5 + 0.5 n.z`. Over one material of grey albedo `a`, a side facing away from the sun shows `a * fill * up`, and a side facing it shows `a * (fill * up + sun * d)`. |
| Measure | `look/light.rs` (`look-light/1`). Samples are qualified-region pixels of the key whose 5 by 5 neighbourhood is one face. A sample is **lit** at `n . s` of 0.25 or more under the document's current sun, **shaded** at 0.05 or less. The role with the most samples on its fewer side is measured; each side needs 24. `a * sun = (lit - shade * up_l / up_s) / d` and `a * fill = shade / up_s`, in linear light. |
| Values | Each colour is scaled to a brightest channel of 1. The sun keeps the document's direction and intensity; the fill's intensity is the sun's over the measured ratio. Three decimals. |
| Abstain | Too few samples a side. A channel whose direct light is under 0.01, which means the painting is lit from elsewhere. A black shade. An unregistered painting. The light is then read by eye, and a hand-given sun or fill needs a `reason`. |
| Sky | The background's mean colour over the top quarter of the passes, 24 samples or more. It is reported as `sky_tint` and never written. No sky carries a tint to pick by, and a base sky in a built map is not yet shown to draw. `mood.sky` is set by hand ([blockout.md](blockout.md#mood)). |
| Fog | Refused. The stage writes no fog or atmosphere of its own and the structure has no fog planes, so no field would keep it. |
| Patch | `patch::with_mood`. `mood.sun` and `mood.fill` are addresses holding a whole value, carried in the receipt as JSON text (`Sun::text`). They follow the same table as materials: a mood set by hand before any look is `authored`, and one changed since the last look is a `hand_edit`. Both stay out of the patch. |
| Previews | `look::preview` lights each face's swatch colour by its document's lights (`viewport/blockout_textured.rs::lights`: the template's, the mood over them), with no shadow. Before and after differ when the mood does. |

Tolerance: a painting lit by a known sun and fill measures to each colour channel and the fill's intensity within 0.03, and to the sun:fill ratio within 5 % (8-bit sRGB rounding of the shade).

## Slices and proof

| Slice | Smallest usable result | Acceptance fixtures |
|---|---|---|
| Sketch read (built; handles not) | One calibrated underlay, staged plan, editable marks, review over the sketch and a transactional block-out Accept | Round-trip pixel centres at each rotation, invalid/oversize image and zero scale. Check a known rectangle and ramp against hand annotations. Preserve an unread point. Editing scale or marks revokes approval. Follow with direct manipulation handles. Tests: `plan-gen/src/sketch.rs`, `app/plan_draft.rs`, `api/tests/plan_draft_tests.rs`. |
| One painting (built) | One pinned eye view and its passes, one Codex candidate, comparison, owner Key and Accept | Fake source asserts exact clay input and brief rules. Check explicit unbriefed opt-in, quota, partial results, Keychain key present with Codex selected, LFS rules, missing cache and reopen from accepted files. |
| Spend (built) | Hard count bound, OpenAI estimate and reservations, the owner's Settle | 9/10/24/25 cells, changed quote, unpriced model, cache hits, duplicate dispatch, two sets near the monthly cap, cancel during a paid call, restart with unknown billing, settle charged and released, an agent's settle refused. No Codex ledger entries or automatic paid fallback. Tests: `api/tests/concepts_tests.rs`, `spend_*`, `settle_is_the_owners_and_ends_an_unknown_hold_as_charged_or_released`. |
| The board (built) | Top and eye views x candidates, one key, per-view picks, Accept of every kept painting | Multi-view estimate is stable and counts cells across views; each view's passes differ and are byte-stable; one key a set; a pick without a key, in the key's view or of another view's painting is refused; Accept writes all kept files and the choice as one undo step, undo restores prior bytes; reopen from accepted files. Tests: `concepts/tests.rs` `the_top_view_is_a_plan_of_the_bounds_and_each_view_draws_its_own_passes`; `api/tests/concepts_tests.rs` `board_estimate_counts_cells_across_views_and_is_stable`, `one_key_per_set_and_a_pick_needs_a_key_in_another_view`, `accept_writes_every_kept_painting_and_the_choice_as_one_undo_step`, `a_board_reads_back_from_its_accepted_files`. |
| Material look (built; overrides not) | One accepted key, pinned passes, one qualified brush role, ranked picks and a reviewable material patch | Shared-material adjacent brushes, cut-owned faces, occlusion, two walls of one brush, bad aspect, drift in one region of a good frame, flat and texture-heavy paintings. Test a manual swatch on a shifted image, exact patch and stability on repeated input, preserve a hand edit after reopen. Tests: `look/tests.rs`, `api/tests/look_tests.rs`. Next: per-view disagreement and hidden impacts before enabling overrides. |
| Review and recovery across flows | Package transactions and owner-only dispatch are dependencies of each publishing slice | Agent attempts direct and indirect approval/Accept. Switch maps or edit a source externally between review and Accept. Inject failure after each file write, reopen and retry. Double-click Accept. Undo/redo restores bytes and receipt. Discard and every failed precondition leave package bytes intact. |
| Lighting (built; sky picking and fog not) | Sun and fill work in the candidate preview, the Quick preview and the built map's layout | Mood round-trips through `blockout.yaml`; no mood lays out as the template; two lights, two previews; invalid values refused by field; a known warm sun and cool fill measured within tolerance; Accept writes the mood with the materials as one undo step; a hand-set mood is a conflict. Tests: `blockout-build` `a_mood_round_trips_through_blockout_yaml_and_none_leaves_the_text_as_it_was`, `a_mood_lights_over_the_template_and_no_mood_is_the_template_exactly`, `a_mood_out_of_range_is_refused_by_field`; `starter-map` `a_structure_without_a_mood_lights_as_the_template_and_a_mood_relights_it`; studio `the_quick_page_is_the_templates_without_a_mood_and_changes_with_one`, `look/tests.rs` `a_painting_with_a_warm_sun_and_a_cool_fill_measures_to_that_sun_and_fill`, `the_same_camera_under_two_light_settings_gives_two_previews`, `a_staged_sun_and_fill_read_back_and_bad_values_are_refused_by_field`, `the_mood_patch_writes_the_looks_own_and_keeps_a_hand_set_mood_as_a_conflict`, `api/tests/look_tests.rs` `the_keys_sun_and_fill_are_proposed_with_the_materials_and_accepted_as_one_undo_step`, `a_hand_set_mood_is_kept_out_of_the_looks_patch_as_a_conflict`. Next: boot a built map with a mood and with `mood.sky`, and look at it. |

## Decisions

| Decision | Owner direction |
|---|---|
| 1. Composition | Use the clay pass as edit input and measure adherence. Add a depth-conditioned provider when, on a frozen set of held-out paintings the owner has labelled by `(brush ID, role)`, more than 5 % of the regions that pass the local check carry a wrong brush-role match, or any one of them puts a wall's material on a floor or a floor's on a wall. Failed alignments and scoreless returned paintings count as wrong. Report the median adherence beside the count; it does not decide. |
| 2. Choice | One key sets mood and default materials. Other views override only the qualified regions they see. |
| 3. No approved card | Require explicit `unbriefed: true` and label the board. The Bungie-era Halo 1–3 reference restriction still applies. |
| 4. Cost | Codex by default, 3 views × 3 paintings. More than nine requires confirmation. Only explicit OpenAI runs use the USD set threshold and monthly spend ledger. |
| 5. Storage | Kept concepts go in the package through Git LFS on Accept. Unkept paintings stay in the cache. |
| Other proposed picks | The skill agent refines the look. An owner-approved read gates sketch generation. Props remain suggestions. |

## Not verified

- Whether the local check's constants (`look-local/1`: 2 px, 70 % matched, 30 % supported, 25 % clutter, 50 % shown) reject misleading matches. They are set on synthetic fixtures only.
- Whether painting contours predict correct brush-role correspondence. Calibrate frame and local thresholds on labelled aligned, shifted, occluded and textured examples. Test on held-out views. Until the local check rejects misleading matches reliably, require owner confirmation of the overlay for each measured region.
- Whether the swatch distance ranks plausible materials across lighting conditions. A swatch is the base map's texels under a unit white light (`look-swatch/1`), not the preview's Quick bake. Compare shortlists with owner picks under neutral and dusk lighting. Leave a region unassigned when evidence is weak.
- Whether a top view makes a useful painting. Compare the top view with an eye view.
- Whether a mood's sun and fill and a base's sky by key (`mood.sky`) look right in a built, booted map. The build takes them, and the unit tests show the layout changes, but no built map has been looked at. Verify a base sky draws in a fresh map before a look offers `sky` as a write.
- Whether a real painting's sun:fill ratio matches the owner's eye. It is checked only on synthetic paintings lit by the model it inverts. Painted shade often carries bounce and ambient occlusion, which the model reads as more fill.

## Related

- [Block-out tools, data and generator](blockout.md)
- [Visual bible and brief assembly](visual-bible.md)
- [Studio media and review API](agent-api/agent-api-media.md)
- [Bitmap authoring](pixels.md)
