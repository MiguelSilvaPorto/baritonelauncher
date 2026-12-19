# Baritone Orchestrator — working guide (AI)

> **Mirror:** [`CLAUDE.md`](CLAUDE.md) is a byte-for-byte copy of this file. Every edit here must be
> applied to both — the cheap way is `cp AGENTS.md CLAUDE.md` after editing.

## 1. What it is

A desktop app written **100% in Rust** (Cargo workspace: `crates/core` + `crates/app`, egui/eframe +
wgpu; no Tauri, no Node/npm/Vite, no WebView/JS) that orchestrates a **Baritone** (Minecraft
pathfinding mod) bot from outside the game: its own world viewer, an instruction queue, a
WorldEdit-style schematic editor, and a chest/storage index. Full product spec in
[`docs/SPEC.md`](docs/SPEC.md).

> Status: **pure-Rust app shell + backend + wgpu 3D viewer + schematic editor + clouds/player/mob
> models working (stage 4)**. Identifier: `dev.baritone.orchestrator`. `crates/core` holds the real
> domain logic (world cache/log, addon socket, queue, schematic diff, settings, Minecraft asset
> extraction) with no Tauri dependency; `crates/app` is the native egui/eframe + wgpu UI (real HUD,
> Fila, Armazém, Config, Jogar, palette/atlas, wgpu terrain viewer: chunks, textures, block models,
> fluids, sky/day-night, clouds, player skin/model, mob models/labels, fog, camera, target picking +
> queue popup, instruction markers, and the wgpu schematic editor: select/place/break tools, region
> selection, amber ghosts, hover cursor, apply→queue). Remaining: the final cleanup/docs (delete
> legacy TS/Tauri tree and update docs). Chest data and `minecraft-data` ingestion do not exist
> yet. See "Known gaps" in `README.md` before claiming something works.

## 2. Where you are

At the repository root — the app directory. It contains:

- `Cargo.toml` — workspace root (`crates/core`, `crates/app`; `src-tauri` excluded while legacy).
- `crates/core/src/` — pure-Rust domain core: `lib.rs` (`AppCore`/`AppState` + background tasks) +
  one module per domain concept (`world_cache.rs`, `world_store.rs`, `addon_socket.rs`,
  `instructions.rs`, `schematic.rs`, `settings.rs`, `storage_index.rs`, `items.rs`, `vitals.rs`,
  `time_estimate.rs`, `mobs.rs`, `player_skin.rs`, `texture_atlas.rs`, `block_models.rs`,
  `minecraft_launch.rs`). No Tauri/IPC types; tests live here.
- `crates/app/src/` — native egui/eframe frontend: `main.rs` (window/run), `app.rs` (polling,
  snapshots, settings debounce, asset loading, chunk worker, launch state), `theme.rs` (visual
  tokens), `views.rs` (titlebar/rail + six views), `palette.rs` (atlas decode + block palette),
  `renderer.rs` (wgpu offscreen 3D viewer, camera, sky/fog/clouds/model pipelines/overlays),
  `mesher.rs` (CPU chunk meshing, fluids, lighting, picking), `block_models.rs` (payload
  decoder/variant matching), `models.rs` (player + mob ModelPart.Cube geometry, animations, walk
  cycle and mob kind → model/texture mapping).
- `src/`, `src-tauri/`, `index.html`, `package.json` — **legacy** Tauri 2 + TypeScript/Vite +
  Three.js frontend and backend kept as reference until viewer/editor parity, then removed. Don't
  add features there; port them to `crates/` instead.
- `mod-addon/` — **real NeoForge project** (from the official MDK), bridges Baritone to the socket
  above. See its `README.md` for what's implemented vs. still missing.
- `docs/SPEC.md` — the full product/architecture spec. Treat it as the source of truth for behavior
  that isn't implemented yet; don't re-derive decisions it already made.
- `docs/CHANGELOG.md` — user-facing history.

The egui UI is immediate-mode: `views::draw(app, ctx)` lays out titlebar, left rail and the active
view from `ViewMode` every frame; no DOM, HTML, CSS or JS is involved.

## 3. Stack

- **App (new):** Rust (edition 2021) · Cargo workspace (`crates/core`, `crates/app`) ·
  `eframe`/`egui` 0.31 + `egui-wgpu`/`wgpu` 24 (native window + GPU rendering, no WebView) ·
  `serde`/`serde_json` · `tokio` (powers `addon_socket.rs`, the local TCP server the Java addon
  connects to) · `flate2` (zlib payloads: `chunk_voxels` and the persisted `world.log`) ·
  `image`/`zip`/`base64` (read-only jar/texture extraction in `texture_atlas.rs`, see rule 10 below).
- **Styling:** `crates/app/src/theme.rs` holds the fixed dark tokens from `docs/SPEC.md`
  ("Identidade visual") — bg base `#0a0c0f`, panels `#101317`/`#14181d`, borders `#1f242b`/`#262c34`,
  text `#e7eaee`/`#9aa2ad`/`#7c8592`, amber `#f2b155`, teal `#5eead4`, success `#4ade80`, danger
  `#f2555f`. Don't add colors without updating the spec table first.
- **Legacy (to be removed after viewer/editor port):** TypeScript · Vite 8 · Three.js/WebGL ·
  Tauri 2 + its plugins in `src/`/`src-tauri/`.
- **Addon:** Java 25 · NeoForge (ModDevGradle) · `mod-addon/`, a normal Gradle project you build with
  `./gradlew` from inside that directory — it is not part of the Cargo build (it must stay Java to
  load inside Minecraft next to Baritone).

## 4. Commands (pure-Rust app — no Node/npm required)

```bash
cargo run -p baritone-orchestrator   # builds and runs the full native app (egui + wgpu)
cargo check --workspace              # type-check core + app
cargo test --workspace               # core tests: world_cache, world_store, settings, schematic, socket, minecraft_launch, texture_atlas (skips if no local jar)
cargo build -p baritone-orchestrator # release/debug binary target/debug/baritone-orchestrator(.exe)
```

Legacy Tauri/TypeScript shell (only while the 3D viewer/editor port is unfinished; do not extend it):

```bash
npm run build    # tsc --noEmit + vite build of the legacy frontend
cd src-tauri && cargo test   # legacy backend copy, untouched during the migration
```

