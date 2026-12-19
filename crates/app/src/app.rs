//! Application state, polling and background asset loading for the pure-Rust
//! egui frontend. All data shown comes from [`AppCore`] (or from the locally
//! installed client jar); empty states are rendered honestly when there is
//! nothing yet.

use crate::palette::{self, LoadedAtlas};
use crate::renderer::Viewer;
use crate::theme;
use baritone_orchestrator_core::addon_socket::BotPose;
use baritone_orchestrator_core::instructions::{
    ExploreParams, ExploreStyle, Instruction, InstructionKind, InstructionStatus,
    InstructionTarget,
};
use baritone_orchestrator_core::minecraft_launch::{
    GameStatus, InstanceInfo, LaunchPreview, MinecraftSetup, WorldInfo,
};
use baritone_orchestrator_core::mobs::MobSnapshot;
use baritone_orchestrator_core::player_skin::PlayerSkin;
use baritone_orchestrator_core::settings::Settings;
use baritone_orchestrator_core::storage_index::ItemTotal;
use baritone_orchestrator_core::vitals::Vitals;
use baritone_orchestrator_core::world_cache::{ChunkPos, DecodedVoxels, WorldSummary};
use baritone_orchestrator_core::{AppCore, ConnectionStatus};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Viewer,
    Editor,
    Fila,
    Armazem,
    Config,
    Jogar,
}

