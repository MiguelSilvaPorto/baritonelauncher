# Baritone Orchestrator — working guide (AI)

> **Mirror:** [`CLAUDE.md`](CLAUDE.md) is a byte-for-byte copy of this file. Every edit here must be
> applied to both — the cheap way is `cp AGENTS.md CLAUDE.md` after editing.

## 1. Non-negotiable rules

1. **No fabricated data in shipped UI.** Every `AppCore` method in `crates/core/src/lib.rs`
   returns real state — `connection_status`/`vitals_snapshot` reflect the addon's actual socket
   messages when connected, `queue_snapshot` reflects the real instruction queue
   (`queue_push`/`queue_cancel` + `instruction_status` from the addon), and `storage_totals` still
   returns an empty vector because nothing populates it yet. If you're tempted to hardcode a sample
   queue, chest or terrain so the UI "looks alive," don't — render the honest empty state instead
   (see `visible_queue`/`draw_storage_footer`/`viewer_canvas` in `crates/app/src/views.rs`) and say
   in your reply that the feature has no backend yet. Mob kinds without a model keep only their
   projected label; player without a skin renders neutral placeholder gray.
2. **Never hardcode colors in UI code.** Use the tokens in `crates/app/src/theme.rs` (`BG_*`,
   `TEXT*`, `AMBER*`, `TEAL*`, `SUCCESS`, `DANGER`, `BORDER*`); they mirror the `docs/SPEC.md`
   "Identidade visual" table. Don't introduce new colors without updating that section first.
3. **Color has meaning, never decoration.** Âmbar = ação/planejado (ghost instructions, primary
   actions). Teal = estado atual/progresso (bot position, active queue item). Verde = concluído.
   Don't reach for a new accent color for something that already fits one of these.
4. **Changelog is mandatory for features.** Every feature addition, change, or removal must update
   [`docs/CHANGELOG.md`](docs/CHANGELOG.md) in the same task, under the **`[Não lançado]`** section
   (top of the file).
5. **PT-BR is the UI language.** All user-facing strings (labels, empty states, error messages) are
   in Brazilian Portuguese. Code, comments, commit messages, and this file are in English.
6. **New features go in the Rust crates.** Add domain methods to `AppCore` in
   `crates/core/src/lib.rs` (they are called directly by the UI — there is no IPC command list);
   the UI lives in `crates/app`. The Java addon is only the Minecraft-side bridge/socket peer.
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
    redistributing game files. `texture_atlas.rs`/`block_models.rs` only read the client jar the
    user already has installed locally (`~/.minecraft/versions/...`) and write derived caches to
    the gitignored `crates/core/.cache/`. If you extend asset ingestion (models, sounds,
    `minecraft-data` itself), follow the same pattern: read from what's already installed, cache
    outside git, never fetch from Mojang's CDN or vendor a copy into the repo.

## 2. What it is

A desktop app written **100% in Rust** (Cargo workspace: `crates/core` + `crates/app`, egui/eframe +
wgpu; no Tauri, no Node/npm/Vite, no WebView/JS) that orchestrates a **Baritone** (Minecraft
pathfinding mod) bot from outside the game: its own world viewer, an instruction queue, a
WorldEdit-style schematic editor, and a chest/storage index. Full product spec in
[`docs/SPEC.md`](docs/SPEC.md). The Minecraft side is a Java NeoForge addon in `mod-addon/`; the
desktop app itself is pure Rust and needs only Cargo to build/run.

> Status: **pure-Rust app complete (stage 5 cleanup done)**. Identifier:
> `dev.baritone.orchestrator`. `crates/core` holds the real domain logic (world cache/log, addon
> socket, queue, schematic diff, settings, Minecraft asset extraction) with no Tauri dependency;
> `crates/app` is the native egui/eframe + wgpu UI: real HUD, Fila, Armazém, Config, Jogar,
> palette/atlas, wgpu terrain viewer (chunks, textures, block models, fluids, sky/day-night, vanilla
> clouds, real player skin/model wide+slim, real mob models/labels, fog, camera, target picking +
> queue popup, instruction markers) and the wgpu schematic editor (select/place/break tools, region
> selection, amber ghosts, hover cursor, apply→queue). Chest data and `minecraft-data` ingestion do
> not exist yet — see "Known gaps" below and in `README.md` before claiming something works.

## 3. Where you are

At the repository root — the app directory. It contains:

- `Cargo.toml` — workspace root (`crates/core`, `crates/app`).
- `crates/core/src/` — pure-Rust domain core: `lib.rs` (`AppCore`/`AppState` + background tasks) +
  one module per domain concept (`world_cache.rs`, `world_store.rs`, `addon_socket.rs`,
  `instructions.rs`, `schematic.rs`, `settings.rs`, `storage_index.rs`, `items.rs`, `vitals.rs`,
  `time_estimate.rs`, `mobs.rs`, `player_skin.rs`, `texture_atlas.rs`, `block_models.rs`,
  `minecraft_launch.rs`). No Tauri/IPC types; tests live here. Asset caches derived from the
  user's local client jar live in the gitignored `crates/core/.cache/`.
