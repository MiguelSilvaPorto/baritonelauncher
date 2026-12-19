//! Pure-Rust domain core of Baritone Orchestrator: world cache + append-only
//! world log, instruction queue, schematic diff, settings persistence,
//! Minecraft asset extraction (from the locally installed client jar only) and
//! the local TCP socket the NeoForge addon connects to.
//!
//! There is no Tauri/IPC layer here: the desktop app calls [`AppCore`] methods
//! directly on the UI thread, while the addon socket and the periodic
//! world-meta writer run on a private Tokio runtime owned by [`AppCore`].

pub mod addon_socket;
pub mod block_models;
pub mod instructions;
pub mod items;
pub mod minecraft_launch;
pub mod mobs;
pub mod player_skin;
pub mod schematic;
pub mod settings;
pub mod storage_index;
pub mod texture_atlas;
pub mod time_estimate;
pub mod vitals;
pub mod world_cache;
pub mod world_store;

use instructions::{
    ExploreParams, ExploreStyle, Instruction, InstructionKind, InstructionQueue, InstructionStatus,
    InstructionTarget,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use storage_index::{ItemTotal, StorageIndex};
use vitals::Vitals;
use world_cache::{BlockPos, ChunkPos, WorldCache, WorldSummary};

/// Shared application state. Every field is fed by real data from the Java
/// addon (local socket) or from the user's actions; nothing here is fabricated.
#[derive(Default)]
pub struct AppState {
    pub world: Mutex<WorldCache>,
    pub storage: Mutex<StorageIndex>,
    pub queue: Mutex<InstructionQueue>,
    pub vitals: Mutex<Option<Vitals>>,
    pub connection: Mutex<ConnectionStatus>,
    /// Outbound write channel to the Java addon. `None` = nobody connected; the
    /// queue still accepts instructions (they stay `Queued` until `hello`).
    pub addon_tx: Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>>,
    /// Last bot feet position reported by the addon in this connection.
    pub bot_pos: Mutex<Option<BlockPos>>,
    /// Last position the bot was ever seen at - not cleared on disconnect and
    /// persisted in `world.json` (offline anchor for the viewer).
    pub last_bot_pos: Mutex<Option<BlockPos>>,
    /// Bot feet position plus yaw/pitch.
    pub bot_pose: Mutex<Option<addon_socket::BotPose>>,
    /// Overworld clock in ticks (0..=23999).
    pub world_time: Mutex<Option<u32>>,
    pub player_skin: Mutex<Option<player_skin::PlayerSkin>>,
    pub mobs: Mutex<Option<mobs::MobSnapshot>>,
    /// Minecraft version reported in the addon's `hello` (or restored from the
    /// persisted world meta) - drives which local client jar is read.
    pub mc_version: Mutex<Option<String>>,
    /// Block lists for queued `Mine`/`Build` instructions, keyed by instruction id.
    pub schematics: Mutex<HashMap<String, Vec<schematic::SchematicBlock>>>,
    pub settings: Mutex<settings::Settings>,
    /// Process launched by the "Jogar" tab, if any.
    pub minecraft_process: Mutex<Option<std::process::Child>>,
    /// Last world metadata written to `world.json` (avoids redundant writes).
    saved_meta: Mutex<Option<world_store::WorldMeta>>,
}

/// Instruction ids are generated here (never by the addon) and only need to be
/// unique within one app session.
static NEXT_INSTRUCTION_ID: AtomicU64 = AtomicU64::new(1);

const MIN_EXPLORE_RADIUS: u32 = 16;
const MAX_EXPLORE_RADIUS: u32 = 5000;

/// Identifier used for the app data directory (same layout the Tauri shell
/// used, so existing `world.log`/`settings.json` files keep being found).
pub const APP_IDENTIFIER: &str = "dev.baritone.orchestrator";

/// Periodic interval for persisting the small `world.json` metadata.
const WORLD_META_INTERVAL_SECS: u64 = 5;

/// Sends one JSON line to the addon if one is connected.
pub fn send_to_addon(state: &AppState, line: String) {
    let sender = state.addon_tx.lock().unwrap().clone();
    if let Some(sender) = sender {
        let _ = sender.send(line);
    }
}

/// Dispatches the next executable `Queued` instruction if none is `Active` and
/// the addon is connected.
pub fn dispatch_next_instruction(state: &AppState) {
    if state.addon_tx.lock().unwrap().is_none() {
        return;
    }

    let next = {
        let mut queue = state.queue.lock().unwrap();
        if queue.active().is_some() {
            return;
        }
        queue.activate_next_queued(|instruction| encode_instruction(state, instruction).is_some())
    };
    let Some(instruction) = next else {
        return;
    };

    let Some(line) = encode_instruction(state, &instruction) else {
        let mut queue = state.queue.lock().unwrap();
        if let Some(item) = queue.by_id_mut(&instruction.id) {
            item.status = InstructionStatus::Queued;
        }
        return;
    };

    println!("[fila] despachando {} ({})", instruction.label, instruction.id);
    send_to_addon(state, line);
}

/// Serializes an instruction in the wire format the Java addon understands
/// (see `docs/PROTOCOL.md`). `None` = the kind (or payload) has no executor yet.
pub fn encode_instruction(state: &AppState, instruction: &Instruction) -> Option<String> {
    let id = &instruction.id;
    match instruction.kind {
        InstructionKind::TravelTo => {
            let target = instruction.target?;
            Some(
                json!({
                    "type": "instruction",
                    "id": id,
                    "kind": "travel_to",
                    "x": target.x,
                    "z": target.z,
                })
                .to_string(),
            )
        }
        InstructionKind::Explore => Some({
            let mut payload = match instruction.target {
                Some(target) => json!({
                    "type": "instruction",
                    "id": id,
                    "kind": "explore",
                    "x": target.x,
                    "z": target.z,
                }),
                None => json!({
                    "type": "instruction",
                    "id": id,
                    "kind": "explore",
                }),
            };
            if let Some(params) = instruction.explore {
                payload["radius"] = json!(params.radius);
                payload["style"] = json!(match params.style {
                    ExploreStyle::Circles => "circles",
                    ExploreStyle::Zigzag => "zigzag",
                });
            }
            payload.to_string()
        }),
        InstructionKind::Mine | InstructionKind::Build => {
            let blocks = state.schematics.lock().unwrap().get(id).cloned()?;
            let clearing = instruction.kind == InstructionKind::Mine;
            let blocks: Vec<serde_json::Value> = blocks
                .iter()
                .map(|block| {
                    json!({
                        "x": block.x,
                        "y": block.y,
                        "z": block.z,
                        "block": if clearing { "air" } else { block.block.as_str() },
                    })
                })
                .collect();
            Some(
                json!({
                    "type": "instruction",
                    "id": id,
                    "kind": if clearing { "mine" } else { "build" },
                    "blocks": blocks,
                })
                .to_string(),
            )
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub connected: bool,
    pub endpoint: Option<String>,
}

/// Result of applying the editor layer: counts and instruction ids only; block
/// lists stay in [`AppState::schematics`].
#[derive(Debug, Clone, Serialize)]
pub struct SchematicApplyResult {
    pub breaks: usize,
    pub builds: usize,
    pub instruction_ids: Vec<String>,
}

fn schematic_center(blocks: &[schematic::SchematicBlock]) -> Option<InstructionTarget> {
    let min_x = blocks.iter().map(|b| b.x).min()?;
    let max_x = blocks.iter().map(|b| b.x).max()?;
    let min_z = blocks.iter().map(|b| b.z).min()?;
    let max_z = blocks.iter().map(|b| b.z).max()?;
    Some(InstructionTarget {
        x: (min_x + max_x) / 2,
        z: (min_z + max_z) / 2,
    })
}

/// Data directory: `<user data>/dev.baritone.orchestrator` (Linux
/// `~/.local/share/dev.baritone.orchestrator/`, Windows
/// `%APPDATA%\dev.baritone.orchestrator\`).
pub fn app_data_dir() -> Result<PathBuf, String> {
    dirs::data_dir()
        .map(|dir| dir.join(APP_IDENTIFIER))
        .ok_or_else(|| "sem diretório de dados do usuário".to_string())
}

/// The running application: shared state, data directory and private Tokio
/// runtime hosting the addon socket listener and the metadata writer.
pub struct AppCore {
    state: Arc<AppState>,
    data_dir: PathBuf,
    _runtime: tokio::runtime::Runtime,
}

impl AppCore {
    /// Opens the persisted world + settings and starts the background tasks.
    /// Missing/corrupt files are logged and fall back to defaults so the app
    /// still opens.
    pub fn open() -> Result<Self, String> {
        let data_dir = app_data_dir()?;
        if let Err(err) = std::fs::create_dir_all(&data_dir) {
            eprintln!(
                "[app] não consegui criar o diretório de dados {}: {err}",
                data_dir.display()
            );
        }
        let state = Arc::new(AppState::default());
        load_persisted_world(&state, &data_dir);
        load_persisted_settings(&state, &data_dir);

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("baritone-core")
            .build()
            .map_err(|err| format!("não consegui iniciar o runtime do backend: {err}"))?;

        runtime.spawn(addon_socket::listen(state.clone()));
        {
            let state = state.clone();
            let dir = data_dir.clone();
            runtime.spawn(async move { world_meta_task(state, dir).await });
        }

        Ok(Self {
            state,
            data_dir,
            _runtime: runtime,
        })
    }

    /// Constructs an in-memory core without opening disk state or background
    /// tasks (tests and lightweight tooling).
    pub fn in_memory(data_dir: PathBuf) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| err.to_string())?;
        Ok(Self {
            state: Arc::new(AppState::default()),
            data_dir,
            _runtime: runtime,
        })
    }

    pub fn state(&self) -> &Arc<AppState> {
        &self.state
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Persists the small world metadata if it changed since the last write.
    pub fn save_world_meta(&self) {
        save_world_meta_if_changed(&self.state, &self.data_dir);
    }

    /* ---------- world ---------- */

    pub fn connection_status(&self) -> ConnectionStatus {
        self.state.connection.lock().unwrap().clone()
    }

    pub fn world_summary(&self) -> WorldSummary {
        let world = self.state.world.lock().unwrap();
        WorldSummary {
            chunks_explored: world.chunk_count() as u32,
            chunks_total_estimate: 0,
            bot_pos: *self.state.bot_pos.lock().unwrap(),
            last_bot_pos: *self.state.last_bot_pos.lock().unwrap(),
        }
    }

    pub fn world_chunks(&self) -> Vec<ChunkPos> {
        self.state.world.lock().unwrap().positions()
    }

    pub fn world_chunks_near(&self, x: i32, z: i32, limit: u32) -> Vec<ChunkPos> {
        let world = self.state.world.lock().unwrap();
        let positions = world.positions();
        world_cache::nearest_chunks(positions.iter(), x, z, (limit as usize).min(4096))
    }

    pub fn chunk_voxels(&self, x: i32, z: i32) -> Vec<u8> {
        self.state
            .world
            .lock()
            .unwrap()
            .chunk_voxels_bytes(ChunkPos { x, z })
    }

    /// Decoded voxels of a chunk straight from the cache/log (the UI renders
    /// from sections + tints without re-decoding the wire payload).
    pub fn chunk_decoded(&self, x: i32, z: i32) -> Option<world_cache::DecodedVoxels> {
        let bytes = self.chunk_voxels(x, z);
        if bytes.is_empty() {
            return None;
        }
        world_cache::decode_voxels(&bytes).ok()
    }

    /* ---------- queue ---------- */

    pub fn queue_snapshot(&self) -> Vec<Instruction> {
        self.state.queue.lock().unwrap().items.clone()
    }

    pub fn queue_push(
        &self,
        kind: InstructionKind,
        target: Option<InstructionTarget>,
        explore: Option<ExploreParams>,
    ) -> Result<Vec<Instruction>, String> {
        if let Some(params) = explore {
            if !(MIN_EXPLORE_RADIUS..=MAX_EXPLORE_RADIUS).contains(&params.radius) {
                return Err(format!(
                    "Raio de exploração precisa ficar entre {MIN_EXPLORE_RADIUS} e {MAX_EXPLORE_RADIUS} blocos."
                ));
            }
        }

        let label = match kind {
            InstructionKind::TravelTo => {
                let target = target.ok_or("Ir para precisa de coordenadas (x, z).")?;
                format!("Ir para ({}, {})", target.x, target.z)
            }
            InstructionKind::Explore => {
                let origin = match target {
                    Some(target) => format!(" a partir de ({}, {})", target.x, target.z),
                    None => String::new(),
                };
                match explore {
                    Some(params) => format!(
                        "Explorar {} blocos em {}{}",
                        params.radius,
                        match params.style {
                            ExploreStyle::Circles => "círculos",
                            ExploreStyle::Zigzag => "zigue-zague",
                        },
                        origin
                    ),
                    None => format!("Explorar{origin}"),
                }
            }
            _ => return Err("Esse tipo de instrução ainda não é executável.".to_string()),
        };

        let instruction = Instruction {
            id: format!("i{}", NEXT_INSTRUCTION_ID.fetch_add(1, Ordering::Relaxed)),
            kind,
            label,
            status: InstructionStatus::Queued,
            progress: 0.0,
            target,
            explore,
        };
        self.state.queue.lock().unwrap().push(instruction);
        dispatch_next_instruction(&self.state);
        Ok(self.state.queue.lock().unwrap().items.clone())
    }

    pub fn queue_cancel(&self, id: &str) -> Vec<Instruction> {
        let was_active = {
            let mut queue = self.state.queue.lock().unwrap();
            match queue.by_id_mut(id) {
                Some(item) if item.status == InstructionStatus::Active => {
                    item.status = InstructionStatus::Canceled;
                    true
                }
                Some(item) if item.status == InstructionStatus::Queued => {
                    item.status = InstructionStatus::Canceled;
                    false
                }
                _ => false,
            }
        };

        self.state.schematics.lock().unwrap().remove(id);

        if was_active {
            send_to_addon(
                &self.state,
                json!({ "type": "cancel", "id": id }).to_string(),
            );
            dispatch_next_instruction(&self.state);
        }
        self.state.queue.lock().unwrap().items.clone()
    }

    pub fn schematic_apply(
        &self,
        edits: &[schematic::BlockEdit],
    ) -> Result<SchematicApplyResult, String> {
        let diff = {
            let mut world = self.state.world.lock().unwrap();
            schematic::diff(&mut world, edits)
        };
        if diff.is_empty() {
            return Ok(SchematicApplyResult {
                breaks: 0,
                builds: 0,
                instruction_ids: Vec::new(),
            });
        }

        let mut ids = Vec::new();
        {
            let mut queue = self.state.queue.lock().unwrap();
            for (kind, blocks) in [
                (InstructionKind::Mine, &diff.break_blocks),
                (InstructionKind::Build, &diff.build_blocks),
            ] {
                if blocks.is_empty() {
                    continue;
                }
                let id = format!("i{}", NEXT_INSTRUCTION_ID.fetch_add(1, Ordering::Relaxed));
                let label = match kind {
                    InstructionKind::Mine => format!("Quebrar {} blocos (editor)", blocks.len()),
                    _ => format!("Construir {} blocos (editor)", blocks.len()),
                };
                queue.push(Instruction {
                    id: id.clone(),
                    kind,
                    label,
                    status: InstructionStatus::Queued,
                    progress: 0.0,
                    target: schematic_center(blocks),
                    explore: None,
                });
                self.state
                    .schematics
                    .lock()
                    .unwrap()
                    .insert(id.clone(), blocks.clone());
                ids.push(id);
            }
        }
        dispatch_next_instruction(&self.state);
        Ok(SchematicApplyResult {
            breaks: diff.break_blocks.len(),
            builds: diff.build_blocks.len(),
            instruction_ids: ids,
        })
    }

    /* ---------- state snapshots ---------- */

    pub fn storage_totals(&self) -> Vec<ItemTotal> {
        self.state.storage.lock().unwrap().aggregated_totals()
    }

    pub fn vitals_snapshot(&self) -> Option<Vitals> {
        self.state.vitals.lock().unwrap().clone()
    }

    pub fn bot_pose(&self) -> Option<addon_socket::BotPose> {
        *self.state.bot_pose.lock().unwrap()
    }

    pub fn world_time(&self) -> Option<u32> {
        *self.state.world_time.lock().unwrap()
    }

    pub fn player_skin(&self) -> Option<player_skin::PlayerSkin> {
        self.state.player_skin.lock().unwrap().clone()
    }

    pub fn nearby_mobs(&self) -> Option<mobs::MobSnapshot> {
        self.state.mobs.lock().unwrap().clone()
    }

    /* ---------- local client-jar assets ---------- */

    /// Minecraft version known from the addon handshake or persisted world
    /// meta (`None` until the addon connected at least once).
    pub fn mc_version(&self) -> Option<String> {
        self.state.mc_version.lock().unwrap().clone()
    }

    fn require_mc_version(&self) -> Result<String, String> {
        self.mc_version().ok_or_else(|| {
            "Ainda não sei a versão do Minecraft — conecte o addon primeiro.".to_string()
        })
    }

    pub fn get_texture_atlas(&self) -> Result<texture_atlas::TextureAtlas, String> {
        let version = self.require_mc_version()?;
        texture_atlas::build_or_load_atlas(&version)
    }

    pub fn get_entity_textures(&self) -> Result<HashMap<String, String>, String> {
        let version = self.require_mc_version()?;
        texture_atlas::build_or_load_entity_textures(&version)
    }

    pub fn get_block_models(&self) -> Result<Vec<u8>, String> {
        let version = self.require_mc_version()?;
        block_models::build_or_load_payload(&version)
    }

    /* ---------- settings ---------- */

    pub fn settings_get(&self) -> settings::Settings {
        self.state.settings.lock().unwrap().clone()
    }

    pub fn settings_set(&self, settings: settings::Settings) -> Result<settings::Settings, String> {
        let effective = settings.sanitized();
        let path = self.data_dir.join("settings.json");
        settings::save(&path, &effective)?;
        *self.state.settings.lock().unwrap() = effective.clone();
        Ok(effective)
    }

    pub fn settings_reset(&self) -> Result<settings::Settings, String> {
        let defaults = settings::Settings::default();
        let path = self.data_dir.join("settings.json");
        settings::save(&path, &defaults)?;
        *self.state.settings.lock().unwrap() = defaults.clone();
        Ok(defaults)
    }

    /* ---------- "Jogar" tab: launch Minecraft ---------- */

    pub fn minecraft_setup(&self) -> minecraft_launch::MinecraftSetup {
        let settings = self.settings_get();
        minecraft_launch::setup(&settings)
    }

    fn curseforge_root(&self) -> Result<PathBuf, String> {
        let settings = self.settings_get();
        minecraft_launch::detect_root(&settings.curseforge_root).ok_or_else(|| {
            if settings.curseforge_root.trim().is_empty() {
                "Instalação do CurseForge não encontrada — aponte a pasta na aba Config.".to_string()
            } else {
                format!(
                    "O caminho configurado não é uma instalação do CurseForge: {}",
                    settings.curseforge_root.trim()
                )
            }
        })
    }

    pub fn minecraft_instances(&self) -> Result<Vec<minecraft_launch::InstanceInfo>, String> {
        let root = self.curseforge_root()?;
        minecraft_launch::list_instances(&root)
    }

    pub fn minecraft_worlds(
        &self,
        instance_id: &str,
    ) -> Result<Vec<minecraft_launch::WorldInfo>, String> {
        let root = self.curseforge_root()?;
        let dir = minecraft_launch::instance_dir(&root, instance_id)?;
        minecraft_launch::list_worlds(&dir)
    }

    pub fn minecraft_launch_preview(
        &self,
        instance_id: &str,
        world_id: Option<&str>,
    ) -> Result<minecraft_launch::LaunchPreview, String> {
        let settings = self.settings_get();
        let root = self.curseforge_root()?;
        let plan = minecraft_launch::build_launch_plan(
            &settings,
            &root,
            instance_id,
            world_id,
            &self.data_dir,
        )?;
        Ok(minecraft_launch::LaunchPreview {
            command: minecraft_launch::preview_command_line(&plan),
            java: plan.java.to_string_lossy().to_string(),
            java_version: plan.java_version.clone(),
            log_path: plan.log_path.to_string_lossy().to_string(),
            version: plan.version,
            world: plan.world,
        })
    }

    pub fn minecraft_launch(
        &self,
        instance_id: &str,
        world_id: Option<&str>,
    ) -> Result<minecraft_launch::LaunchOutcome, String> {
        {
            let mut running = self.state.minecraft_process.lock().unwrap();
            if let Some(child) = running.as_mut() {
                match child.try_wait() {
                    Ok(None) => {
                        return Err(format!(
                            "O jogo já está aberto por este app (pid {}) — feche antes de abrir outro.",
                            child.id()
                        ));
                    }
                    _ => *running = None,
                }
            }
        }

        let settings = self.settings_get();
        let root = self.curseforge_root()?;
        let plan = minecraft_launch::build_launch_plan(
            &settings,
            &root,
            instance_id,
            world_id,
            &self.data_dir,
        )?;

        let mut command = std::process::Command::new(&plan.java);
        command.args(&plan.args).current_dir(&plan.cwd);
        if let Ok(log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&plan.log_path)
        {
            if let Ok(clone) = log.try_clone() {
                command.stdout(clone);
            }
            command.stderr(log);
        }
        let child = command
            .spawn()
            .map_err(|err| format!("não consegui abrir o Java ({}): {err}", plan.java.display()))?;
        let pid = child.id();
        *self.state.minecraft_process.lock().unwrap() = Some(child);

        Ok(minecraft_launch::LaunchOutcome {
            pid,
            java: plan.java.to_string_lossy().to_string(),
            java_version: plan.java_version,
            version: plan.version,
            world: plan.world,
        })
    }

    pub fn minecraft_game_status(&self) -> minecraft_launch::GameStatus {
        let mut process = self.state.minecraft_process.lock().unwrap();
        let Some(child) = process.as_mut() else {
            return minecraft_launch::GameStatus::default();
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                *process = None;
                minecraft_launch::GameStatus {
                    running: false,
                    pid: None,
                    exit_code: status.code(),
                }
            }
            Ok(None) => minecraft_launch::GameStatus {
                running: true,
                pid: Some(child.id()),
                exit_code: None,
            },
            Err(_) => minecraft_launch::GameStatus::default(),
        }
    }
}

impl Drop for AppCore {
    fn drop(&mut self) {
        save_world_meta_if_changed(&self.state, &self.data_dir);
    }
}

/* ---------- persistence helpers ---------- */

fn load_persisted_settings(state: &AppState, data_dir: &Path) {
    let path = data_dir.join("settings.json");
    match settings::load(&path) {
        Ok(Some(loaded)) => {
            *state.settings.lock().unwrap() = loaded;
            println!("[settings] preferências carregadas de {}", path.display());
        }
        Ok(None) => {}
        Err(err) => eprintln!("[settings] preferências ignoradas ({err}); usando padrões"),
    }
}

fn load_persisted_world(state: &AppState, data_dir: &Path) {
    let mut world = match WorldCache::open(data_dir) {
        Ok(world) => world,
        Err(err) => {
            eprintln!("[world_store] log do mundo indisponível ({err}); sem persistência");
            return;
        }
    };
    let legacy_version = match world.import_legacy_cache(data_dir) {
        Ok(version) => version,
        Err(err) => {
            eprintln!("[world_store] importação do cache antigo falhou ({err})");
            None
        }
    };

    let meta = match world_store::load_meta(&data_dir.join("world.json")) {
        Ok(Some(meta)) => meta,
        Ok(None) => world_store::WorldMeta::default(),
        Err(err) => {
            eprintln!("[world_store] metadados ignorados ({err}); usando padrões");
            world_store::WorldMeta::default()
        }
    };
    let version = meta.mc_version.clone().or(legacy_version);
    if let Some(version) = version {
        *state.mc_version.lock().unwrap() = Some(version);
    }
    *state.last_bot_pos.lock().unwrap() = meta.last_bot_pos;

    let chunks = world.chunk_count();
    *state.world.lock().unwrap() = world;
    println!(
        "[world_store] {chunks} chunks conhecidos em {}",
        data_dir.join("world.log").display()
    );
}

fn save_world_meta_if_changed(state: &AppState, data_dir: &Path) {
    let meta = world_store::WorldMeta {
        mc_version: state.mc_version.lock().unwrap().clone(),
        last_bot_pos: *state.last_bot_pos.lock().unwrap(),
    };
    let mut saved = state.saved_meta.lock().unwrap();
    if saved.as_ref() == Some(&meta) {
        return;
    }
    match world_store::save_meta(&data_dir.join("world.json"), &meta) {
        Ok(()) => *saved = Some(meta),
        Err(err) => eprintln!("[world_store] falha ao gravar metadados: {err}"),
    }
}

async fn world_meta_task(state: Arc<AppState>, data_dir: PathBuf) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(WORLD_META_INTERVAL_SECS)).await;
        save_world_meta_if_changed(&state, &data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instruction(id: &str, kind: InstructionKind) -> Instruction {
        Instruction {
            id: id.to_string(),
            kind,
            label: "teste".to_string(),
            status: InstructionStatus::Queued,
            progress: 0.0,
            target: None,
            explore: None,
        }
    }

    #[test]
    fn encodes_mine_and_build_with_the_stored_schematic() {
        let state = AppState::default();
        state.schematics.lock().unwrap().insert(
            "i1".to_string(),
            vec![schematic::SchematicBlock {
                x: 10,
                y: 64,
                z: -3,
                block: "stone".to_string(),
            }],
        );

        let build = instruction("i1", InstructionKind::Build);
        let line = encode_instruction(&state, &build).expect("build deveria ter payload");
        assert!(line.contains("\"kind\":\"build\""), "{line}");
        assert!(line.contains("\"block\":\"stone\""), "{line}");
        assert!(line.contains("\"y\":64"), "{line}");

        let mine = instruction("i1", InstructionKind::Mine);
        let line = encode_instruction(&state, &mine).expect("mine deveria ter payload");
        assert!(line.contains("\"kind\":\"mine\""), "{line}");
        assert!(line.contains("\"block\":\"air\""), "{line}");

        state.schematics.lock().unwrap().clear();
        assert!(encode_instruction(&state, &build).is_none());
        assert!(encode_instruction(&state, &mine).is_none());
        assert!(encode_instruction(&state, &instruction("i2", InstructionKind::Craft)).is_none());
    }

    #[test]
    fn queue_push_validates_and_enqueues_explore_params() {
        let core = AppCore::in_memory(std::env::temp_dir()).unwrap();
        let err = core
            .queue_push(
                InstructionKind::Explore,
                None,
                Some(ExploreParams {
                    radius: 4,
                    style: ExploreStyle::Circles,
                }),
            )
            .unwrap_err();
        assert!(err.contains("Raio de exploração"));

        let queue = core
            .queue_push(
                InstructionKind::Explore,
                Some(InstructionTarget { x: 10, z: -20 }),
                Some(ExploreParams {
                    radius: 256,
                    style: ExploreStyle::Zigzag,
                }),
            )
            .unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].status, InstructionStatus::Queued);
        assert!(queue[0].label.contains("256"));
        assert!(queue[0].label.contains("zigue-zague"));

        let cancelled = core.queue_cancel(&queue[0].id);
        assert_eq!(cancelled[0].status, InstructionStatus::Canceled);
    }
}