## 5. Non-negotiable rules

1. **No fabricated data in shipped UI.** Every `AppCore` method in `crates/core/src/lib.rs`
   returns real state — `connection_status`/`vitals_snapshot` reflect the addon's actual socket
   messages when connected, `queue_snapshot` reflects the real instruction queue
   (`queue_push`/`queue_cancel` + `instruction_status` from the addon), and `storage_totals` still
   returns an empty vector because nothing populates it yet. If you're tempted to hardcode a sample
   queue, chest or terrain so the UI "looks alive," don't — render the honest empty state instead
   (see `visible_queue`/`draw_storage_footer`/`viewer_canvas` in `crates/app/src/views.rs`) and say
   in your reply that the feature has no backend yet.
2. **Never hardcode colors in CSS/inline styles.** In the Rust app use the tokens in
   `crates/app/src/theme.rs` (`BG_*`, `TEXT*`, `AMBER*`, `TEAL*`, `SUCCESS`, `DANGER`, `BORDER*`);
   they mirror the `docs/SPEC.md` "Identidade visual" table and the legacy `src/styles.css` `:root`
   custom properties. Don't introduce new colors without updating that section first.
3. **Color has meaning, never decoration.** Âmbar = ação/planejado (ghost instructions, primary
   actions). Teal = estado atual/progresso (bot position, active queue item). Verde = concluído. Don't
   reach for a new accent color for something that already fits one of these.
4. **Changelog is mandatory for features.** Every feature addition, change, or removal must update
   [`docs/CHANGELOG.md`](docs/CHANGELOG.md) in the same task, under the **`[Não lançado]`** section
   (top of the file).
5. **PT-BR is the UI language.** All user-facing strings (labels, empty states, error messages) are in
   Brazilian Portuguese. Code, comments, commit messages, and this file are in English.
6. **New features go in the Rust crates.** Add domain methods to `AppCore` in
   `crates/core/src/lib.rs` (they are called directly by the UI — there is no IPC command list
   anymore); the legacy Tauri wrapper rule only applies to untouched `src-tauri/` code: don't extend
   it.
7. **Commits follow the `scripts/agents` flow (section 9).** Commit on your task branch
   `agent/<agent>/<slug>`; `scripts/agents finish <slug>` is pre-authorized to merge into `main` and
   push `main` to `origin` after tests (finished work is expected to land on `origin/main`).
   Committing directly on the primary checkout is still not allowed, and anything outside `finish`
   (other branches, tags, force-pushes) still needs explicit permission.