- `crates/app/src/` — native egui/eframe frontend: `main.rs` (window/run), `app.rs` (polling,
  snapshots, settings debounce, asset loading, chunk worker, launch state), `theme.rs` (visual
  tokens), `views.rs` (titlebar/rail + six views + projected mob labels), `palette.rs` (atlas decode
  + block palette + clouds image), `renderer.rs` (wgpu offscreen 3D viewer, camera,
  sky/fog/clouds/model pipelines/overlays), `mesher.rs` (CPU chunk meshing, fluids, lighting,
  picking), `block_models.rs` (payload decoder/variant matching), `models.rs` (player + mob
  ModelPart.Cube geometry/UVs, 20 Hz animations, walk cycle, mob kind → model/texture mapping).
- `mod-addon/` — **real NeoForge project** (from the official MDK), bridges Baritone to the socket
  above. See its `README.md` for what's implemented vs. still missing.
- `docs/SPEC.md` — the full product/architecture spec. Treat it as the source of truth for behavior
  that isn't implemented yet; don't re-derive decisions it already made.
- `docs/CHANGELOG.md` — user-facing history; every change updates `[Não lançado]` at the top.
- `docs/PROTOCOL.md`, `docs/CONFIG.md`, `docs/README.md` — socket protocol, Config fields, doc
  index. `scripts/agents` — multi-agent worktree/reservation workflow (section 9).

The egui UI is immediate-mode: `views::draw(app, ctx)` lays out titlebar, left rail and the active
view from `ViewMode` every frame; no DOM, HTML, CSS or JS is involved.

## 4. Stack

- **App:** Rust (edition 2021) · Cargo workspace (`crates/core`, `crates/app`) ·
  `eframe`/`egui` 0.31 + `egui-wgpu`/`wgpu` 24 (native window + GPU rendering, no WebView) ·
  `serde`/`serde_json` · `tokio` (powers `addon_socket.rs`, the local TCP server the Java addon
  connects to) · `flate2` (zlib payloads: `chunk_voxels` and the persisted `world.log`) ·
  `image`/`zip`/`base64` (read-only local jar/texture extraction in `texture_atlas.rs` and
  `block_models.rs`, see rule 10 in section 1).
- **Styling:** `crates/app/src/theme.rs` holds the fixed dark tokens from `docs/SPEC.md`
  ("Identidade visual") — bg base `#0a0c0f`, panels `#101317`/`#14181d`, borders `#1f242b`/`#262c34`,
  text `#e7eaee`/`#9aa2ad`/`#7c8592`, amber `#f2b155`, teal `#5eead4`, success `#4ade80`, danger
  `#f2555f`. Don't add colors without updating the spec table and `theme.rs` first.
- **Addon:** Java 25 · NeoForge (ModDevGradle) · `mod-addon/`, a normal Gradle project you build with
  `./gradlew` from inside that directory — it is not part of the Cargo build (it must stay Java to
  load inside Minecraft next to Baritone).

## 5. Commands (pure-Rust app — no Node/npm required)

```bash
cargo run -p baritone-orchestrator   # builds and runs the full native app (egui + wgpu)
cargo check --workspace              # type-check core + app
cargo test --workspace               # core + app tests (atlas/entity tests skip if no local jar)
cargo build -p baritone-orchestrator # debug binary target/debug/baritone-orchestrator(.exe)
```

There is no Node/npm/Vite/Tauri toolchain anymore — don't reintroduce one.

## 6. Architecture at a glance

### Core (`crates/core`)

- **`AppCore`** — owns `Arc<AppState>` + private Tokio runtime. `AppCore::open()` creates
  `<data_dir>/dev.baritone.orchestrator`, loads the persisted world (`world_store.rs` log +
  `world.json`) and settings (`settings.json`), then spawns `addon_socket::listen` and the periodic
  world-meta writer. Public methods: `connection_status`, `world_summary`, `world_chunks`,
  `world_chunks_near`, `chunk_voxels`, `chunk_decoded`, `queue_snapshot`, `queue_push`,
  `queue_cancel`, `schematic_apply`, `storage_totals`, `vitals_snapshot`, `bot_pose`, `world_time`,
  `player_skin`, `nearby_mobs`, `get_texture_atlas`, `get_entity_textures`, `get_block_models`,
  `settings_get/set/reset`, `minecraft_setup`, `minecraft_instances`, `minecraft_worlds`,
  `minecraft_launch_preview`, `minecraft_launch`, `minecraft_game_status`.