impl ViewMode {
    pub const ALL: [ViewMode; 6] = [
        ViewMode::Viewer,
        ViewMode::Editor,
        ViewMode::Fila,
        ViewMode::Armazem,
        ViewMode::Config,
        ViewMode::Jogar,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ViewMode::Viewer => "Viewer",
            ViewMode::Editor => "Editor de schematic",
            ViewMode::Fila => "Fila",
            ViewMode::Armazem => "Armazém",
            ViewMode::Config => "Configurações",
            ViewMode::Jogar => "Jogar (abrir o Minecraft)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleChoice {
    Auto,
    Circles,
    Zigzag,
}

impl StyleChoice {
    pub fn label(self) -> &'static str {
        match self {
            StyleChoice::Auto => "automático",
            StyleChoice::Circles => "círculos",
            StyleChoice::Zigzag => "zigue-zague",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ComposerState {
    pub x: String,
    pub z: String,
    pub radius: String,
    pub style: StyleChoice,
}

impl Default for ComposerState {
    fn default() -> Self {
        Self {
            x: String::new(),
            z: String::new(),
            radius: String::new(),
            style: StyleChoice::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditMode {
    Select,
    Place,
    Break,
}

pub struct LaunchUi {
    pub loaded: bool,
    pub setup: Option<MinecraftSetup>,
    pub instances: Vec<InstanceInfo>,
    pub worlds: Vec<WorldInfo>,
    pub instance_id: Option<String>,
    pub status: String,
    pub status_error: bool,
    pub preview: Option<LaunchPreview>,
    pub loading: bool,
}

impl Default for LaunchUi {
    fn default() -> Self {
        Self {
            loaded: false,
            setup: None,
            instances: Vec::new(),
            worlds: Vec::new(),
            instance_id: None,
            status: String::new(),
            status_error: false,
            preview: None,
            loading: false,
        }
    }
}

pub struct App {
    pub core: Arc<AppCore>,
    pub view: ViewMode,
    pub next_state_at: Instant,
    pub next_pose_at: Instant,

    pub status: ConnectionStatus,
    pub world: WorldSummary,
    pub queue: Vec<Instruction>,
    pub totals: Vec<ItemTotal>,
    pub vitals: Option<Vitals>,
    pub skin: Option<PlayerSkin>,
    pub mobs: Option<MobSnapshot>,
    pub world_time: Option<u32>,
    pub game_status: GameStatus,
    pub last_bot_pose: Option<BotPose>,

    pub settings: Option<Settings>,
    pub settings_dirty_at: Option<Instant>,
    pub config_status: String,
    pub config_status_error: bool,
    pub config_status_until: Option<Instant>,

    pub composer_side: ComposerState,
    pub composer_full: ComposerState,
    pub canceled_seen: HashMap<String, Instant>,
    pub queue_error: Option<String>,

    // Editor / palette (the 3D editing state lives in Viewer).
    pub editor_status: String,
    pub palette_query: String,
    pub palette_category: String,
    pub atlas: Option<LoadedAtlas>,
    pub atlas_loading: bool,
    pub atlas_failed: Option<String>,
    pub atlas_rx: Option<Receiver<Result<baritone_orchestrator_core::texture_atlas::TextureAtlas, String>>>,
    pub palette_blocks: Vec<String>,
    pub palette_icons: HashMap<String, Option<egui::TextureHandle>>,
    pub skin_texture: Option<(String, egui::TextureHandle)>,
    pub skin_decoded: Option<(String, image::RgbaImage)>,

    // 3D viewer + chunk streaming / asset loading.
    pub viewer: Option<Viewer>,
    pub chunk_req_tx: Sender<ChunkPos>,
    pub chunk_res_rx: Receiver<(ChunkPos, Option<DecodedVoxels>)>,
    pub pending_chunks: HashSet<ChunkPos>,
    pub block_models_rx: Option<Receiver<Result<Vec<u8>, String>>>,
    pub block_models_loading: bool,
    pub block_models_loaded: bool,
    pub block_models_failed: bool,
    pub entity_textures_rx:
        Option<Receiver<Result<HashMap<String, image::RgbaImage>, String>>>,
    pub entity_textures_loading: bool,
    pub entity_textures_loaded: bool,
    pub entity_textures_failed: bool,
    pub framed_offline: bool,
    pub target_radius: String,
    pub target_style: StyleChoice,
    pub popup_rect: Option<egui::Rect>,
    pub last_frame_at: Instant,
    pub frame_dt: f32,

    pub launch: LaunchUi,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, core: AppCore) -> Self {
        theme::install(&cc.egui_ctx);
        let core = Arc::new(core);
        let settings = Some(core.settings_get());
        let now = Instant::now();

        let (chunk_req_tx, chunk_req_rx) = mpsc::channel::<ChunkPos>();
        let (chunk_res_tx, chunk_res_rx) =
            mpsc::channel::<(ChunkPos, Option<DecodedVoxels>)>();
        {
            let core = core.clone();
            std::thread::spawn(move || {
                while let Ok(pos) = chunk_req_rx.recv() {
                    let decoded = core.chunk_decoded(pos.x, pos.z);
                    if chunk_res_tx.send((pos, decoded)).is_err() {
                        break;
                    }
                }
            });
        }
        let viewer = cc.wgpu_render_state.as_ref().map(Viewer::new);

        let mut app = Self {
            core,
            view: ViewMode::Viewer,
            next_state_at: now,
            next_pose_at: now,
            status: ConnectionStatus::default(),
            world: WorldSummary {
                chunks_explored: 0,
                chunks_total_estimate: 0,
                bot_pos: None,
                last_bot_pos: None,
            },
            queue: Vec::new(),
            totals: Vec::new(),
            vitals: None,
            skin: None,
            mobs: None,
            world_time: None,
            game_status: GameStatus::default(),
            last_bot_pose: None,
            settings,
            settings_dirty_at: None,
            config_status: String::new(),
            config_status_error: false,
            config_status_until: None,
            composer_side: ComposerState::default(),
            composer_full: ComposerState::default(),
            canceled_seen: HashMap::new(),
            queue_error: None,
            editor_status: String::new(),
            palette_query: String::new(),
            palette_category: "all".to_string(),
            atlas: None,
            atlas_loading: false,
            atlas_failed: None,
            atlas_rx: None,
            palette_blocks: Vec::new(),
            palette_icons: HashMap::new(),
            skin_texture: None,
            skin_decoded: None,
            viewer,
            chunk_req_tx,
            chunk_res_rx,
            pending_chunks: HashSet::new(),
            block_models_rx: None,
            block_models_loading: false,
            block_models_loaded: false,
            block_models_failed: false,
            entity_textures_rx: None,
            entity_textures_loading: false,
            entity_textures_loaded: false,
            entity_textures_failed: false,
            framed_offline: false,
            target_radius: String::new(),
            target_style: StyleChoice::Auto,
            popup_rect: None,
            last_frame_at: now,
            frame_dt: 0.016,
            launch: LaunchUi::default(),
        };
        app.editor_status = "Escolha uma ferramenta e clique no bloco: com Selecionar, clique nos dois cantos (ou arraste de um para o outro) para marcar a região. Com a ferramenta ativa, o esquerdo edita — direito orbita e meio move a câmera.".to_string();
        app.apply_viewer_settings();
        app.refresh_state();
        app.refresh_pose();
        app
    }

    pub fn apply_viewer_settings(&mut self) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if let Some(viewer) = &mut self.viewer {
            viewer.apply_settings(
                settings.fog_far,
                settings.mesh_budget_ms,
                settings.max_pixel_ratio,
                settings.fps_cap,
                settings.unfocused_fps,
            );
        }
    }

    pub fn state_interval(&self) -> Duration {
        Duration::from_millis(
            self.settings
                .as_ref()
                .map(|s| s.state_interval_ms as u64)
                .unwrap_or(1000),
        )
    }

    pub fn pose_interval(&self) -> Duration {
        Duration::from_millis(
            self.settings
                .as_ref()
                .map(|s| s.pose_interval_ms as u64)
                .unwrap_or(250),
        )
    }

    pub fn set_view(&mut self, view: ViewMode) {
        if self.view == view {
            return;
        }
        self.view = view;
        if view == ViewMode::Jogar {
            self.refresh_launch();
        }
        if view == ViewMode::Editor {
            if let Some(viewer) = self.viewer.as_mut() {
                viewer.set_target_block(None);
            }
            self.update_editor_status();
        }
    }

    pub fn update_editor_status(&mut self) {
        let Some(viewer) = self.viewer.as_ref() else {
            return;
        };
        let (total, breaks, builds) = viewer.edit_stats();
        let region = viewer.selection();
        let pending = viewer.pending_corner();
        let place = viewer.place_block().map(str::to_string);
        let tool = viewer.edit_mode();
        let mut parts: Vec<String> = Vec::new();
        if total == 0 {
            parts.push("nenhuma edição".to_string());
        } else {
            parts.push(format!(
                "{total} edições ({breaks} quebrar / {builds} colocar)"
            ));
        }
        if let Some((min, max)) = region {
            let size = format!(
                "{}×{}×{}",
                max.x - min.x + 1,
                max.y - min.y + 1,
                max.z - min.z + 1
            );
            parts.push(format!("região {size} em ({}, {}, {})", min.x, min.y, min.z));
        } else if let Some(p) = pending {
            parts.push(format!(
                "canto A em ({}, {}, {}) - clique (ou arraste) o canto oposto",
                p.x, p.y, p.z
            ));
        }
        if let Some(place) = place {
            parts.push(format!("bloco: {place}"));
        }
        parts.push(
            if tool.is_some() {
                "esquerdo edita (arraste marca a região) · direito orbita · meio move"
            } else {
                "nenhuma ferramenta ativa - esquerdo orbita"
            }
            .to_string(),
        );
        self.editor_status = parts.join(" · ");
    }

    pub fn apply_editor_edits(&mut self) {
        let Some(viewer) = self.viewer.as_ref() else {
            return;
        };
        let edits = viewer.edits();
        if edits.is_empty() {
            return;
        }
        match self.core.schematic_apply(&edits) {
            Ok(result) => {
                if let Some(viewer) = self.viewer.as_mut() {
                    viewer.clear_edits();
                    viewer.clear_selection();
                }
                self.queue = self.core.queue_snapshot();
                if result.breaks == 0 && result.builds == 0 {
                    self.editor_status =
                        "As edições já batem com o mundo real - nada pra enfileirar.".to_string();
                } else {
                    self.editor_status = format!(
                        "Na fila: {} blocos pra quebrar e {} pra construir. No criativo o bot pega os blocos sozinho; no survival ele só constrói o que já tem no inventário.",
                        result.breaks, result.builds
                    );
                }
            }
            Err(err) => {
                eprintln!("[editor] aplicar falhou: {err}");
                self.editor_status =
                    "Falha ao aplicar as edições - veja o log do app.".to_string();
            }
        }
    }

    pub fn refresh_state(&mut self) {
        self.next_state_at = Instant::now() + self.state_interval();
        self.status = self.core.connection_status();
        self.world = self.core.world_summary();
        self.queue = self.core.queue_snapshot();
        self.totals = self.core.storage_totals();
        self.vitals = self.core.vitals_snapshot();
        self.skin = self.core.player_skin();
        self.mobs = self.core.nearby_mobs();
        self.world_time = self.core.world_time();
        self.game_status = self.core.minecraft_game_status();

        if let Some(viewer) = self.viewer.as_mut() {
            if !self.status.connected
                && self.world.bot_pos.is_none()
                && self.world.last_bot_pos.is_some()
                && !self.framed_offline
            {
                self.framed_offline = true;
                if let Some(pos) = self.world.last_bot_pos {
                    viewer.frame_on(pos);
                }
            }
            let has_world = self.world.chunks_explored > 0;
            if !self.status.connected && !has_world {
                viewer.clear();
            } else {
                let ghosts: Vec<(String, bool, i32, i32)> = self
                    .queue
                    .iter()
                    .filter(|item| {
                        item.target.is_some()
                            && matches!(
                                item.status,
                                InstructionStatus::Queued | InstructionStatus::Active
                            )
                    })
                    .filter_map(|item| {
                        let target = item.target?;
                        Some((
                            item.id.clone(),
                            item.status == InstructionStatus::Active,
                            target.x,
                            target.z,
                        ))
                    })
                    .collect();
                viewer.set_instruction_targets(ghosts);
                viewer.set_world_time(self.world_time);
            }
        }
        if !self.status.connected && self.world.chunks_explored == 0 {
            self.pending_chunks.clear();
            self.framed_offline = false;
            // A new connection retries the atlas/models (e.g. the player
            // installed the client jar in the meantime), like the legacy
            // viewer's `clear()` did.
            if self.atlas.is_none() {
                self.atlas_failed = None;
            }
            self.block_models_failed = false;
            self.entity_textures_failed = false;
        }
        self.maybe_start_atlas_load();
        self.maybe_start_block_models_load();
        self.maybe_start_entity_textures_load();
        self.request_chunks();
    }

    fn request_chunks(&mut self) {
        let Some(viewer) = self.viewer.as_ref() else {
            return;
        };
        if !self.status.connected && self.world.chunks_explored == 0 {
            return;
        }
        let mut anchors: Vec<(i32, i32)> = Vec::new();
        if let Some(primary) = self.world.bot_pos.or(self.world.last_bot_pos) {
            anchors.push((primary.x >> 4, primary.z >> 4));
        }
        let focus = viewer.focus_chunk();
        if !anchors.iter().any(|&(x, z)| x == focus.x && z == focus.z) {
            anchors.push((focus.x, focus.z));
        }
        let mut budget = self
            .settings
            .as_ref()
            .map(|s| s.chunks_per_refresh)
            .unwrap_or(16);
        for (ax, az) in anchors {
            if budget == 0 {
                break;
            }
            let positions = self.core.world_chunks_near(ax, az, 4096);
            for pos in positions {
                if budget == 0 {
                    break;
                }
                if !viewer.is_chunk_in_window(pos.x, pos.z) {
                    continue;
                }
                if viewer.has_chunk(pos.x, pos.z) || self.pending_chunks.contains(&pos) {
                    continue;
                }
                self.pending_chunks.insert(pos);
                if self.chunk_req_tx.send(pos).is_err() {
                    self.pending_chunks.remove(&pos);
                    break;
                }
                budget -= 1;
            }
        }
    }

    fn process_chunk_results(&mut self) {
        while let Ok((pos, decoded)) = self.chunk_res_rx.try_recv() {
            self.pending_chunks.remove(&pos);
            if let Some(decoded) = decoded {
                if let Some(viewer) = self.viewer.as_mut() {
                    viewer.add_chunk(pos, decoded);
                }
            }
        }
    }

    fn maybe_start_block_models_load(&mut self) {
        if self.block_models_loaded
            || self.block_models_loading
            || self.block_models_failed
            || self.block_models_rx.is_some()
        {
            return;
        }
        if self.viewer.is_none() || self.core.mc_version().is_none() {
            return;
        }
        if !self.status.connected && self.world.chunks_explored == 0 {
            return;
        }
        let core = self.core.clone();
        let (tx, rx) = mpsc::channel();
        self.block_models_rx = Some(rx);
        self.block_models_loading = true;
        std::thread::spawn(move || {
            let result = core.get_block_models();
            let _ = tx.send(result);
        });
    }

    fn maybe_start_entity_textures_load(&mut self) {
        if self.entity_textures_loaded
            || self.entity_textures_loading
            || self.entity_textures_failed
            || self.entity_textures_rx.is_some()
        {
            return;
        }
        if self.viewer.is_none() || self.core.mc_version().is_none() {
            return;
        }
        if !self.status.connected && self.world.chunks_explored == 0 {
            return;
        }
        let core = self.core.clone();
        let (tx, rx) = mpsc::channel();
        self.entity_textures_rx = Some(rx);
        self.entity_textures_loading = true;
        std::thread::spawn(move || {
            let result = core.get_entity_textures().map(|textures| {
                let mut decoded = HashMap::new();
                for (key, url) in textures {
                    match palette::decode_data_url_png(&url) {
                        Ok(img) => {
                            decoded.insert(key, img);
                        }
                        Err(err) => eprintln!("[mobs] textura de entidade {key} inválida: {err}"),
                    }
                }
                decoded
            });
            let _ = tx.send(result);
        });
    }

    pub fn sync_textures(&mut self, ctx: &egui::Context) {
        if let Some(skin) = self.skin.clone() {
            let needs = self
                .skin_texture
                .as_ref()
                .map(|(url, _)| *url != skin.image_data_url)
                .unwrap_or(true);
            if needs {
                if let Ok(img) = palette::decode_data_url_png(&skin.image_data_url) {
                    let handle = ctx.load_texture(
                        "player_skin",
                        palette::color_image_from_rgba(&img),
                        egui::TextureOptions::NEAREST,
                    );
                    self.skin_texture = Some((skin.image_data_url.clone(), handle));
                    self.skin_decoded = Some((skin.image_data_url.clone(), img));
                }
            }
            if let Some((url, img)) = self.skin_decoded.as_ref() {
                if url == &skin.image_data_url {
                    if let Some(viewer) = self.viewer.as_mut() {
                        viewer.set_player_skin(Some(url), &skin.model, Some(img));
                    }
                }
            }
        } else {
            self.skin_decoded = None;
            if let Some(viewer) = self.viewer.as_mut() {
                viewer.set_player_skin(None, "wide", None);
            }
        }
    }

    pub fn maybe_start_atlas_load(&mut self) {
        if self.atlas.is_some() || self.atlas_loading || self.atlas_failed.is_some() || self.atlas_rx.is_some() {
            return;
        }
        if self.core.mc_version().is_none() {
            return;
        }
        if !self.status.connected && self.world.chunks_explored == 0 {
            return;
        }
        let core = self.core.clone();
        let (tx, rx) = mpsc::channel();
        self.atlas_rx = Some(rx);
        self.atlas_loading = true;
        std::thread::spawn(move || {
            let result = core.get_texture_atlas();
            let _ = tx.send(result);
        });
    }

    pub fn poll_assets(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.atlas_rx {
            match rx.try_recv() {
                Ok(Ok(atlas)) => {
                    self.atlas_rx = None;
                    self.atlas_loading = false;
                    match LoadedAtlas::load(ctx, atlas) {
                        Ok(loaded) => {
                            self.palette_blocks = palette::editable_blocks(&loaded.textures);
                            if let Some(viewer) = self.viewer.as_mut() {
                                viewer.set_atlas(&loaded);
                            }
                            self.atlas = Some(loaded);
                            self.palette_icons.clear();
                        }
                        Err(err) => {
                            eprintln!("[atlas] falha ao decodificar o atlas: {err}");
                            if let Some(viewer) = self.viewer.as_mut() {
                                viewer.set_atlas_unavailable();
                            }
                            self.atlas_failed = Some(err);
                        }
                    }
                }
                Ok(Err(err)) => {
                    self.atlas_rx = None;
                    self.atlas_loading = false;
                    eprintln!("[atlas] falha ao carregar o atlas: {err}");
                    if let Some(viewer) = self.viewer.as_mut() {
                        viewer.set_atlas_unavailable();
                    }
                    self.atlas_failed = Some(err);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.atlas_rx = None;
                    self.atlas_loading = false;
                    if let Some(viewer) = self.viewer.as_mut() {
                        viewer.set_atlas_unavailable();
                    }
                    self.atlas_failed = Some("falha desconhecida ao carregar o atlas".to_string());
                }
            }
        }
        if let Some(rx) = &self.block_models_rx {
            match rx.try_recv() {
                Ok(Ok(payload)) => {
                    self.block_models_rx = None;
                    self.block_models_loading = false;
                    if let Some(viewer) = self.viewer.as_mut() {
                        viewer.set_block_models(&payload);
                    }
                    self.block_models_loaded = true;
                }
                Ok(Err(err)) => {
                    self.block_models_rx = None;
                    self.block_models_loading = false;
                    eprintln!("[models] falha ao carregar os modelos de bloco: {err}");
                    self.block_models_failed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.block_models_rx = None;
                    self.block_models_loading = false;
                    self.block_models_failed = true;
                }
            }
        }
        if let Some(rx) = &self.entity_textures_rx {
            match rx.try_recv() {
                Ok(Ok(textures)) => {
                    self.entity_textures_rx = None;
                    self.entity_textures_loading = false;
                    if let Some(viewer) = self.viewer.as_mut() {
                        viewer.set_entity_textures(textures);
                    }
                    self.entity_textures_loaded = true;
                }
                Ok(Err(err)) => {
                    self.entity_textures_rx = None;
                    self.entity_textures_loading = false;
                    eprintln!("[mobs] falha ao carregar as texturas de entidade: {err}");
                    self.entity_textures_failed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.entity_textures_rx = None;
                    self.entity_textures_loading = false;
                    self.entity_textures_failed = true;
                }
            }
        }
        self.sync_textures(ctx);
        if let Some(until) = self.config_status_until {
            if Instant::now() >= until {
                self.config_status.clear();
                self.config_status_until = None;
            }
        }
    }

    pub fn refresh_pose(&mut self) {
        let now = Instant::now();
        self.next_pose_at = now + self.pose_interval();
        let pose = self.core.bot_pose();
        self.last_bot_pose = pose;
        let mobs = self.core.nearby_mobs();
        if let Some(viewer) = self.viewer.as_mut() {
            viewer.set_bot_pose(pose);
            viewer.set_nearby_mobs(mobs.as_ref().map(|s| s.mobs.as_slice()).unwrap_or(&[]));
        }
        if let Some(until) = self.config_status_until {
            if Instant::now() >= until {
                self.config_status.clear();
                self.config_status_until = None;
            }
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.frame_dt = now
            .duration_since(self.last_frame_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_frame_at = now;
        self.process_chunk_results();
        self.poll_assets(ctx);
        if now >= self.next_state_at {
            self.refresh_state();
        }
        if now >= self.next_pose_at {
            self.refresh_pose();
        }
        if let Some(dirty_at) = self.settings_dirty_at {
            if now.duration_since(dirty_at) >= Duration::from_millis(300) {
                self.settings_dirty_at = None;
                self.persist_settings();
            }
        }
        let wake = self
            .next_state_at
            .min(self.next_pose_at)
            .saturating_duration_since(Instant::now());
        let rendering_3d = (self.view == ViewMode::Viewer || self.view == ViewMode::Editor)
            && self.viewer.is_some()
            && (self.status.connected || self.world.chunks_explored > 0);
        if rendering_3d {
            let focused = ctx.input(|i| i.focused);
            let (fps_cap, unfocused_fps) = self
                .settings
                .as_ref()
                .map(|s| (s.fps_cap, s.unfocused_fps))
                .unwrap_or((0, 5));
            let cap = if !focused && unfocused_fps > 0 {
                unfocused_fps
            } else {
                fps_cap
            };
            if cap > 0 {
                ctx.request_repaint_after(Duration::from_secs_f32(1.0 / cap as f32));
            } else {
                ctx.request_repaint();
            }
        } else {
            ctx.request_repaint_after(wake.min(Duration::from_millis(250)));
        }
    }

    pub fn schedule_settings_save(&mut self) {
        self.settings_dirty_at = Some(Instant::now());
    }

    pub fn apply_settings(&mut self, effective: Settings) {
        let intervals_changed = self
            .settings
            .as_ref()
            .map(|old| {
                old.state_interval_ms != effective.state_interval_ms
                    || old.pose_interval_ms != effective.pose_interval_ms
            })
            .unwrap_or(true);
        self.settings = Some(effective);
        self.apply_viewer_settings();
        if intervals_changed {
            let now = Instant::now();
            self.next_state_at = now + self.state_interval();
            self.next_pose_at = now + self.pose_interval();
        }
    }

    pub fn persist_settings(&mut self) {
        let Some(payload) = self.settings.clone() else {
            return;
        };
        match self.core.settings_set(payload.clone()) {
            Ok(effective) => {
                // A newer local edit wins over the response of an old write.
                if self.settings.as_ref() == Some(&payload) {
                    self.apply_settings(effective);
                }
                self.set_config_status("preferências salvas", false);
            }
            Err(err) => {
                eprintln!("[config] salvar falhou: {err}");
                self.set_config_status(
                    "não consegui salvar as preferências — veja o log do app",
                    true,
                );
                if let Some(reloaded) = self.reload_settings_quiet() {
                    self.apply_settings(reloaded);
                }
            }
        }
    }

    pub fn set_config_status(&mut self, message: &str, error: bool) {
        self.config_status = message.to_string();
        self.config_status_error = error;
        self.config_status_until = if error {
            None
        } else {
            Some(Instant::now() + Duration::from_millis(2500))
        };
    }

    pub fn reload_settings_quiet(&mut self) -> Option<Settings> {
        let loaded = self.core.settings_get();
        Some(loaded)
    }

    pub fn reload_settings(&mut self) {
        let loaded = self.core.settings_get();
        self.apply_settings(loaded);
        self.config_status.clear();
        self.config_status_until = None;
    }

    pub fn reset_settings(&mut self) {
        match self.core.settings_reset() {
            Ok(effective) => {
                self.apply_settings(effective);
                self.set_config_status("padrões restaurados", false);
            }
            Err(err) => {
                eprintln!("[config] restaurar falhou: {err}");
                self.set_config_status(
                    "não consegui restaurar os padrões — veja o log do app",
                    true,
                );
            }
        }
    }

    /* ---------- queue ---------- */

    pub fn push_queue(
        &mut self,
        kind: InstructionKind,
        target: Option<InstructionTarget>,
        explore: Option<ExploreParams>,
    ) {
        match self.core.queue_push(kind, target, explore) {
            Ok(queue) => {
                self.queue = queue;
                self.queue_error = None;
            }
            Err(err) => {
                eprintln!("[fila] enfileirar falhou: {err}");
                self.queue_error = Some(err);
            }
        }
    }

    pub fn cancel_queue(&mut self, id: &str) {
        let queue = self.core.queue_cancel(id);
        let now = Instant::now();
        if let Some(item) = queue.iter().find(|item| item.id == id) {
            if item.status == baritone_orchestrator_core::instructions::InstructionStatus::Canceled {
                self.canceled_seen.insert(id.to_string(), now);
            }
        }
        self.queue = queue;
        // Prune old lingering-canceled bookkeeping.
        self.canceled_seen.retain(|id, seen| {
            now.duration_since(*seen) < Duration::from_millis(4000)
                && self.queue.iter().any(|item| &item.id == id)
        });
    }

    pub fn visible_queue(&mut self) -> Vec<Instruction> {
        let now = Instant::now();
        let mut visible = Vec::new();
        for item in &self.queue {
            if item.status != baritone_orchestrator_core::instructions::InstructionStatus::Canceled {
                visible.push(item.clone());
                continue;
            }
            let seen_at = *self.canceled_seen.entry(item.id.clone()).or_insert(now);
            if now.duration_since(seen_at) < Duration::from_millis(4000) {
                visible.push(item.clone());
            }
        }
        visible
    }

    pub fn explore_params(composer: &ComposerState) -> Option<ExploreParams> {
        Self::explore_params_raw(&composer.radius, composer.style)
    }

    pub fn explore_params_raw(radius: &str, style: StyleChoice) -> Option<ExploreParams> {
        match style {
            StyleChoice::Auto => None,
            style => {
                let radius = radius
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .map(|v| v.round() as u32)
                    .unwrap_or(256)
                    .clamp(16, 5000);
                Some(ExploreParams {
                    radius,
                    style: match style {
                        StyleChoice::Zigzag => ExploreStyle::Zigzag,
                        _ => ExploreStyle::Circles,
                    },
                })
            }
        }
    }

    /* ---------- "Jogar" tab ---------- */

    pub fn set_launch_status(&mut self, message: impl Into<String>, error: bool) {
        self.launch.status = message.into();
        self.launch.status_error = error;
    }

    pub fn default_instance_id(&self) -> Option<String> {
        if self.launch.instances.is_empty() {
            return None;
        }
        self.launch
            .instances
            .iter()
            .find(|inst| inst.name.to_lowercase().contains("baritone"))
            .or_else(|| self.launch.instances.first())
            .map(|inst| inst.id.clone())
    }

    pub fn refresh_launch_worlds(&mut self) {
        let Some(instance_id) = self.launch.instance_id.clone() else {
            self.launch.worlds.clear();
            return;
        };
        match self.core.minecraft_worlds(&instance_id) {
            Ok(worlds) => self.launch.worlds = worlds,
            Err(err) => {
                eprintln!("[jogar] listar mundos falhou: {err}");
                self.launch.worlds.clear();
                self.set_launch_status(err, true);
            }
        }
    }

    pub fn refresh_launch(&mut self) {
        if self.launch.loading {
            return;
        }
        self.launch.loading = true;
        let setup = self.core.minecraft_setup();
        let instances = if setup.root.is_some() {
            match self.core.minecraft_instances() {
                Ok(instances) => instances,
                Err(err) => {
                    eprintln!("[jogar] listar instâncias falhou: {err}");
                    self.set_launch_status(err, true);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let instance_valid = self
            .launch
            .instance_id
            .as_ref()
            .map(|id| instances.iter().any(|inst| &inst.id == id))
            .unwrap_or(false);
        self.launch.setup = Some(setup.clone());
        self.launch.instances = instances;
        if !instance_valid {
            self.launch.instance_id = self.default_instance_id();
        }
        self.launch.loaded = true;
        self.refresh_launch_worlds();
        if setup.problem.is_some() {
            self.set_launch_status("Jogar indisponível", false);
        } else if !self.launch.status_error {
            self.launch.status.clear();
        }
        self.launch.loading = false;
    }

    pub fn launch_ready(&self) -> bool {
        self.launch.setup.as_ref().and_then(|s| s.root.as_ref()).is_some()
            && self.launch.instance_id.is_some()
    }

    pub fn launch_game(&mut self, world_id: Option<String>) {
        let Some(instance_id) = self.launch.instance_id.clone() else {
            return;
        };
        self.set_launch_status("abrindo o Minecraft…", false);
        match self.core.minecraft_launch(&instance_id, world_id.as_deref()) {
            Ok(outcome) => {
                let world = outcome
                    .world
                    .map(|w| format!(" no mundo \"{w}\""))
                    .unwrap_or_default();
                self.set_launch_status(
                    format!(
                        "Minecraft aberto (pid {}){} — o addon conecta sozinho.",
                        outcome.pid, world
                    ),
                    false,
                );
                self.game_status = GameStatus {
                    running: true,
                    pid: Some(outcome.pid),
                    exit_code: None,
                };
                self.refresh_state();
            }
            Err(err) => {
                eprintln!("[jogar] abrir falhou: {err}");
                self.set_launch_status(err, true);
            }
        }
    }

    pub fn preview_launch(&mut self) {
        let Some(instance_id) = self.launch.instance_id.clone() else {
            return;
        };
        match self.core.minecraft_launch_preview(&instance_id, None) {
            Ok(preview) => self.launch.preview = Some(preview),
            Err(err) => {
                eprintln!("[jogar] prévia falhou: {err}");
                self.set_launch_status(err, true);
            }
        }
    }

    pub fn format_world_date(&self, ms: u64) -> String {
        use chrono::TimeZone;
        if ms == 0 {
            return "data desconhecida".to_string();
        }
        let secs = (ms / 1000) as i64;
        let nanos = ((ms % 1000) * 1_000_000) as u32;
        match chrono::Local.timestamp_opt(secs, nanos) {
            chrono::LocalResult::Single(dt) => dt.format("%d/%m/%Y %H:%M").to_string(),
            _ => "data desconhecida".to_string(),
        }
    }

    pub fn draw_frame(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
        crate::views::draw(self, ctx);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.draw_frame(ctx, frame);
    }
}