8. **Never commit `mod-addon/libs/*.jar`.** The Baritone jar is fetched by `mod-addon/scripts/
   fetch-baritone.sh` (which verifies its SHA-1 against the official release's `checksums.txt`) and is
   gitignored — don't vendor third-party binaries into the repo.
9. **The addon must always compile against `baritone-api-*`, never `baritone-standalone-*`.** The
   standalone variant obfuscates the `baritone.api` package too, so it silently can't be used as a
   dependency — see `mod-addon/README.md` for the full explanation (sourced from Baritone's own
   `SETUP.md`).
10. **Never download, bundle, or commit Mojang/Minecraft assets (textures, models, sounds, the client
    jar itself) anywhere in this repo.** Explicit user requirement — Mojang's license doesn't allow
    redistributing game files. `texture_atlas.rs` only reads the client jar the user already has
    installed locally (`~/.minecraft/versions/...`) and writes its derived atlas to the gitignored
    `src-tauri/.cache/`. In the new pure-Rust workspace the cache lives in `crates/core/.cache/`
    (gitignored). If you extend asset ingestion (models, sounds, `minecraft-data` itself), follow
    the same pattern: read from what's already installed, cache outside git, never fetch from
    Mojang's CDN or vendor a copy into the repo.

## 6. Architecture at a glance

### Pure-Rust app (current target)

- **`crates/core` (`AppCore`)** — owns `Arc<AppState>` + private Tokio runtime. `AppCore::open()`
  creates `<data_dir>/dev.baritone.orchestrator`, loads the persisted world (`world_store.rs` log +
  `world.json`) and settings (`settings.json`), then spawns `addon_socket::listen` and the periodic
  world-meta writer. Public methods mirror the old Tauri commands 1:1 (`connection_status`,
  `world_summary`, `world_chunks`, `world_chunks_near`, `chunk_voxels`, `chunk_decoded`,
  `queue_snapshot`, `queue_push`, `queue_cancel`, `schematic_apply`, `storage_totals`,
  `vitals_snapshot`, `bot_pose`, `world_time`, `player_skin`, `nearby_mobs`, `get_texture_atlas`,
  `get_entity_textures`, `get_block_models`, `settings_get/set/reset`, `minecraft_setup`,
  `minecraft_instances`, `minecraft_worlds`, `minecraft_launch_preview`, `minecraft_launch`,
  `minecraft_game_status`). `addon_socket` talks to the same `127.0.0.1:31173` JSON-lines protocol
  (`docs/PROTOCOL.md`) and calls `dispatch_next_instruction`/`send_to_addon` directly.
- **`crates/app` (`App` + `Viewer`)** — eframe/egui native window. `App::tick` polls `AppCore` at
  `settings.state_interval_ms` (default 1s) and `bot_pose`/`nearby_mobs` at `pose_interval_ms`
  (default 250ms), defensively mirroring the old JS polling (don't reintroduce a one-shot call).
  Config controls are disabled until settings load; edits schedule a 300ms debounce, `settings_set`
  returns the effective clamped value and wins; state/pose interval changes reschedule timers.
  Atlas/block-model loading happens on background threads when `mc_version` is known; palette block
  names/icons come from the real atlas. `renderer.rs` renders the viewer/editor scene offscreen via
  wgpu (terrain cubes + fluids + baked block models, smooth lighting, biome tints, mipmapped atlas,
  sky gradient/day-night/fog, orbit/fly camera, overlay wire boxes/target marker/bot ring, editor
  ghosts/hover/selection boxes) and displays the texture through egui; `mesher.rs` ports the legacy
  chunk meshing + DDA picking; chunks stream from `AppCore` through a worker thread and are
  swept/dropped outside the fog-radius window. The editor state (tools/selection/edits/apply) lives
  in `Viewer` and the Editor view drives it (same renderer/camera as the viewer). Clouds and
  player/mob models are the next port.
- **Legacy reference (deleted after parity):** the old TypeScript/Three.js frontend lived in `src/`
  and the Tauri wrapper in `src-tauri/`; they are not built by Cargo workspace and must not receive
  new features. Their server-side algorithms (viewer3d.ts, player_model.ts, entity_models.ts,
  block_models.ts) are the porting reference for the wgpu stage.

**Legacy frontend (`src/main.ts`) — reference only**
- View router: `setMode(name)` toggles `.view.active` / `.rail-btn.active`; views are `viewer`,
  `editor`, `fila`, `armazem`, `config`.
- `refreshState()` polls the Tauri commands every `settings.state_interval_ms` (default 1s, matching
  the addon's vitals cadence) — there is no push from the Rust side, so this is polling, not a
  stream. It used to run once on load only; that was a real bug (UI froze on whatever was true at
  page load) fixed once the addon bridge existed and made it observable — don't reintroduce a
  one-shot call. Player pose is polled separately (`refreshPose`, default 250ms = the addon's
  `position` cadence) so the model walks smoothly instead of jumping once a second. Both intervals
  come from the Config tab and are applied by recreating the timers (`restartPolling`) — a preference
  change must not require an app restart. `unfocused_fps` is the viewer's economy mode (see the
  viewer bullet): 0 disables it.
- **Config tab** (`view-config` in `index.html`) — the controls are markup in `index.html` but their
  values always come from the backend (`settings_get`; commands `settings_set`/`settings_reset`), and
  they stay disabled until it answers: no defaults duplicated in the frontend. `applySettings` fans a
  change out to the viewer (`Viewer3D.applySettings`), the polling timers and `renderConfig`; saves
  are debounced (a range drag fires `input` per frame) and the effective value the backend returns
  wins — it may differ if a range clamped it. See `settings.rs`.
- `renderViewer`/`renderHud`/`renderQueueInto`/`renderStorage` each render an honest empty state when
  the underlying data is empty — follow that pattern for new panels instead of inventing placeholder
  rows.
- **`src/viewer3d.ts`** (`Viewer3D` class) — the real 3D renderer (Three.js/WebGL, not DOM). Owns its
  own `WebGLRenderer`/`Scene`/`PerspectiveCamera`/`OrbitControls` and a `requestAnimationFrame` loop;
  `main.ts` only calls `setAtlas()`/`setBlockModels()`/`addChunkVoxels()`/`setPlayerSkin()`/
  `setBotPose()`/`setNearbyMobs()`/`clear()`/`resize()`/`getFocusChunk()`/`frameOn()`/
  `isChunkInWindow()` on it. Each `chunk_voxels` payload becomes
  per-bucket meshes with real
  face culling (including against already-loaded neighbors); blocks with a baked model
  (`block_models.ts`) draw their real geometry instead of the cube; the mesh work is queued and
  drained with
  a per-frame budget (`drainMeshQueue`), and `main.ts` asks for the nearest chunks first
  (`world_chunks_near`, anchored on the bot/last known position and on the camera target, which also
  covers browsing the cached world). The
  day/night cycle (`setWorldTime`/`updateDayNight`) follows the addon's real `world_time`, moving
  sun/moon/ambient and the sky gradient, and freezes at the last known time without the game. With the
  window unfocused (the app behind the game) the `unfocused_fps` Config setting lowers the render rate
  **and drains the mesh queue with a much smaller budget** (`UNFOCUSED_MESH_BUDGET_MS`, 2 ms per frame
  instead of the full one — zero would let the queue and the decoded chunks grow without bound while
  the game runs) — the WebKit process is the biggest CPU consumer on a weak machine
  (measured ~75–85% next to a running game); refocusing renders the next frame immediately and the
  mesh queue resumes with its normal budget. Mobs
  (`setNearbyMobs`) get a real model from `entity_models.ts` when the kind is supported and the
  entity textures loaded (`setEntityTextures`, one attempt like the atlas), placed/oriented by the
  addon's pose and animated with the same 20 Hz walk cycle; the projected label stays on top and is
  the honest fallback for kinds without a model. The world is cumulative (the `WorldCache` keeps everything on disk), but the viewer only keeps a
  **window** of it mounted: `sweepChunkWindow` runs a few times per second and, around the anchors
  (bot + camera target), hides meshes past `keepRadiusChunks` and drops meshes + decoded voxels past
  that plus `CHUNK_UNLOAD_MARGIN` (unloads remesh the kept neighbors, whose faces against the removed
  chunk were culled; `main.ts` re-requests dropped chunks when they come near again — `hasChunk`
  goes back to `false`). That window is what keeps the per-frame cost flat as exploration grows; the
  radius follows `fogFar` (Config) and the fog closes before the window edge so the boundary never
  shows as a void. It also
  hosts the **schematic editor**: voxel DDA picking (`pickBlock` — meshes are merged per chunk, so a
  `Raycaster` can't map back to a block; the ray skips columns that aren't in the cache yet instead of
  giving up, so picking works with the camera away from the terrain), the edit layer (`edits` +
  `rebuildGhosts`, amber translucent ghost, never mutates `WorldCache`), region selection/hover wire
  boxes, and `mountTo()`
  — the viewer and the editor share this one renderer, the canvas is moved to the active view instead
  of opening a second WebGL context (`main.ts`, `setMode`). The click-to-target popup and the editor
  share one pointer handler: **with an editor tool active the left button belongs to the editor**
  (`setEditMode` unbinds OrbitControls' LEFT and moves rotate/pan to RIGHT/MIDDLE) — a click edits, a
  drag in `select` draws the region live, and without a tool left-drag orbits as usual. The hover box
  is also recomputed when the camera moves (`handleCameraChange`): damping and the bot follow keep
  moving the scene after the pointer stops, and a stale preview would point at a block the click no
  longer lands on. It also draws the **sky** (gradient dome, `buildSky`) and the **vanilla cloud layer**
  (`buildClouds`): the real `clouds.png` from the local jar, one 12×12×4-block box per texel with the
  game's per-face shading, cloud height 192.33, drift 0.6 block/s on X and the 3072-block repeating
  pattern — see `CloudRenderer` in the client. This intentionally uses WebGL inside the existing webview instead of a native wgpu surface
  (which the spec's architecture diagram shows) — an explicit user decision, because embedding wgpu in
  a separate window synced to the Tauri window is much higher-risk to get right blind. Don't silently
  redo that tradeoff; if wgpu comes up again, confirm first.
- **`src/player_model.ts`** (`MinecraftPlayerModel`) — the player the viewer draws: a port of the
  game's `ModelPart.Cube` geometry/UVs (64×64 skin layout, `slim`/`wide` arms, overlay layers) plus
  the `WalkAnimationState` walk cycle. The skin is the real PNG sent by the addon (see
  `player_skin.rs`); with no skin yet the model renders untextured (neutral gray) instead of an
  invented skin. `viewer3d.ts` feeds it the interpolated `bot_pose` at 4x/s, and a flat teal ring on
  the ground keeps the position readable now that the old glowing sphere is gone.
- **`src/block_models.ts`** — decoder + variant matching for the real block models baked by
  `block_models.rs` (see `get_block_models`). `decodeBlockModels` reads the binary payload into flat
  `TypedArray`s; `resolveModelGeometries` picks the geometry for a `(block, blockstate props)` pair —
  `variants` = first matching part, `multipart` = all matching parts, conditions with `|`/`!` like
  the game. Blocks with no baked model (plain cubes, missing jar, mods) stay on the cube path.
  `viewer3d.ts`'s `meshModel` emits those quads (atlas UVs, per-face tint, `cullface` culling, biome
  tints from `ChunkTints`).
- **`src/entity_models.ts`** — the real mob models (`MobModel` + one `MobModelDef` per game model
  class): `ModelPart.Cube`-style boxes (same UVs/winding/mirror as the game), parts with `PartPose`
  pivots/rotations (Three rotation order `ZYX`, `(x, -y, -z)` — see the module comment) and the
  `setupAnim` formulas ported per mob (walk cycle at 20 Hz, head yaw/pitch, spider leg swing, wings
  at rest). `mobVisualSpec(kind, isBaby, hasWool)` maps a registry name (from `nearby_mobs`) to the
  model + texture keys the `get_entity_textures` map uses; sheep get the wool layer as an overlay
  tinted by the mob's real dye color. A kind without a def (or without its texture) has no model —
  the viewer keeps the label only.

**Backend (`src-tauri/src/`)**
- `lib.rs` — `AppState` (in-memory `WorldCache`, `StorageIndex`, `InstructionQueue`,
  `Option<Vitals>`, `ConnectionStatus`, `Option<String>` mc_version, `bot_pose`/`world_time`/
  `player_skin`, `last_bot_pos` (persisted in `world.json`, the viewer's offline anchor), the mob
  snapshot (`mobs.rs`), `settings` (Config tab), plus
  `addon_tx` — the outbound
  write channel to the addon, all behind `Mutex`) + the commands currently exposed:
  `connection_status`, `world_summary`, `world_chunks`, `world_chunks_near`, `chunk_voxels`,
  `queue_snapshot`, `queue_push`, `queue_cancel`, `schematic_apply`, `storage_totals`,
  `vitals_snapshot`, `bot_pose`, `world_time`, `player_skin`, `nearby_mobs`,
  `get_texture_atlas`, `get_entity_textures`, `get_block_models`, `settings_get`, `settings_set`,
  `settings_reset`, `minecraft_setup`, `minecraft_instances`, `minecraft_worlds`,
  `minecraft_launch_preview`, `minecraft_launch`, `minecraft_game_status`. Spawns
  `addon_socket::listen` in `setup()`. `dispatch_next_instruction`/`send_to_addon`/`encode_instruction`
  are the reverse-channel helpers (queue → socket), called from `queue_push`, from the `hello`
  handler and when an instruction reaches a terminal status. `setup()` also opens the persisted world
  (`WorldCache::open`, legacy cache import included) and spawns `world_meta_task`, which writes the
  small `world.json` (mc_version + last bot position) when it changes — chunk data is written per
  chunk as it arrives, not by the timer; `RunEvent::Exit` does a final meta write.
- `addon_socket.rs` — TCP server on `127.0.0.1:31173`, one JSON message per line, **both
  directions**. Addon → app: `hello` (marks `AppState.connection` as connected + dispatches queued
  instructions), `vitals` (fills `AppState.vitals`), `position` (fills `AppState.bot_pos` and
  `AppState.bot_pose` — feet coordinates plus yaw/pitch), `world_time` (the overworld clock in
  ticks → the viewer's day/night cycle), `player_skin` (the player's own skin as a base64 PNG, sent
  whenever the texture changes → `player_skin.rs`), `entities` (snapshot of the living mobs within
  32 blocks, ~4x/s, category/name/health/distance/height plus the pose the viewer needs to draw the
  real model — body yaw, head pitch/yaw, `is_baby`, and `tint` for the sheep's wool color → `mobs.rs`),
  `chunk_voxels` (full chunk, palette + indices per section, **plus per-column biome tints** —
  grass/foliage/water colors the addon resolves with the client's own `BiomeColors`, payload v5),
  and each palette entry also carries the **blockstate props** (`facing=north,half=top,...`) that
  pick the right model variant; v5 is current, v4 (no props), v3 (no light) and v2 (none of it) are
  still accepted for old caches/addon jars — deflate+base64 →
  `world_cache.rs`) and
  `instruction_status` (`active` with progress / `done` / `failed`; updates the queue and dispatches
  the next instruction). App → addon: `instruction` (`travel_to`/`explore`, plus `mine`/`build` carrying
  the editor's block list) and `cancel` — written by a task consuming `AppState.addon_tx`, registered
  per connection. Stores the version from `hello`
  in `AppState.mc_version` (used by `texture_atlas.rs` to find the matching local jar — never
  hardcode a version here, read it from this field). The matching Java client is
  `mod-addon/src/main/java/dev/baritone/orchestrator/addon/BaritoneOrchestratorAddonClient.java`.
  Extending the protocol further (e.g. chest contents) means updating the `AddonMessage` enum here
  **and** the Java sender/receiver in lockstep — they're not generated from a shared schema.
- **`player_skin.rs`** — the player's own skin (PNG data URL + `slim`/`wide` variant) as sent by the
  addon. Validates the base64/PNG before trusting it. The addon reads the texture the running client
  already has (its texture cache for downloaded skins, or the installed resource pack/jar for the
  default one) — **never** fetched from Mojang's CDN, same rule as `texture_atlas.rs`.
- `world_cache.rs` — sparse per-chunk voxel cache (`WorldCache`), filled by `chunk_voxels` (palette
  + indices per 16×16×16 section, plus per-column biome tints since payload v3, per-section light
  since v4 and each entry's **blockstate props** since v5 — see
  `ChunkTints`/`PaletteEntry::props`). Payloads whose light is zero everywhere are repaired as
  daylight on decode (pre-light-engine captures; see the changelog). The map is a bounded working set
  (`HOT_CHUNK_LIMIT`, least-recently-used eviction) over the disk log — `block_at`/`chunk_voxels_bytes` load a cold chunk
  on demand, so `WorldCache` methods that need voxels take `&mut self` (`schematic::diff` included).
  Also `CrossingStrategy` for the learned water/lava crossing policy.
- **`block_models.rs`** — bakes real block geometry from the **local client jar**:
  `blockstates/*.json` + `models/block/*.json` (parent chains, texture variables, element/quadrant
  rotations, `uvlock`) into a compact binary payload for `get_block_models`, cached in
  `src-tauri/.cache/` (gitignored). Faithful port of `FaceBakery`/`CuboidRotation`/`BlockMath`; plain
  cubes without rotation are skipped (the cube path already draws them). Never downloads/bundles
  Mojang assets — same rule as `texture_atlas.rs`.
- **`world_store.rs`** — persistence in the app data dir
  (`~/.local/share/dev.baritone.orchestrator/` on Linux): `world.log` is an **append-only chunk log**
  (one zlib-compressed `encode_voxels` payload per record, `x/z/raw_len/compressed_len` header, magic +
  version at the top); writing a chunk costs the chunk, not the world, so there's no periodic
  full-cache re-encode and no `world_revision`/save timer anymore. The index (pos → newest record
  offset) is rebuilt on open; a truncated tail is cut at the last intact record; when the log doubles
  the size of its live data (`MIN_COMPACT_BYTES` floor) `compact()` rewrites it with one record per
  chunk, copying records as-is. `world.json` holds the small, fast-changing metadata
  (`WorldMeta` = mc_version + last bot position, atomic writes) and `import_legacy_cache` brings in
  the old `world.cache` snapshot once (container v1/v2, skipping payloads it can't decode, never
  deleting the file). `crossing_hints` are **not** persisted yet.
- **`settings.rs`** — user preferences (Config tab) as pretty JSON in `settings.json`, in the same
  app data dir as `world.log`, written atomically (`tmp` + rename) on every change. Plain JSON is
  deliberate here: the file is tiny and `#[serde(default)]` tolerates model evolution — a new field
  falls back to its default instead of invalidating the user's file. Defaults mirror the constants
  the frontend used before the tab existed; `Settings::sanitized` clamps every field to the accepted
  range (the backend is the source of truth — a hand-edited file can't set fog to 5 blocks or polling
  to 1 ms) and the commands return the **effective** value, so the UI never shows a value the backend
  refused. `fog_far` is capped at 400 blocks because that's the viewer's chunk window
  (`CHUNK_KEEP_RADIUS_MAX`) — more fog than that would show the void, not terrain. Unit tests cover
  round-trip, missing/corrupt file, clamping and partial JSON.
- **`texture_atlas.rs`** — extracts block textures from the **local, already-installed** client jar
  (`~/.minecraft/versions/<mc_version>/<mc_version>.jar`) and packs them into a grid atlas, cached in
  `src-tauri/.cache/` (gitignored; the cache name carries `ATLAS_CACHE_VERSION`). **Never download or
  bundle Mojang assets** — this reads only what the user already has installed, per explicit user
  requirement (Mojang's license doesn't allow redistributing game assets). Animated textures (water,
  lava, fire) contribute every frame as `{stem}_fN` tiles (32×32 frames are downscaled to 16×16), with
  the bare name aliasing frame 0; a synthetic white tile (`WHITE_TILE_NAME`) is the tintable fallback
  for blocks with no matching texture. It also extracts `textures/environment/clouds.png` as
  `cloud_data_url` (same local-jar-only rule), which the viewer turns into the cloud layer; the PNG
  gets its own small cache file (`clouds_<version>.png`) so cached atlases from before this feature
  don't need a rebuild. Also extracts the entity textures (`textures/entity/<mob>/…`, one cache file
  per version, `build_or_load_entity_textures`) that `entity_models.ts` draws the mob models with —
  same local-jar-only rule, never Mojang's CDN. Has a real integration test (`cargo test texture_atlas`) that
  runs against whatever local jar exists, skipping itself (not failing) if none is found — keep that
  skip behavior if you touch this file, other environments won't have the jar.
- `storage_index.rs` — `StorageIndex` (chest position → contents) and `aggregated_totals()`.
- `items.rs` — `Item`, `Block`, `Recipe`, `IngredientRef`, `RecipeType`, `Station`, and
  `fits_inventory_2x2()` per the spec's "Receitas 2×2" section. Not populated from `minecraft-data`
  yet.
- `vitals.rs` — `Vitals`, `ArmorPiece`, `Effect`, and `classify_threat()` per "Combate e ameaças".
- `time_estimate.rs` — `estimate_mine`, `estimate_travel`, `pick_fill_task` per "Agendamento por
  estimativa de tempo".
- `instructions.rs` — `Instruction`, `InstructionStatus`, `InstructionQueue`. `activate_next_queued`
  takes a `can_execute` predicate so instructions without an executor (`Mine`/`Build` from the editor)
  stay queued **without blocking** the executable ones behind them.
- **`schematic.rs`** — editor diff (spec: "Como isso vira o editor estilo WorldEdit"): takes the
  frontend edit layer (`BlockEdit`, `None` = break) and compares it against the real `WorldCache`
  (`world_cache::block_at`), producing `break_blocks`/`build_blocks` (`SchematicBlock` = position +
  block, the shape Baritone's `BuilderProcess` consumes). Edits on unknown chunks are ignored. The
  spec's `blockstate_key` is just the block name for now (blockstates aren't modeled — see "Known
  gaps"). Has unit tests. `schematic_apply` stores the resulting lists in `AppState.schematics` keyed
  by instruction id (the queue is polled every second, so it must not carry hundreds of blocks);
  `encode_instruction` puts the list in the `instruction` payload when the queue dispatches it, and the
  entry is dropped when the instruction reaches a terminal status or is canceled.

**Addon (`mod-addon/`)**
- `BaritoneOrchestratorAddon.java` — common `@Mod` entry point. Holds `SOCKET_HOST`/`SOCKET_PORT` as
  constants (deliberately *not* on the client-only class — referencing a client-only class from common
  code risks a `NoClassDefFoundError` on a dedicated server).
- `BaritoneOrchestratorAddonClient.java` — `Dist.CLIENT`-only. On `ClientTickEvent.Post`, reads the
  player through `BaritoneAPI.getProvider().getPrimaryBaritone()` (proof the Baritone dependency works
  at runtime, not just compiles) and streams vitals (1x/s) and position + yaw/pitch (4x/s,
  `playerFeet()`) to the socket, with a 5s reconnect backoff if the Rust app isn't up. Also sends the
  player's own skin (`player_skin`, only when the texture changes — read from the client's own
  texture cache/resource pack), the world clock (`world_time`, 1x/s, from
  `getOverworldClockTime()`), and subscribes to `ChunkEvent.Load` (filtered to `ClientLevel`) to
  send one `chunk_voxels` per chunk (sections + per-column biome tints resolved with the client's own
  `BiomeColors`, sampled at the top block of each column) — separate from the tick loop. The chunk
  only leaves the queue after the client's light engine goes idle **and** the section light layers
  exist (5 s cap, then a daylight fallback): serializing right at the event captured all-zero light
  and painted the ground black forever. It also drains
  the reverse channel on the client thread (`travel_to`/`explore`/`mine`/`build`): the `mine`/`build`
  ones turn the block list into a sparse `OrchestratorSchematic` and call
  `baritone.getBuilderProcess().build(...)`, reporting `active`/`done`/`failed` from the process itself.
- `neoforge.mods.toml` (templated from `gradle.properties`) declares Baritone as a required dependency
  — modid is `baritoe`, confirmed from the real jar, not `baritone`.

- **`Viewer 3D` wgpu agora completo (etapa 4): nuvens e modelos reais.** O `renderer.rs` desenha a
  camada de nuvens vanilla (padrão do `clouds.png` do jar local, 12×12×4 blocos por célula, deriva
  de 0,6 bloco/s, 3×3 tiles, cor dia/noite e fade ao atravessar a altura) e os modelos reais de
  jogador (geometria `ModelPart.Cube` 64×64, variantes wide/slim, camadas de sobreposição, skin
  real do addon, caminhada a 20 Hz e yaw suavizado) e dos mobs suportados (`models.rs`, portado de
  `entity_models.ts`; texturas de entidade do jar local, animações e rótulos projetados em PT-BR).
  Os arquivos TypeScript/Tauri legados ficam só como referência até a limpeza final da etapa 5.

## 7. Known gaps (be honest about these, don't paper over them)

- **Stage 5 cleanup pending.** The pure-Rust app has functional parity (wgpu viewer + editor,
  clouds, player skin/model, mob models/labels), but the legacy TypeScript/Tauri tree (`src/`,
  `src-tauri/`, `index.html`, `package.json`) and docs/sections that still describe it remain to be
  removed/updated in the final cleanup task.

- **No chest/inventory data.** `StorageIndex` stays empty — `chunk_voxels` carries terrain, but no
  block entities, and there's no `ContainerScreen` simulation to read chests (see `docs/SPEC.md`,
  "Índice de armazenamento").
- **Chunks are a snapshot, not a live world.** `chunk_voxels` carries the chunk as it was when the
  client loaded it; block changes after that (mining, placing, opening a chest) aren't resent, so the
  viewer goes stale there until the chunk reloads. There is no per-block update delta channel yet.
- **Instructions cover `travel_to`/`explore`/`mine`/`build`.** The reverse channel works end to end
  (`queue_push` → addon → `instruction_status`), and `Mine`/`Build` from the editor now execute through
  the addon's `IBuilderProcess` executor; `FetchFromChest`/`Craft`/`Smelt` still have no executor in the
  addon, and the UI composer only creates the `travel_to`/`explore` kinds.
- **No `SurvivalProcess`/threat *reaction* or `ContainerScreen` simulation in the addon** — the mob
  scan exists (the addon streams `entities`, the viewer draws the supported models and labels the
  rest), but nothing fights, flees or raises a shield; the rest is still only described in
  `docs/SPEC.md`.
- **Mob models cover the common overworld kinds; the rest stay labels.** The viewer draws real
  entity models (`entity_models.ts`) for zombie (drowned/husk and baby included), skeleton (stray/
  wither/bogged), creeper, spider (cave spider at 0.7), cow (baby, mooshroom), pig (baby), sheep
  (with the wool layer tinted by the real dye color, gone when sheared) and chicken (baby) — geometry
  and animations ported from the game's own model classes, textures from the local jar. Anything
  else (villagers, fish, horses, bosses...) keeps the projected label only. There is no equipment/
  held-item layer, no death/hurt animation, and cold/warm animal variants render as the temperate
  texture; block entities still don't exist.
- **Clouds are fixed overworld height, with the viewer's fog.** The pattern, the 192.33 height, the
  12×12×4 cells, the per-face shading, the 0.6 block/s drift and the day/night color multiplier
  (`Timelines.NIGHT_CLOUD_COLOR_MULTIPLIER`) are the game's, but the height is always the
  overworld's (the addon doesn't send the dimension) and the fade uses the viewer's scene fog instead
  of the game's own 2048-block cloud fog. The layer also fades out as the camera reaches its height
  (across the 4-block layer + 8 blocks above, `updateClouds`): from above, that 80%-opaque sheet
  would sit between the camera and the terrain — pitch black at night — and the viewer is for
  looking at the world; below the layer nothing changes.
- **Biome tint is real, but per column (surface) and only for what the viewer draws.** The addon
  samples the top block of each chunk column and sends grass/foliage/water colors resolved by the
  client's own `BiomeColors` — the same colormap + biome modifier the game renders with — so each
  biome now has its real color (`viewer3d.ts` applies them per block; `GRASS_TINT` and friends are
  only the fallback for chunks from an old `world.cache` or an old addon jar). Cave/underground
  blocks still use the surface biome of their column, there's no per-biome sky/fog color, and
  per-power tints are approximated (redstone wire is a fixed red).
- **Block models come from the vanilla jar, so modded blocks stay cubes.** `block_models.rs` bakes
  what the installed jar has; blocks from other mods (or models it can't resolve) fall back to the
  full-cube path, and **block entities** (chest, sign text, banners, beds' second half) aren't
  rendered — `chunk_voxels` carries blockstates, not block-entity data. Textures the atlas skips
  (static 32×32, e.g. signs/shelves) render as tinted white on those faces.
- **No `minecraft-data` ingestion.** Item/block/recipe structs exist but nothing populates them.
  (Texture *extraction* is solved — see `texture_atlas.rs` — this is specifically about recipes/drops.)
- **Aba Jogar: lançamento offline, só CurseForge.** `minecraft_launch.rs` monta a linha de comando
  dos JSONs de versão já instalados e abre o jogo com `--accessToken 0` (UUID fixo): singleplayer
  entra (inclusive `--quickPlaySingleplayer <mundo>`), servidor com `online-mode` recusa; login
  Microsoft fica pra depois e o token do CurseForge não é lido. A detecção cobre a instalação do
  CurseForge (`~/Documents/curseforge/minecraft`, configurável) — outros launchers não.
- **`StorageIndex` is in-memory only** — no persistence across restarts. (The explored world *is*
  persisted now — one global `world.log` per app, so switching between servers/worlds mixes their
  chunks in the same cache; there's no per-world separation yet.)
- **The viewer draws a bounded window of the explored world, not all of it.** `sweepChunkWindow`
  hides/drops chunks beyond `keepRadiusChunks` (follows the Config fog distance, up to
  `CHUNK_KEEP_RADIUS_MAX` = 26 chunks) around the bot and the camera target, and `fog_far` is capped
  at 400 blocks for that reason. Zooming far out shows that window as a patch of terrain fading into
  fog — the alternative (drawing every chunk ever seen) is what made the frame rate collapse as
  exploration grew. Chunks outside it are still on disk and come back when the bot/camera returns;
  in-flight requests for them are skipped (`isChunkInWindow`).
- **The schematic editor's blockstate/litematic/executor gaps.** The base editor works (visual
  palette from the atlas textures, region selection, place/break with an amber ghost layer, diff →
  queued instruction), but: the editor works in block names only (no blockstate/variant picker, so
  `blockstate_key` degrades to the block name and ghosts are plain boxes), `.litematic` import isn't
  implemented, the palette derives block names from atlas texture names instead of a real block
  registry (`minecraft-data` ingestion still pending). Applied schematics now **execute** through the
  addon's `IBuilderProcess` executor (`mine`/`build` instructions with the block list), instead of
  sitting `Queued`; blockstate properties still degrade to the block name, so stairs/slabs/logs place
  as the plain block.

## 8. Language and comment rules

- English is the default language for source code, comments, commit messages, and this file.
- User-facing strings in the app itself (egui labels in `crates/app/src/views.rs`, rendered error
  messages, legacy HTML/template literals) are in Brazilian Portuguese — see rule 5 above.
- Keep comments concise; add them only to explain non-obvious behavior or point back to the relevant
  `docs/SPEC.md` section, not to restate what the code already says.

## 9. Parallel work: `scripts/agents` (worktree, reservations, queue)

More than one agent session can work on this repo at the same time. To stop two agents from editing
the same file or losing each other's writes, every task runs through **`scripts/agents`** (Python
stdlib only, adapted from the winerust repo). On Windows call it as `python scripts/agents ...`; in
bash/Linux/WSL `scripts/agents ...` works directly. Each task gets its own git worktree and branch, a
row on the task board (so nobody repeats it), and reservations ("claims") of files/folders. State
lives in `<git-common-dir>/agents/state.json`, shared by every worktree and never versioned.

### Before you start

1. Run `scripts/agents status` and see what is already in progress.
2. If your task is already there with another agent, **don't do it**: tell the user.
3. If you are not in a task worktree, create one and work **only** inside the folder it prints:
   ```bash
   scripts/agents start <agent> <slug> -m "descrição" --claim <arquivos>
   ```
   `<agent>` is who you are (`claude`, `opencode`, `gemini`, `codex`...); `<slug>` is short kebab-case
   (`rust-ui`, `leaf-tint`, ...). The worktree is created as a sibling (default
   `../<repo>.agents/<slug>`) from the latest `origin/main` (the script fetches it first). Then move
   the session into that folder (e.g. OpenCode's `session_move`) — a `cd` inside one shell command
   does not change where the editing tools write.
4. If a file your task needs is already reserved, make a **pre-reservation**:
   `start ... --claim <arquivos> --wait` joins the queue and only creates the worktree once everything
   is free, already containing the earlier agent's work. `--queue` creates the worktree right away
   and queues the rest.
5. If the task continues another task that has not landed on `main` yet, use
   `start ... --base <slug-da-outra-tarefa>` (or its branch). The worktree starts from the latest
   `main` and receives the previous branch by merge; `finish` integrates everything into `main`.

### Avoid conflicts before they exist

- Conflicts never reach `main`: `finish` only advances `main` by fast-forward after merging and
  testing.
- `scripts/agents conflicts` simulates the merge with `main` without changing anything and shows
  files you and another active task are touching. Run it before a large part and before `finish`;
  `status` shows the same for every task.
- A commit is blocked if you changed a file another active task already changed, even without a
  reservation: join the queue instead of editing.

### While you work

- Reserve only what you will edit, preferring **specific files**:
  `scripts/agents claim src-tauri/src/lib.rs`. Two tasks can work in the same module as long as they
  touch different files; `finish` merges commits itself.
- `scripts/agents who <caminho>` shows who reserved something. Never edit a file reserved by another
  task.
- In Claude Code, the hook in `.claude/settings.json` runs before every Edit/Write: it automatically
  reserves what is free and **blocks** edits to files reserved by another task. Other AIs don't have
  that block and must run `claim` themselves.
- Builds and tests run in the task worktree (`npm run build` / `cargo test` as above). While the Node
  frontend exists, reuse the primary checkout's `node_modules` (symlink/junction) instead of
  installing per worktree; Rust builds stay in each task's own worktree/target.
- Subagents launched from the same session share the worktree and count as one task. For parallel
  work, each subagent needs its own task (`scripts/agents start ...`) and its own folder.
- Don't switch branches, don't `reset`/`rebase`/`stash`, and never touch the primary checkout or
  another agent's worktree.
- `scripts/agents install-hook` installs a pre-commit hook that blocks conflicting commits (optional;
  the hook lives in `.git/hooks`, shared by all worktrees).

### When something you need is busy (queue)

1. Join the queue: `scripts/agents claim --queue <arquivo>`. Order is arrival order; when the owner
   finishes (`finish` put their work on `main`), the reservation passes to the next in line
   automatically.
2. Leave a process waiting for you **in the background**: `scripts/agents wait <arquivo>`. It finishes
   on its own when the file becomes yours and already brings `main` (with the other's work) into your
   worktree, so you continue without the user reminding you.
   - OpenCode/Claude Code: run it in the background; you are notified when it ends.
   - AIs without background processes: run `wait` at the end of what you can do now (it blocks until
     released); `--timeout <segundos>` limits the wait.
3. While waiting, work on another part of the task. If `wait` says it couldn't bring `main`, run
   `git merge main` in the worktree and resolve it.
4. `scripts/agents release <arquivo>` leaves the queue if you give up. A `wait` or `start --wait` in
   progress stops waiting for what was released and continues with the rest: `start` creates the
   worktree without that reservation; `wait` exits with code 5 if nothing remained. To give up a task
   still waiting, use `scripts/agents finish <slug> --no-merge`.

### Small change in another task's file (loan)

To add a function, a line or a test, don't wait for the other task to finish and don't ask the user to
mediate:

1. **Whoever needs it** opens a task just for that change and runs
   `scripts/agents borrow <arquivo> -m "o que vai mudar"`. If the owner has not changed the file yet,
   the loan is granted immediately. If they have, the request reaches them and you join the queue:
   leave `scripts/agents wait <arquivo>` in the background.
2. **The owner** sees the request on the next command, commit or edit (and in `status`). Commit what
   you already did in that file and run `scripts/agents lend <arquivo>`. Only refuse if you're close
   to `finish`; in that case finish soon.
3. **The borrower** makes only the requested change and runs `finish`. The file returns to the owner
   automatically before whoever is in the queue.
4. **The owner** does not edit the file meanwhile. `scripts/agents wait <arquivo>` warns when it comes
   back and already brings the change in through `main`. If the other task hasn't changed anything
   yet, `scripts/agents recall <arquivo>` takes it back.

Both works join by merge; don't use `rebase`. There is only a conflict if both change the same lines.
A big change is not a loan: use the queue.

### Corrections that appear along the way

So the flow doesn't stall, a task delivers what it promised and the rest becomes another task:

- **Defect in what your own task changed** (or a test it broke): fix it here, before `finish`.
- **Any other correction** (pre-existing defect, improvement, something in a file reserved by another
  task): don't grow this task or hold `finish` for it. Open a new task, one per subject:
  - in OpenCode, create a suggested-task card (`suggest_task`) without waiting for the reply to
    continue;
  - in other AIs, or without a card, report it in the final reply.
- The new task must be understandable to someone who didn't see this conversation: file and line,
  how to reproduce, cause (saying whether it's only a suspicion), what "done" means, and `--base` if
  it depends on work not yet on `main`.
- **Close early.** An open worktree holds files other agents need. With your part ready and tests
  passing, go to `finish`; only keep the worktree open if it is broken. Big work closes in stages,
  each one working on its own, and the rest continues in another task.
- Release with `scripts/agents release` what you reserved and won't change.
- Before opening, check `scripts/agents status` for an identical task.
- After `finish`, don't resume the same task for another fix: start a new one from `main`.
- **`finish` needs no approval.** The user authorized it (2026-12-19): with the part ready,
  `scripts/agents check` clean and the tests passing, run `finish` without asking and then tell what
  landed on `main` and what wasn't verified in real use. Stop and ask if tests fail for something you
  don't know how to fix, if a conflict forces discarding another task's work, or if the user asked to
  see it first. This does not authorize force-push, nor merging/pushing `main` outside `finish`.

### When you finish

1. `scripts/agents check` (must say "nenhum conflito").
2. Commit on your branch `agent/<agent>/<slug>`. You don't need to push it: `finish` publishes `main`
   and, after the merge, deletes the task branch (local and on GitHub) to keep the repo clean.
3. `scripts/agents finish <slug>`. It does everything, one merge at a time: brings the current `main`
   into your branch, merges any submodules touched, runs the project's tests (by default `npm run
   build` when `package.json` exists plus `cargo test` of `src-tauri/` or the root crate — override
   with `--test-cmd` or `BARITONE_AGENTS_TEST`, skip with `--no-test`), advances `main` by
   fast-forward, pushes `main` to origin, releases claims and removes the worktree (folder, git
   registration and task branch; use `--keep` to keep it). **On Windows, run `finish` from outside
   the worktree:** move the session to the primary checkout first (`session_move`) and run
   `python scripts/agents finish <slug>` from there — Windows cannot delete a folder that is the
   current directory of the calling shell/session, so `finish` refuses early (before merging) when
   called from inside the worktree. After `finish` the session is already in the primary checkout
   and the worktree is gone.
4. If `finish` fails (conflict or tests), **nothing** goes to `main`: the task stays active. Fix it in
   your worktree and run `finish` again. Don't merge or push `main` outside `finish`.

### Stuck worktrees

`scripts/agents gc` shows each worktree's activity and what got stuck: finished tasks that never
landed on `main`, worktrees whose work is already on `main` or in another branch, folders created
outside `agents`, and `agent/*` branches already integrated (on GitHub). Without `--apply` it only
shows; `--apply` removes whatever is safe (never one with uncommitted changes) and `--apply --finish`
also integrates the finished ones. `start` and `finish` already run the safe part of the cleanup
themselves.

The folder of an active task is never removed by `gc`: if the agent stopped and there is nothing to
integrate, close it with `scripts/agents finish <slug> --no-merge --remove`. A folder with no task
only leaves in the automatic cleanup after 2 hours of disuse.

Anyone changing the cleanup in `scripts/agents` runs `python scripts/test-agents.py`.