- **`addon_socket.rs`** — TCP server on `127.0.0.1:31173`, one JSON message per line, **both
  directions** (`docs/PROTOCOL.md`). Addon → app: `hello` (connects + stores mc_version + dispatches
  queued instructions), `vitals` (1x/s), `position` (feet + yaw/pitch, ~4x/s), `world_time` (ticks),
  `player_skin` (base64 PNG + `wide`/`slim`), `entities` (~4x/s snapshot of living mobs within 32
  blocks: id, kind, localized name, category, health/max, distance, height, body yaw, head
  pitch/yaw, `is_baby`, `tint` for sheep wool), `chunk_voxels` (palette + indices per 16³ section,
  per-column biome tints, per-section light, blockstate props — payload v5; v2–v4 still accepted),
  `instruction_status` (`active`/`paused`/`done`/`failed` + optional progress). App → addon:
  `instruction` (`travel_to`/`explore`/`mine`/`build` with the editor block list) and `cancel`;
  written by a task consuming `AppState.addon_tx`. Extending the protocol means changing both this
  enum and the Java client in lockstep.
- **`world_cache.rs` / `world_store.rs`** — sparse per-chunk voxel cache (`WorldCache`, bounded
  working set over the disk log) and persistence: `world.log` is an append-only chunk log
  (zlib-compressed payloads, compacted when slack doubles live data); `world.json` holds small meta
  (mc_version + last bot position); legacy `world.cache` is imported once.
- **`texture_atlas.rs` / `block_models.rs`** — read-only extraction from the locally installed client
  jar: block texture atlas with animated frames + `clouds.png` data URL, entity textures map
  (`textures/entity/...` PNG data URLs), and baked non-cube block model payload; caches under
  `crates/core/.cache/`.
- **`instructions.rs` / `schematic.rs` / `settings.rs`** — queue with statuses and
  `activate_next_queued` predicate; schematic diff (`BlockEdit` → `break_blocks`/`build_blocks`,
  edits on unknown chunks ignored, block names only for now); clamped persisted preferences.
- Other modules: `mobs.rs`, `player_skin.rs`, `storage_index.rs`, `items.rs`, `vitals.rs`,
  `time_estimate.rs`, `minecraft_launch.rs`.

### Frontend (`crates/app`)

- **`App`** — `App::tick` polls `AppCore` at `settings.state_interval_ms` (default 1s) and
  `bot_pose` + `nearby_mobs` at `pose_interval_ms` (default 250ms); don't reintroduce one-shot
  calls. Config controls stay disabled until settings load; edits are debounced 300ms and the
  backend's effective clamped value wins. Background threads load atlas, block models and entity
  textures when `mc_version` is known; player skin PNGs are decoded once per URL and forwarded to
  the viewer; chunks stream through a worker thread. `views.rs` draws titlebar, rail, six views
  (Viewer/Editor with the shared 3D canvas + projected PT-BR mob labels + bot coords + target
  popup; Fila; Armazém; Config; Jogar) and honest empty states.
- **`Viewer` (`renderer.rs`)** — wgpu offscreen 3D scene shown as an egui native texture: chunk
  meshes (real voxels, smooth lighting, biome tints, fluids with animated frames, baked block
  models from `get_block_models`), mipmapped sRGB atlas, sky gradient/day-night from real
  `world_time`, fog, **vanilla clouds** (`clouds.png` from the local jar: 12×12×4-block box per
  solid texel, height 192.33, drift 0.6 block/s, 3×3 tiles over a 3072-block period, per-face
  shading, day/night color, fade as the camera crosses the layer), **player model** (real addon
  skin wide/slim, `ModelPart.Cube` 64×64 geometry/overlays, 20 Hz walk + smoothed yaw, neutral
  placeholder gray without skin, no fog) and **mob models** (supported kinds via `models.rs` +
  local-jar entity textures, 20 Hz `setupAnim` animations, sheep wool overlay tinted by real
  `tint`, interpolated positions ~10 Hz follow with teleport snap, projected labels with hostile
  danger styling). Editor state lives here too: select/place/break tools, region selection
  (two clicks or drag), amber ghost boxes, hover/selection boxes, apply diff → queue.
- **`models.rs`** — ported Minecraft `ModelPart.Cube` geometry/UV tables (standard skin layout),
  Euler ZYX part matrices, player + 15 mob model definitions (player wide/slim, humanoid, baby
  zombie, skeleton, creeper, spider, cow/baby, pig/baby, sheep/sheep fur/baby, chicken/baby),
  `resolve_mob` kind/baby/wool mapping, animations and `WalkCycle`/`lerp_angle_deg`.
- **`mesher.rs` / `block_models.rs` / `palette.rs` / `theme.rs`** — CPU chunk meshing + DDA picking
  + surface lookup; block model payload decode/variant matching; atlas/clouds decode, palette icons;
  visual tokens.

### Addon (`mod-addon/`)

- Java NeoForge project (`BaritoneOrchestratorAddon.java` common entry + `BaritoneOrchestratorAddonClient.java`
  client-only bridge): reads vitals/position/skin/world_time every tick, subscribes to chunk loads
  and serializes chunks after the light engine settles (daylight fallback after 5s), scans nearby
  living entities (~4x/s), drains reverse-channel instructions and runs `travel_to`
  (`ICustomGoalProcess`), `explore` (`IExploreProcess` or own waypoint loop), `mine`/`build`
  (`IBuilderProcess.build` with a sparse `OrchestratorSchematic`); reconnects with 5s backoff.
  `neoforge.mods.toml` declares Baritone (`modId="baritoe"`) required.

## 7. Known gaps (be honest about these, don't paper over them)

- **No chest/inventory data.** `StorageIndex` stays empty and in-memory only — `chunk_voxels`
  carries terrain, not block entities, and there's no `ContainerScreen` simulation; `items.rs`
  structs exist but nothing populates them (no `minecraft-data` ingestion).
- **Chunks are a snapshot, not a live world.** Block changes after chunk load (mining/placing) are
  not resent until reload; there is no per-block delta channel; block entities (chests, signs,
  banners, beds' second half) are not rendered.
- **Instructions cover `travel_to`/`explore`/`mine`/`build`.** `FetchFromChest`/`Craft`/`Smelt`
  have no addon executor and the UI composer only creates `travel_to`/`explore`.
- **No `SurvivalProcess`/threat reaction or `ContainerScreen` simulation.** The addon scans mobs
  and streams `entities`; nothing fights, flees or raises a shield.
- **Mob models cover the common overworld kinds; the rest stay labels.** Supported: zombie
  (drowned/husk + baby), skeleton (stray/wither/bogged), creeper, spider (cave spider scale 0.7),
  cow (+ baby, mooshroom), pig (+ baby), sheep (wool layer tinted by dye color, gone when sheared)
  and chicken (+ baby). Anything else keeps only the projected label. No equipment/held-item layer,
  no hurt/death animation, cold/warm variants use temperate textures.
- **Clouds use fixed overworld height (192.33) and the viewer's fog/fade.** The addon doesn't send
  the dimension; the layer fades out as the camera reaches/crosses its height so it never blinds
  the view from above.
- **Biome tint is per column (surface) and only for what the viewer draws.** Underground blocks use
  the surface biome; no per-biome sky/fog color; per-power tints approximated (redstone fixed red).
- **Block models come from the vanilla jar, so modded blocks stay cubes.** Textures the atlas skips
  (static 32×32) render as tinted white on those faces.
- **Jogar tab: offline launch, CurseForge only.** `minecraft_launch.rs` builds the command line from
  installed version JSONs with `--accessToken 0` (singleplayer works; online-mode servers refuse);
  no Microsoft login; CurseForge install detection only (`~/Documents/curseforge/minecraft`,
  configurable).
- **One global `world.log`** per app mixes chunks from different servers/worlds (no per-world
  separation yet).
- **Viewer draws a bounded window** around bot/camera (`keepRadiusChunks` from Config fog, max 26
  chunks; `fog_far` capped at 400 blocks); out-of-window chunks stay on disk and return later.
- **Schematic editor:** block names only (no blockstate/variant picker; stairs/slabs/logs place as
  the plain block), no `.litematic` import, palette derives names from atlas textures instead of a
  real block registry.

## 8. Language and comment rules

- English is the default language for source code, comments, commit messages, and this file.
- User-facing strings in the app itself (egui labels in `crates/app/src/views.rs`, rendered error
  messages) are in Brazilian Portuguese — see rule 5 above.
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
  `scripts/agents claim crates/core/src/lib.rs`. Two tasks can work in the same module as long as they
  touch different files; `finish` merges commits itself.
- `scripts/agents who <caminho>` shows who reserved something. Never edit a file reserved by another
  task.
- In Claude Code, the hook in `.claude/settings.json` runs before every Edit/Write: it automatically
  reserves what is free and **blocks** edits to files reserved by another task. Other AIs don't have
  that block and must run `claim` themselves.
- Builds and tests run in the task worktree (`cargo test --workspace` / `cargo check --workspace`).
  Rust builds stay in each task's own worktree/target (or a shared `CARGO_TARGET_DIR`).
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
   into your branch, merges any submodules touched, runs the project's tests (by default `cargo test`
   of the workspace — override with `--test-cmd` or `BARITONE_AGENTS_TEST`, skip with `--no-test`), advances `main` by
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
