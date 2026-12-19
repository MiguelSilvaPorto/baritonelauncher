//! Native wgpu 3D viewer renderer: offscreen color/depth target displayed as
//! an egui image, chunk meshes from real voxels, sky/day-night gradient, fog,
//! instruction target markers, click-to-target picking and orbit/fly camera.
//! Stage 2 of the pure-Rust port (player/mob models and editor tools follow).

use crate::app::EditMode;
use crate::block_models::{self, DecodedBlockModels};
use crate::mesher::{
    self, BuiltChunk, ChunkData, MeshVertex, WorldView, BUCKET_LAVA_FLOW, BUCKET_LAVA_STILL,
    BUCKET_OPAQUE, BUCKET_WATER_FLOW, BUCKET_WATER_STILL, BUCKET_COUNT,
};
use crate::models::{
    self, AnimState, ModelId, WalkCycle, COLOR_PLACEHOLDER,
};
use crate::palette::LoadedAtlas;
use baritone_orchestrator_core::addon_socket::BotPose;
use baritone_orchestrator_core::mobs::{MobCategory, NearbyMob};
use baritone_orchestrator_core::schematic::BlockEdit;
use baritone_orchestrator_core::texture_atlas::UvRect;
use baritone_orchestrator_core::world_cache::{
    BlockPos, ChunkPos, DecodedVoxels, PaletteEntry, VOXEL_FLAG_FLUID, VOXEL_FLAG_RENDER,
};
use bytemuck::{Pod, Zeroable};
use eframe::egui;
use egui_wgpu::RenderState;
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const FLUID_FRAME_MS: f32 = 120.0;
const CHUNK_UNLOAD_MARGIN: i32 = 12;
const CHUNK_KEEP_RADIUS_MIN: i32 = 10;
const CHUNK_KEEP_RADIUS_MAX: i32 = 26;
const CHUNK_SWEEP_SECS: f32 = 0.7;
const TICKS_PER_SECOND: f32 = 20.0;
const TICKS_PER_DAY: f32 = 24000.0;
const DEFAULT_DAY_TIME: f32 = 6000.0;
const FOG_NEAR_RATIO: f32 = 60.0 / 260.0;
const SKY_LIGHT_NIGHT_FLOOR: f32 = 0.12;
const MOVE_BASE_SPEED: f32 = 24.0;
const MOVE_REF_DISTANCE: f32 = 40.0;
const MOVE_MAX_SPEED: f32 = 500.0;
const BOT_CAMERA_HEIGHT: f32 = 1.0;

const CLOUD_CELL_SIZE: f32 = 12.0;
const CLOUD_THICKNESS: f32 = 4.0;
const CLOUD_HEIGHT: f32 = 192.33;
const CLOUD_ALPHA: f32 = 0.8;
const CLOUD_FADE_ABOVE: f32 = 8.0;
const CLOUD_ALPHA_CUTOFF: u8 = 10;
const CLOUD_DRIFT_PER_SECOND: f32 = 0.6;
const CLOUD_Z_OFFSET: f32 = 3.96;
const CLOUD_TEXTURE_PX: u32 = 256;
const CLOUD_SHADE_TOP: f32 = 1.0;
const CLOUD_SHADE_BOTTOM: f32 = 0.7;
const CLOUD_SHADE_NORTH_SOUTH: f32 = 0.8;
const CLOUD_SHADE_EAST_WEST: f32 = 0.9;
const CLOUD_PERIOD_BLOCKS: f32 = CLOUD_CELL_SIZE * CLOUD_TEXTURE_PX as f32;
const CLOUD_NIGHT_COLOR: [f32; 3] = [0.1, 0.1, 0.15];
const CLOUD_DAY_COLOR: [f32; 3] = [1.0, 1.0, 1.0];

const MOB_FOLLOW_RATE: f32 = 10.0;
const MOB_TELEPORT_DISTANCE: f32 = 16.0;
const MOB_LABEL_GAP: f32 = 0.4;

const COLOR_TEAL: u32 = 0x5eead4;
const COLOR_AMBER: u32 = 0xf2b155;

const SKY_DAY_ZENITH: u32 = 0x2f6ba8;
const SKY_DAY_MID: u32 = 0x6f9cc9;
const SKY_DAY_HORIZON: u32 = 0xc2d6e8;
const SKY_NIGHT_ZENITH: u32 = 0x050a18;
const SKY_NIGHT_MID: u32 = 0x0a1226;
const SKY_NIGHT_HORIZON: u32 = 0x141d30;
const SKY_TWILIGHT: u32 = 0xe8955a;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color: [f32; 4],
    fog_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyUniform {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    zenith: [f32; 4],
    mid: [f32; 4],
    horizon: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlayVertex {
    position: [f32; 3],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CloudVertex {
    position: [f32; 3],
    color: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CloudUniform {
    view_proj: [[f32; 4]; 4],
    offset: [f32; 4],
    color: [f32; 4],
}

struct CloudBuffers {
    vertex_buffer: wgpu::Buffer,
    vertex_count: u32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum BatchKey {
    Player,
    Entity { texture: String },
}

struct GpuModelBuffers {
    vertex_buffer: wgpu::Buffer,
    capacity: usize,
    vertex_count: u32,
}

struct PlayerRuntime {
    slim: bool,
    walk: WalkCycle,
    displayed_yaw: f32,
}

impl Default for PlayerRuntime {
    fn default() -> Self {
        Self {
            slim: false,
            walk: WalkCycle::new(),
            displayed_yaw: 0.0,
        }
    }
}

struct MobMarker {
    kind: String,
    name: String,
    category: MobCategory,
    health: f32,
    max_health: f32,
    distance: f32,
    height: f32,
    yaw: f32,
    head_yaw: f32,
    pitch: f32,
    is_baby: bool,
    tint: Option<u32>,
    target: Vec3,
    position: Vec3,
    walk: WalkCycle,
    displayed_yaw: f32,
}

#[derive(Clone)]
pub struct MobLabel {
    pub name: String,
    pub category: MobCategory,
    pub meta: String,
    pub ndc: Vec2,
}

pub struct Viewer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui_renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,

    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    sky_buffer: wgpu::Buffer,
    sky_bind_group: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,

    sky_pipeline: wgpu::RenderPipeline,
    opaque_pipeline: wgpu::RenderPipeline,
    fluid_pipeline: wgpu::RenderPipeline,
    water_pipeline: wgpu::RenderPipeline,
    overlay_line_pipeline: wgpu::RenderPipeline,
    overlay_tri_pipeline: wgpu::RenderPipeline,
    overlay_line_always_pipeline: wgpu::RenderPipeline,
    mob_model_pipeline: wgpu::RenderPipeline,
    player_model_pipeline: wgpu::RenderPipeline,
    cloud_pipeline: wgpu::RenderPipeline,

    offscreen: Option<Offscreen>,
    white_texture: TextureGpu,
    atlas_gpu: Option<TextureGpu>,
    atlas_textures: Option<HashMap<String, UvRect>>,
    fluid_frames: HashMap<u8, Vec<TextureGpu>>,
    atlas_unavailable: bool,
    player_skin_texture: Option<TextureGpu>,
    player_skin_key: Option<String>,
    entity_textures: HashMap<String, TextureGpu>,
    cloud_uniform_buffer: wgpu::Buffer,
    cloud_bind_group: wgpu::BindGroup,
    cloud_buffers: Option<CloudBuffers>,
    cloud_start: Option<Instant>,
    model_gpu: HashMap<BatchKey, GpuModelBuffers>,
    mob_markers: HashMap<i32, MobMarker>,
    player: PlayerRuntime,
    bot_yaw: f32,
    bot_pitch: f32,

    block_models: Option<DecodedBlockModels>,

    chunks: HashMap<ChunkPos, ChunkData>,
    chunk_meshes: HashMap<ChunkPos, ChunkMeshes>,
    mesh_queue: VecDeque<ChunkPos>,
    queued_chunks: HashSet<ChunkPos>,

    camera: OrbitCamera,
    aspect: f32,
    fog_far: f32,
    mesh_budget_ms: f32,
    max_pixel_ratio: f32,
    fps_cap: u32,
    unfocused_fps: u32,
    keep_radius_chunks: i32,

    world_time: Option<f32>,
    world_time_live: bool,
    daylight_factor: f32,
    baked_sky_factor: f32,
    sky_zenith: [f32; 4],
    sky_mid: [f32; 4],
    sky_horizon: [f32; 4],

    last_frame_at: Option<Instant>,
    animation_frame: usize,
    last_animation_at: Option<Instant>,
    last_sweep_at: Option<Instant>,

    bot_pos: Option<Vec3>,
    target_bot_pos: Option<Vec3>,
    follow_speed: f32,
    last_pose_at: Option<Instant>,
    instruction_targets: Vec<(String, bool, i32, i32)>,
    target_block: Option<BlockPos>,

    overlay_lines: Vec<OverlayVertex>,
    overlay_triangles: Vec<OverlayVertex>,
    overlay_line_buf: Option<OverlayBuffer>,
    overlay_tri_buf: Option<OverlayBuffer>,
    overlay_always_lines: Vec<OverlayVertex>,
    overlay_always_line_buf: Option<OverlayBuffer>,

    // Schematic editor state.
    edit_mode: Option<EditMode>,
    place_block: Option<String>,
    edits: BTreeMap<(i32, i32, i32), Option<String>>,
    selection_a: Option<BlockPos>,
    selection_b: Option<BlockPos>,
    selection_drag: Option<BlockPos>,
    hovered: Option<mesher::PickedBlock>,
    ghost_lines: Vec<OverlayVertex>,
    ghost_triangles: Vec<OverlayVertex>,
    ghost_line_buf: Option<OverlayBuffer>,
    ghost_tri_buf: Option<OverlayBuffer>,
    ghosts_dirty: bool,
}

/// Result of an editor click so the UI can show notices/update status.
pub enum EditorClickResult {
    Changed,
    Ignored,
    Notice(String),
}

struct Offscreen {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    width: u32,
    height: u32,
    egui_id: egui::TextureId,
}

struct TextureGpu {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
}

struct ChunkMeshes {
    buckets: [Option<GpuMesh>; BUCKET_COUNT],
}

struct OverlayBuffer {
    buffer: wgpu::Buffer,
    capacity: usize,
    vertices: u32,
}

struct OrbitCamera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        // Same initial framing as the legacy viewer: camera at (40,45,40)
        // looking at the orbit target on the ground plane.
        let offset = Vec3::new(40.0, 45.0, 40.0);
        let distance = offset.length();
        let pitch = (offset.y / distance).asin();
        let yaw = offset.x.atan2(offset.z);
        Self {
            target: Vec3::ZERO,
            yaw,
            pitch,
            distance,
        }
    }
}

impl OrbitCamera {
    fn position(&self) -> Vec3 {
        let horizontal = self.pitch.cos() * self.distance;
        self.target
            + Vec3::new(
                horizontal * self.yaw.sin(),
                self.pitch.sin() * self.distance,
                horizontal * self.yaw.cos(),
            )
    }

    fn reset_framing(&mut self, target: Vec3) {
        let default = OrbitCamera::default();
        self.target = target;
        self.yaw = default.yaw;
        self.pitch = default.pitch;
        self.distance = default.distance;
    }

    fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(0.02, 1.53);
    }

    fn pan(&mut self, dx: f32, dy: f32) {
        let forward = (self.target - self.position()).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let scale = self.distance * 0.0016;
        self.target += -right * dx * scale + up * dy * scale;
    }

    fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.0025).exp()).clamp(1.5, 2000.0);
    }

    fn view_proj(&self, aspect: f32) -> Mat4 {
        let proj = Mat4::perspective_rh(55f32.to_radians(), aspect.max(0.01), 0.1, 5000.0);
        let view = Mat4::look_at_rh(self.position(), self.target, Vec3::Y);
        proj * view
    }
}

fn srgb_channel_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_color(hex: u32) -> [f32; 3] {
    [
        srgb_channel_to_linear(((hex >> 16) & 0xff) as u8),
        srgb_channel_to_linear(((hex >> 8) & 0xff) as u8),
        srgb_channel_to_linear((hex & 0xff) as u8),
    ]
}

fn linear_rgba(hex: u32, alpha: f32) -> [f32; 4] {
    let [r, g, b] = linear_color(hex);
    [r, g, b, alpha]
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Viewer {
    pub fn new(render_state: &RenderState) -> Self {
        let device = render_state.device.clone();
        let queue = render_state.queue.clone();
        let egui_renderer = render_state.renderer.clone();

        let world_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("world_shader"),
            source: wgpu::ShaderSource::Wgsl(WORLD_SHADER.into()),
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky_shader"),
            source: wgpu::ShaderSource::Wgsl(SKY_SHADER.into()),
        });
        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(OVERLAY_SHADER.into()),
        });
        let model_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("model_shader"),
            source: wgpu::ShaderSource::Wgsl(MODEL_SHADER.into()),
        });
        let cloud_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cloud_shader"),
            source: wgpu::ShaderSource::Wgsl(CLOUD_SHADER.into()),
        });

        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let world_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("world_pipeline_layout"),
                bind_group_layouts: &[&camera_layout, &texture_layout],
                push_constant_ranges: &[],
            });
        let sky_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sky_pipeline_layout"),
            bind_group_layouts: &[&sky_layout],
            push_constant_ranges: &[],
        });
        let overlay_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("overlay_pipeline_layout"),
                bind_group_layouts: &[&camera_layout],
                push_constant_ranges: &[],
            });
        let cloud_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let cloud_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud_pipeline_layout"),
            bind_group_layouts: &[&cloud_layout],
            push_constant_ranges: &[],
        });

        let mesh_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 12,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 20,
                shader_location: 2,
            },
        ];
        let mesh_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &mesh_attrs,
        };
        let overlay_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 12,
                shader_location: 1,
            },
        ];
        let overlay_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<OverlayVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &overlay_attrs,
        };
        let cloud_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
        ];
        let cloud_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CloudVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &cloud_attrs,
        };

        let depth_state = |write: bool, compare: wgpu::CompareFunction| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: write,
            depth_compare: compare,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        };

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky_pipeline"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state(false, wgpu::CompareFunction::Always)),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let opaque_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("opaque_pipeline"),
            layout: Some(&world_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &world_shader,
                entry_point: Some("vs"),
                buffers: &[mesh_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &world_shader,
                entry_point: Some("fs_opaque"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(depth_state(true, wgpu::CompareFunction::Less)),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let fluid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluid_pipeline"),
            layout: Some(&world_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &world_shader,
                entry_point: Some("vs"),
                buffers: &[mesh_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &world_shader,
                entry_point: Some("fs_opaque"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state(true, wgpu::CompareFunction::Less)),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let water_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water_pipeline"),
            layout: Some(&world_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &world_shader,
                entry_point: Some("vs"),
                buffers: &[mesh_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &world_shader,
                entry_point: Some("fs_water"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state(false, wgpu::CompareFunction::Less)),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let make_model_pipeline = |label: &str, entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&world_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &model_shader,
                    entry_point: Some("vs"),
                    buffers: &[mesh_layout.clone()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &model_shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: OFFSCREEN_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(depth_state(true, wgpu::CompareFunction::Less)),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let mob_model_pipeline = make_model_pipeline("mob_model_pipeline", "fs_model");
        let player_model_pipeline =
            make_model_pipeline("player_model_pipeline", "fs_model_nofog");

        let cloud_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cloud_pipeline"),
            layout: Some(&cloud_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &cloud_shader,
                entry_point: Some("vs"),
                buffers: &[cloud_vertex_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &cloud_shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state(false, wgpu::CompareFunction::Less)),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let make_overlay_pipeline =
            |label: &str, topology: wgpu::PrimitiveTopology, compare: wgpu::CompareFunction| -> wgpu::RenderPipeline {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&overlay_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &overlay_shader,
                        entry_point: Some("vs"),
                        buffers: &[overlay_layout.clone()],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &overlay_shader,
                        entry_point: Some("fs"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: OFFSCREEN_FORMAT,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology,
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(depth_state(false, compare)),
                    multisample: wgpu::MultisampleState::default(),
                    multiview: None,
                    cache: None,
                })
            };
        let overlay_line_pipeline = make_overlay_pipeline(
            "overlay_line_pipeline",
            wgpu::PrimitiveTopology::LineList,
            wgpu::CompareFunction::LessEqual,
        );
        let overlay_tri_pipeline = make_overlay_pipeline(
            "overlay_tri_pipeline",
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::CompareFunction::LessEqual,
        );
        let overlay_line_always_pipeline = make_overlay_pipeline(
            "overlay_line_always_pipeline",
            wgpu::PrimitiveTopology::LineList,
            wgpu::CompareFunction::Always,
        );

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera_uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera_bind_group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let sky_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sky_uniform"),
            size: std::mem::size_of::<SkyUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky_bind_group"),
            layout: &sky_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: sky_buffer.as_entire_binding(),
            }],
        });
        let cloud_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloud_uniform"),
            size: std::mem::size_of::<CloudUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cloud_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud_bind_group"),
            layout: &cloud_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: cloud_uniform_buffer.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white_texture = upload_texture(
            &device,
            &queue,
            &texture_layout,
            &sampler,
            "white_fallback",
            &[(1, 1, vec![255, 255, 255, 255])],
        );

        let default_day = linear_color(SKY_DAY_HORIZON);
        Self {
            device,
            queue,
            egui_renderer,
            camera_buffer,
            camera_bind_group,
            sky_buffer,
            sky_bind_group,
            texture_layout,
            sampler,
            sky_pipeline,
            opaque_pipeline,
            fluid_pipeline,
            water_pipeline,
            overlay_line_pipeline,
            overlay_tri_pipeline,
            overlay_line_always_pipeline,
            mob_model_pipeline,
            player_model_pipeline,
            cloud_pipeline,
            offscreen: None,
            white_texture,
            atlas_gpu: None,
            atlas_textures: None,
            fluid_frames: HashMap::new(),
            atlas_unavailable: false,
            player_skin_texture: None,
            player_skin_key: None,
            entity_textures: HashMap::new(),
            cloud_uniform_buffer,
            cloud_bind_group,
            cloud_buffers: None,
            cloud_start: None,
            model_gpu: HashMap::new(),
            mob_markers: HashMap::new(),
            player: PlayerRuntime::default(),
            bot_yaw: 0.0,
            bot_pitch: 0.0,
            block_models: None,
            chunks: HashMap::new(),
            chunk_meshes: HashMap::new(),
            mesh_queue: VecDeque::new(),
            queued_chunks: HashSet::new(),
            camera: OrbitCamera::default(),
            aspect: 1.0,
            fog_far: 260.0,
            mesh_budget_ms: 8.0,
            max_pixel_ratio: 2.0,
            fps_cap: 0,
            unfocused_fps: 5,
            keep_radius_chunks: 19,
            world_time: None,
            world_time_live: false,
            daylight_factor: 1.0,
            baked_sky_factor: 1.0,
            sky_zenith: [linear_color(SKY_DAY_ZENITH)[0], linear_color(SKY_DAY_ZENITH)[1], linear_color(SKY_DAY_ZENITH)[2], 1.0],
            sky_mid: [linear_color(SKY_DAY_MID)[0], linear_color(SKY_DAY_MID)[1], linear_color(SKY_DAY_MID)[2], 1.0],
            sky_horizon: [default_day[0], default_day[1], default_day[2], 1.0],
            last_frame_at: None,
            animation_frame: 0,
            last_animation_at: None,
            last_sweep_at: None,
            bot_pos: None,
            target_bot_pos: None,
            follow_speed: 0.0,
            last_pose_at: None,
            instruction_targets: Vec::new(),
            target_block: None,
            overlay_lines: Vec::new(),
            overlay_triangles: Vec::new(),
            overlay_line_buf: None,
            overlay_tri_buf: None,
            overlay_always_lines: Vec::new(),
            overlay_always_line_buf: None,
            edit_mode: None,
            place_block: None,
            edits: BTreeMap::new(),
            selection_a: None,
            selection_b: None,
            selection_drag: None,
            hovered: None,
            ghost_lines: Vec::new(),
            ghost_triangles: Vec::new(),
            ghost_line_buf: None,
            ghost_tri_buf: None,
            ghosts_dirty: false,
        }
    }

    /* ---------- configuration / state injection ---------- */

    pub fn apply_settings(
        &mut self,
        fog_far: f32,
        mesh_budget_ms: f32,
        max_pixel_ratio: f32,
        fps_cap: u32,
        unfocused_fps: u32,
    ) {
        self.fog_far = fog_far;
        self.mesh_budget_ms = mesh_budget_ms;
        self.max_pixel_ratio = max_pixel_ratio;
        self.fps_cap = fps_cap;
        self.unfocused_fps = unfocused_fps;
        self.update_keep_radius();
    }

    fn update_keep_radius(&mut self) {
        let blocks = self.fog_far.clamp(0.0, (CHUNK_KEEP_RADIUS_MAX * 16) as f32);
        let radius = ((blocks / 16.0).ceil() as i32 + 2)
            .clamp(CHUNK_KEEP_RADIUS_MIN, CHUNK_KEEP_RADIUS_MAX);
        self.keep_radius_chunks = radius;
    }

    pub fn set_world_time(&mut self, day_time: Option<u32>) {
        match day_time {
            None => {
                self.world_time_live = false;
            }
            Some(time) => {
                self.world_time = Some((time % 24_000) as f32);
                self.world_time_live = true;
            }
        }
    }

    pub fn set_atlas(&mut self, atlas: &LoadedAtlas) {
        let (width, height, mips) = atlas.rgba_to_mips();
        let atlas_gpu = upload_texture(
            &self.device,
            &self.queue,
            &self.texture_layout,
            &self.sampler,
            "block_atlas",
            &mips,
        );
        let _ = (width, height);
        self.atlas_gpu = Some(atlas_gpu);
        self.atlas_textures = Some(atlas.textures.clone());
        self.atlas_unavailable = false;
        self.build_fluid_frames(atlas);
        self.build_clouds(atlas);
        self.rebuild_all_meshes();
    }

    pub fn set_atlas_unavailable(&mut self) {
        if self.atlas_gpu.is_some() || self.atlas_unavailable {
            return;
        }
        self.atlas_unavailable = true;
        self.atlas_textures = None;
        self.rebuild_all_meshes();
    }

    pub fn set_block_models(&mut self, payload: &[u8]) {
        match block_models::decode_payload(payload) {
            Ok(models) => {
                self.block_models = Some(models);
                self.rebuild_all_meshes();
            }
            Err(err) => {
                eprintln!("[viewer] modelos de bloco inválidos: {err}");
                self.block_models = None;
            }
        }
    }

    /// Real player skin (the addon sends the PNG the client already has).
    /// Re-uploads only when the image data URL changes; `None`/`None` drops
    /// the texture and falls back to the neutral placeholder gray.
    pub fn set_player_skin(
        &mut self,
        key: Option<&str>,
        model: &str,
        image: Option<&image::RgbaImage>,
    ) {
        self.player.slim = model == "slim";
        match (key, image) {
            (Some(key), Some(img)) => {
                if self.player_skin_key.as_deref() == Some(key) {
                    return;
                }
                let (width, height) = (img.width(), img.height());
                let mips = generate_mips(img.as_raw(), width, height);
                let texture = upload_texture(
                    &self.device,
                    &self.queue,
                    &self.texture_layout,
                    &self.sampler,
                    "player_skin",
                    &mips,
                );
                self.player_skin_texture = Some(texture);
                self.player_skin_key = Some(key.to_string());
            }
            _ => {
                if self.player_skin_texture.is_some() || self.player_skin_key.is_some() {
                    self.player_skin_texture = None;
                    self.player_skin_key = None;
                }
            }
        }
    }

    /// Entity textures extracted from the local client jar (keys like
    /// `entity/cow/cow_temperate.png`). Mob models only draw when both their
    /// geometry and texture exist; otherwise the projected label remains.
    pub fn set_entity_textures(&mut self, textures: HashMap<String, image::RgbaImage>) {
        let mut uploaded = HashMap::new();
        for (key, img) in textures {
            let (width, height) = (img.width(), img.height());
            let mips = generate_mips(img.as_raw(), width, height);
            let label = format!("entity_{key}");
            let texture = upload_texture(
                &self.device,
                &self.queue,
                &self.texture_layout,
                &self.sampler,
                &label,
                &mips,
            );
            uploaded.insert(key, texture);
        }
        self.entity_textures = uploaded;
    }

    /// Current state of the live mobs around the bot (`entities` snapshot).
    /// The list is the whole state, not a delta: mobs missing from it lose
    /// their marker/model here.
    pub fn set_nearby_mobs(&mut self, mobs: &[NearbyMob]) {
        let mut seen = HashSet::with_capacity(mobs.len());
        for mob in mobs {
            seen.insert(mob.id);
            let target = Vec3::new(mob.x as f32, mob.y as f32, mob.z as f32);
            if let Some(marker) = self.mob_markers.get_mut(&mob.id) {
                marker.kind = mob.kind.clone();
                marker.name = mob.name.clone();
                marker.category = mob.category;
                marker.health = mob.health;
                marker.max_health = mob.max_health;
                marker.distance = mob.distance;
                marker.height = mob.height;
                marker.yaw = mob.yaw;
                marker.head_yaw = mob.head_yaw;
                marker.pitch = mob.pitch;
                marker.is_baby = mob.is_baby;
                marker.tint = mob.tint;
                marker.target = target;
            } else {
                self.mob_markers.insert(
                    mob.id,
                    MobMarker {
                        kind: mob.kind.clone(),
                        name: mob.name.clone(),
                        category: mob.category,
                        health: mob.health,
                        max_health: mob.max_health,
                        distance: mob.distance,
                        height: mob.height,
                        yaw: mob.yaw,
                        head_yaw: mob.head_yaw,
                        pitch: mob.pitch,
                        is_baby: mob.is_baby,
                        tint: mob.tint,
                        target,
                        position: target,
                        walk: WalkCycle::new(),
                        displayed_yaw: mob.yaw,
                    },
                );
            }
        }
        self.mob_markers.retain(|id, _| seen.contains(id));
    }

    /// Projected labels for the mobs currently in the viewer state (name,
    /// distance/health and projected anchor above the hitbox). Drawn by the
    /// egui frontend; mobs behind the camera are omitted.
    pub fn mob_labels(&self) -> Vec<MobLabel> {
        let mut labels = Vec::new();
        for marker in self.mob_markers.values() {
            let anchor = marker.position + Vec3::Y * (marker.height + MOB_LABEL_GAP);
            if let Some(ndc) = self.project_ndc(anchor) {
                labels.push(MobLabel {
                    name: marker.name.clone(),
                    category: marker.category,
                    meta: format!(
                        "{} m · {}/{}",
                        marker.distance.round() as i32,
                        marker.health.round() as i32,
                        marker.max_health.round() as i32
                    ),
                    ndc,
                });
            }
        }
        labels
    }

    pub fn set_bot_pose(&mut self, pose: Option<BotPose>) {
        match pose {
            None => {
                self.bot_pos = None;
                self.target_bot_pos = None;
                self.follow_speed = 0.0;
                self.last_pose_at = None;
                self.player.walk.reset();
            }
            Some(pose) => {
                self.bot_yaw = pose.yaw;
                self.bot_pitch = pose.pitch;
                let new = Vec3::new(pose.x as f32, pose.y as f32, pose.z as f32);
                let now = Instant::now();
                match self.target_bot_pos {
                    None => {
                        // First known pose: frame right on it, no delta.
                        self.bot_pos = Some(new);
                        self.camera
                            .reset_framing(new + Vec3::Y * BOT_CAMERA_HEIGHT);
                        self.follow_speed = 0.0;
                        self.player.walk.reset();
                    }
                    Some(_) => {
                        let current = self.bot_pos.unwrap_or(new);
                        let distance = (new - current).length();
                        if distance > 8.0 {
                            // Teleport (reconnect, /tp): snap the model and
                            // camera by the whole delta.
                            let delta = new - current;
                            self.bot_pos = Some(new);
                            self.camera.target += delta;
                            self.follow_speed = 0.0;
                            self.player.walk.reset();
                        } else {
                            // Constant speed over the real interval between
                            // poses; the frame loop moves model + camera.
                            let interval = self
                                .last_pose_at
                                .map(|last| now.duration_since(last).as_secs_f32().max(0.05))
                                .unwrap_or(0.25);
                            self.follow_speed = (distance / interval).min(40.0);
                        }
                    }
                }
                self.target_bot_pos = Some(new);
                self.last_pose_at = Some(now);
            }
        }
    }

    pub fn bot_pos(&self) -> Option<Vec3> {
        self.bot_pos
    }

    pub fn frame_on(&mut self, pos: BlockPos) {
        if self.bot_pos.is_some() {
            return;
        }
        self.camera.reset_framing(Vec3::new(pos.x as f32, pos.y as f32 + BOT_CAMERA_HEIGHT, pos.z as f32));
    }

    pub fn focus_bot(&mut self) {
        if let Some(pos) = self.bot_pos {
            self.camera.target = pos + Vec3::Y * BOT_CAMERA_HEIGHT;
        }
    }

    pub fn set_instruction_targets(&mut self, items: Vec<(String, bool, i32, i32)>) {
        self.instruction_targets = items;
    }

    pub fn set_target_block(&mut self, pos: Option<BlockPos>) {
        self.target_block = pos;
    }

    pub fn target_block(&self) -> Option<BlockPos> {
        self.target_block
    }

    /* ---------- schematic editor ---------- */

    pub fn edit_mode(&self) -> Option<EditMode> {
        self.edit_mode
    }

    pub fn set_edit_mode(&mut self, mode: Option<EditMode>) {
        self.edit_mode = mode;
        if mode.is_none() {
            self.hovered = None;
            self.selection_drag = None;
        }
    }

    pub fn set_place_block(&mut self, block: Option<String>) {
        self.place_block = block;
    }

    pub fn place_block(&self) -> Option<&str> {
        self.place_block.as_deref()
    }

    pub fn edit_stats(&self) -> (usize, usize, usize) {
        let mut breaks = 0usize;
        for block in self.edits.values() {
            if block.is_none() {
                breaks += 1;
            }
        }
        let total = self.edits.len();
        (total, breaks, total - breaks)
    }

    pub fn edits(&self) -> Vec<BlockEdit> {
        self.edits
            .iter()
            .map(|(&(x, y, z), block)| BlockEdit {
                x,
                y,
                z,
                block: block.clone(),
            })
            .collect()
    }

    pub fn clear_edits(&mut self) {
        if self.edits.is_empty() {
            return;
        }
        self.edits.clear();
        self.ghosts_dirty = true;
    }

    pub fn clear_selection(&mut self) {
        if self.selection_a.is_none() && self.selection_b.is_none() {
            return;
        }
        self.selection_a = None;
        self.selection_b = None;
        self.selection_drag = None;
    }

    fn normalized_region(a: BlockPos, b: BlockPos) -> (BlockPos, BlockPos) {
        (
            BlockPos {
                x: a.x.min(b.x),
                y: a.y.min(b.y),
                z: a.z.min(b.z),
            },
            BlockPos {
                x: a.x.max(b.x),
                y: a.y.max(b.y),
                z: a.z.max(b.z),
            },
        )
    }

    pub fn selection(&self) -> Option<(BlockPos, BlockPos)> {
        let a = self.selection_a?;
        let b = self.selection_b?;
        Some(Self::normalized_region(a, b))
    }

    pub fn pending_corner(&self) -> Option<BlockPos> {
        match (self.selection_a, self.selection_b) {
            (Some(a), None) => Some(a),
            _ => None,
        }
    }

    pub fn hover_at(&mut self, ndc: Option<Vec2>) {
        if self.edit_mode.is_none() {
            self.hovered = None;
            return;
        }
        self.hovered = ndc.and_then(|ndc| self.pick_block_ndc(ndc));
    }

    pub fn selection_drag_start(&mut self, ndc: Vec2) -> bool {
        if self.edit_mode != Some(EditMode::Select) {
            self.selection_drag = None;
            return false;
        }
        let anchor = self
            .pending_corner()
            .or_else(|| self.pick_block_ndc(ndc).map(|hit| hit.pos));
        self.selection_drag = anchor;
        if let Some(anchor) = anchor {
            self.selection_a = Some(anchor);
            self.selection_b = None;
            true
        } else {
            false
        }
    }

    pub fn selection_drag_update(&mut self, ndc: Vec2) -> bool {
        let Some(anchor) = self.selection_drag else {
            return false;
        };
        let Some(hit) = self.pick_block_ndc(ndc) else {
            return false;
        };
        self.selection_a = Some(anchor);
        self.selection_b = Some(hit.pos);
        true
    }

    pub fn selection_drag_end(&mut self) {
        self.selection_drag = None;
    }

    fn editor_entry(&self, x: i32, y: i32, z: i32) -> Option<&PaletteEntry> {
        mesher::entry_at_chunks(&self.chunks, x, y, z)
    }

    fn set_edit(&mut self, x: i32, y: i32, z: i32, block: Option<String>) -> bool {
        if self.editor_entry(x, y, z).is_none() {
            return false;
        }
        self.edits.insert((x, y, z), block);
        self.ghosts_dirty = true;
        true
    }

    fn apply_to_region(
        &mut self,
        min: BlockPos,
        max: BlockPos,
        block: Option<String>,
    ) -> Result<(), String> {
        let volume = (max.x - min.x + 1) as i64
            * (max.y - min.y + 1) as i64
            * (max.z - min.z + 1) as i64;
        if volume > 50_000 {
            return Err(format!(
                "Seleção grande demais ({volume} blocos; o teto é 50000)."
            ));
        }
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                for x in min.x..=max.x {
                    if block.is_none() {
                        let Some(entry) = self.editor_entry(x, y, z) else {
                            continue;
                        };
                        if (entry.flags & VOXEL_FLAG_RENDER) == 0
                            || (entry.flags & VOXEL_FLAG_FLUID) != 0
                        {
                            continue;
                        }
                    }
                    self.set_edit(x, y, z, block.clone());
                }
            }
        }
        Ok(())
    }

    pub fn editor_click(&mut self, ndc: Vec2) -> EditorClickResult {
        let Some(mode) = self.edit_mode else {
            return EditorClickResult::Ignored;
        };
        let Some(hit) = self.pick_block_ndc(ndc) else {
            return EditorClickResult::Ignored;
        };
        if mode == EditMode::Select {
            if self.selection_a.is_none() || self.selection_b.is_some() {
                self.selection_a = Some(hit.pos);
                self.selection_b = None;
            } else {
                self.selection_b = Some(hit.pos);
            }
            return EditorClickResult::Changed;
        }

        let breaking = mode == EditMode::Break;
        let block = if breaking {
            None
        } else {
            match self.place_block.clone() {
                Some(block) => Some(block),
                None => {
                    return EditorClickResult::Notice(
                        "Escolha um bloco na paleta antes de colocar.".to_string(),
                    )
                }
            }
        };

        if let Some((min, max)) = self.selection() {
            return match self.apply_to_region(min, max, block) {
                Ok(()) => EditorClickResult::Changed,
                Err(notice) => EditorClickResult::Notice(notice),
            };
        }

        if breaking {
            let Some(entry) = self.editor_entry(hit.pos.x, hit.pos.y, hit.pos.z) else {
                return EditorClickResult::Ignored;
            };
            if (entry.flags & VOXEL_FLAG_FLUID) != 0 {
                return EditorClickResult::Ignored;
            }
        }
        let pos = if breaking {
            hit.pos
        } else {
            BlockPos {
                x: hit.pos.x + hit.normal[0],
                y: hit.pos.y + hit.normal[1],
                z: hit.pos.z + hit.normal[2],
            }
        };
        if self.set_edit(pos.x, pos.y, pos.z, block) {
            EditorClickResult::Changed
        } else {
            EditorClickResult::Ignored
        }
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.chunk_meshes.clear();
        self.mesh_queue.clear();
        self.queued_chunks.clear();
        self.bot_pos = None;
        self.target_bot_pos = None;
        self.follow_speed = 0.0;
        self.last_pose_at = None;
        self.target_block = None;
        self.instruction_targets.clear();
        self.mob_markers.clear();
        self.model_gpu.clear();
        self.player.walk.reset();
        self.edits.clear();
        self.selection_a = None;
        self.selection_b = None;
        self.selection_drag = None;
        self.hovered = None;
        self.ghosts_dirty = true;
        if self.atlas_gpu.is_none() {
            self.atlas_unavailable = false;
        }
    }

    /* ---------- chunks ---------- */

    pub fn has_chunk(&self, x: i32, z: i32) -> bool {
        self.chunks.contains_key(&ChunkPos { x, z })
    }

    pub fn add_chunk(&mut self, pos: ChunkPos, decoded: DecodedVoxels) {
        if self.chunks.contains_key(&pos) {
            return;
        }
        let chunk = ChunkData::from_decoded(decoded);
        let ready = self.atlas_gpu.is_some() || self.atlas_unavailable;
        if ready {
            self.enqueue_mesh(pos);
            for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                if !mesher::chunk_border_has_content(&chunk, dx, dz) {
                    continue;
                }
                let neighbor = ChunkPos {
                    x: pos.x + dx,
                    z: pos.z + dz,
                };
                if self.chunk_meshes.contains_key(&neighbor) {
                    self.enqueue_mesh(neighbor);
                }
            }
        }
        self.chunks.insert(pos, chunk);
    }

    fn enqueue_mesh(&mut self, pos: ChunkPos) {
        if self.queued_chunks.insert(pos) {
            self.mesh_queue.push_back(pos);
        }
    }

    fn rebuild_all_meshes(&mut self) {
        let keys: Vec<ChunkPos> = self.chunks.keys().copied().collect();
        for key in keys {
            self.enqueue_mesh(key);
        }
    }

    fn anchors(&self) -> Vec<ChunkPos> {
        let mut anchors = Vec::new();
        if let Some(pos) = self.bot_pos {
            anchors.push(ChunkPos {
                x: (pos.x.floor() as i32) >> 4,
                z: (pos.z.floor() as i32) >> 4,
            });
        }
        let focus = ChunkPos {
            x: (self.camera.target.x.floor() as i32) >> 4,
            z: (self.camera.target.z.floor() as i32) >> 4,
        };
        if !anchors.iter().any(|a| a.x == focus.x && a.z == focus.z) {
            anchors.push(focus);
        }
        anchors
    }

    fn chunk_distance(anchors: &[ChunkPos], pos: ChunkPos) -> i32 {
        anchors
            .iter()
            .map(|anchor| {
                (anchor.x - pos.x)
                    .abs()
                    .max((anchor.z - pos.z).abs())
            })
            .min()
            .unwrap_or(i32::MAX)
    }

    pub fn is_chunk_in_window(&self, x: i32, z: i32) -> bool {
        let anchors = self.anchors();
        Self::chunk_distance(&anchors, ChunkPos { x, z })
            <= self.keep_radius_chunks + CHUNK_UNLOAD_MARGIN
    }

    fn sweep_chunk_window(&mut self, now: Instant) {
        if let Some(last) = self.last_sweep_at {
            if now.duration_since(last).as_secs_f32() < CHUNK_SWEEP_SECS {
                return;
            }
        }
        self.last_sweep_at = Some(now);
        let anchors = self.anchors();
        let keep = self.keep_radius_chunks;
        let unload = keep + CHUNK_UNLOAD_MARGIN;

        let mut to_unload = Vec::new();
        for key in self.chunk_meshes.keys() {
            if Self::chunk_distance(&anchors, *key) > unload {
                to_unload.push(*key);
            }
        }
        let mut to_drop = Vec::new();
        for key in self.chunks.keys() {
            if self.chunk_meshes.contains_key(key) {
                continue;
            }
            if Self::chunk_distance(&anchors, *key) > unload {
                to_drop.push(*key);
            }
        }
        for key in &to_unload {
            let mut neighbors_to_enqueue = Vec::new();
            if let Some(chunk) = self.chunks.get(key) {
                for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                    let neighbor = ChunkPos {
                        x: key.x + dx,
                        z: key.z + dz,
                    };
                    if mesher::chunk_border_has_content(chunk, dx, dz)
                        && self.chunk_meshes.contains_key(&neighbor)
                    {
                        neighbors_to_enqueue.push(neighbor);
                    }
                }
            }
            self.chunk_meshes.remove(key);
            for neighbor in neighbors_to_enqueue {
                self.enqueue_mesh(neighbor);
            }
        }
        for key in to_unload.into_iter().chain(to_drop) {
            self.chunks.remove(&key);
            self.chunk_meshes.remove(&key);
            self.queued_chunks.remove(&key);
        }
    }

    fn drain_mesh_queue(&mut self, budget_ms: f32) {
        if self.mesh_queue.is_empty() {
            return;
        }
        if self.atlas_gpu.is_none() && !self.atlas_unavailable {
            return;
        }
        let start = Instant::now();
        loop {
            if start.elapsed().as_secs_f32() * 1000.0 >= budget_ms.max(0.5) {
                break;
            }
            let Some(key) = self.mesh_queue.pop_front() else {
                break;
            };
            self.queued_chunks.remove(&key);
            if !self.chunks.contains_key(&key) {
                continue;
            }
            let built = {
                let chunk = &self.chunks[&key];
                let world = WorldView {
                    chunks: &self.chunks,
                    atlas_textures: if self.atlas_gpu.is_some() {
                        self.atlas_textures.as_ref()
                    } else {
                        None
                    },
                    degraded: self.atlas_unavailable && self.atlas_gpu.is_none(),
                    block_models: self.block_models.as_ref(),
                    baked_sky_factor: self.baked_sky_factor,
                };
                mesher::build_chunk_mesh(key, &world, chunk)
            };
            self.upload_chunk_mesh(key, built);
        }
    }

    fn upload_chunk_mesh(&mut self, key: ChunkPos, built: BuiltChunk) {
        let mut buckets: [Option<GpuMesh>; BUCKET_COUNT] = std::array::from_fn(|_| None);
        for (bucket, buffers) in built.buckets.into_iter().enumerate() {
            if buffers.is_empty() {
                continue;
            }
            let vertex_buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("chunk_vertices"),
                    contents: bytemuck::cast_slice(&buffers.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let index_buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("chunk_indices"),
                    contents: bytemuck::cast_slice(&buffers.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
            buckets[bucket] = Some(GpuMesh {
                vertex_buffer,
                index_buffer,
                index_count: buffers.indices.len() as u32,
            });
        }
        self.chunk_meshes.insert(key, ChunkMeshes { buckets });
    }

    /* ---------- textures ---------- */

    fn build_fluid_frames(&mut self, atlas: &LoadedAtlas) {
        self.fluid_frames.clear();
        let stems: [(u8, &str); 4] = [
            (BUCKET_WATER_STILL, "water_still"),
            (BUCKET_WATER_FLOW, "water_flow"),
            (BUCKET_LAVA_STILL, "lava_still"),
            (BUCKET_LAVA_FLOW, "lava_flow"),
        ];
        let width = atlas.rgba.width();
        let height = atlas.rgba.height();
        for (bucket, stem) in stems {
            let mut rects: Vec<UvRect> = Vec::new();
            for i in 0..512 {
                let name = format!("{stem}_f{i}");
                match atlas.textures.get(&name) {
                    Some(rect) => rects.push(*rect),
                    None => break,
                }
            }
            if rects.is_empty() {
                if let Some(rect) = atlas.textures.get(stem) {
                    rects.push(*rect);
                }
            }
            let mut frames = Vec::new();
            for rect in rects {
                let tile = crop_tile(&atlas.rgba, width, height, rect);
                frames.push(upload_texture(
                    &self.device,
                    &self.queue,
                    &self.texture_layout,
                    &self.sampler,
                    "fluid_frame",
                    &[(16, 16, tile)],
                ));
            }
            if !frames.is_empty() {
                self.fluid_frames.insert(bucket, frames);
            }
        }
    }

    fn build_clouds(&mut self, atlas: &LoadedAtlas) {
        self.cloud_buffers = None;
        let Some(clouds) = atlas.clouds.as_ref() else {
            return;
        };
        let width = clouds.width();
        let height = clouds.height();
        if width != CLOUD_TEXTURE_PX || height != CLOUD_TEXTURE_PX {
            return;
        }
        let solid: Vec<bool> = clouds
            .pixels()
            .map(|pixel| pixel.0[3] >= CLOUD_ALPHA_CUTOFF)
            .collect();
        let at = |x: i32, z: i32| -> bool {
            let wx = x.rem_euclid(width as i32) as u32;
            let wz = z.rem_euclid(height as i32) as u32;
            solid[(wz * width + wx) as usize]
        };
        let mut vertices: Vec<CloudVertex> = Vec::new();
        let size = CLOUD_CELL_SIZE;
        let top = CLOUD_THICKNESS;
        for z in 0..height {
            for x in 0..width {
                if !solid[(z * width + x) as usize] {
                    continue;
                }
                let bx = x as f32 * size;
                let bz = z as f32 * size;
                push_cloud_quad(
                    &mut vertices,
                    [[bx, top, bz], [bx, top, bz + size], [bx + size, top, bz + size], [bx + size, top, bz]],
                    CLOUD_SHADE_TOP,
                );
                push_cloud_quad(
                    &mut vertices,
                    [[bx, 0.0, bz], [bx + size, 0.0, bz], [bx + size, 0.0, bz + size], [bx, 0.0, bz + size]],
                    CLOUD_SHADE_BOTTOM,
                );
                let (xi, zi) = (x as i32, z as i32);
                if !at(xi, zi - 1) {
                    push_cloud_quad(
                        &mut vertices,
                        [[bx, 0.0, bz], [bx, top, bz], [bx + size, top, bz], [bx + size, 0.0, bz]],
                        CLOUD_SHADE_NORTH_SOUTH,
                    );
                }
                if !at(xi, zi + 1) {
                    push_cloud_quad(
                        &mut vertices,
                        [
                            [bx, 0.0, bz + size],
                            [bx + size, 0.0, bz + size],
                            [bx + size, top, bz + size],
                            [bx, top, bz + size],
                        ],
                        CLOUD_SHADE_NORTH_SOUTH,
                    );
                }
                if !at(xi - 1, zi) {
                    push_cloud_quad(
                        &mut vertices,
                        [
                            [bx, 0.0, bz],
                            [bx, 0.0, bz + size],
                            [bx, top, bz + size],
                            [bx, top, bz],
                        ],
                        CLOUD_SHADE_EAST_WEST,
                    );
                }
                if !at(xi + 1, zi) {
                    push_cloud_quad(
                        &mut vertices,
                        [
                            [bx + size, 0.0, bz + size],
                            [bx + size, 0.0, bz],
                            [bx + size, top, bz],
                            [bx + size, top, bz + size],
                        ],
                        CLOUD_SHADE_EAST_WEST,
                    );
                }
            }
        }
        if vertices.is_empty() {
            return;
        }
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cloud_vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        self.cloud_buffers = Some(CloudBuffers {
            vertex_buffer,
            vertex_count: vertices.len() as u32,
        });
    }

    fn bucket_bind_group(&self, bucket: u8) -> &wgpu::BindGroup {
        if bucket == BUCKET_OPAQUE {
            if let Some(atlas) = &self.atlas_gpu {
                return &atlas.bind_group;
            }
            return &self.white_texture.bind_group;
        }
        if let Some(frames) = self.fluid_frames.get(&bucket) {
            if !frames.is_empty() {
                let index = self.animation_frame % frames.len();
                return &frames[index].bind_group;
            }
        }
        if let Some(atlas) = &self.atlas_gpu {
            return &atlas.bind_group;
        }
        &self.white_texture.bind_group
    }

    /* ---------- camera / picking ---------- */

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.camera.orbit(dx, dy);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.camera.pan(dx, dy);
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.camera.zoom(scroll);
    }

    pub fn move_camera(
        &mut self,
        dt: f32,
        forward_axis: f32,
        right_axis: f32,
        up_axis: f32,
        turbo: bool,
        precise: bool,
    ) {
        if forward_axis == 0.0 && right_axis == 0.0 && up_axis == 0.0 {
            return;
        }
        let distance = (self.camera.position() - self.camera.target).length();
        let mut speed = MOVE_BASE_SPEED * (distance / MOVE_REF_DISTANCE).max(1.0);
        if turbo {
            speed *= 4.0;
        } else if precise {
            speed *= 0.25;
        }
        speed = speed.min(MOVE_MAX_SPEED);
        let position = self.camera.position();
        let mut forward = (self.camera.target - position).normalize_or_zero();
        forward.y = 0.0;
        if forward.length_squared() < 0.01 {
            forward = Vec3::new(-self.camera.yaw.sin(), 0.0, -self.camera.yaw.cos());
        }
        forward = forward.normalize_or_zero();
        let right = Vec3::new(-forward.z, 0.0, forward.x);
        let movement = forward * forward_axis + right * right_axis + Vec3::Y * up_axis;
        if movement.length_squared() > 0.0 {
            let delta = movement.normalize() * (speed * dt);
            self.camera.target += delta;
        }
    }

    pub fn view_proj(&self) -> Mat4 {
        self.camera.view_proj(self.aspect)
    }

    /// Projects a world position to egui-canvas NDC (x right, y up in -1..1).
    pub fn project_ndc(&self, world: Vec3) -> Option<Vec2> {
        let clip = self.view_proj() * world.extend(1.0);
        if clip.w <= 0.0001 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.z < 0.0 || ndc.z > 1.0 {
            return None;
        }
        Some(Vec2::new(ndc.x, ndc.y))
    }

    pub fn pick_block_ndc(&self, ndc: Vec2) -> Option<mesher::PickedBlock> {
        let inv = self.view_proj().inverse();
        let far_clip = inv * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        if far_clip.w.abs() < 1e-6 {
            return None;
        }
        let far = far_clip.truncate() / far_clip.w;
        let origin = self.camera.position();
        let direction = far - origin;
        mesher::pick_block(&self.chunks, origin.to_array(), direction.to_array())
    }

    pub fn max_pixel_ratio(&self) -> f32 {
        self.max_pixel_ratio
    }

    pub fn mesh_budget_ms(&self) -> f32 {
        self.mesh_budget_ms
    }

    pub fn unfocused_fps(&self) -> u32 {
        self.unfocused_fps
    }

    pub fn focus_chunk(&self) -> ChunkPos {
        ChunkPos {
            x: (self.camera.target.x.floor() as i32) >> 4,
            z: (self.camera.target.z.floor() as i32) >> 4,
        }
    }

    /* ---------- frame ---------- */

    fn update_simulation(&mut self, dt: f32, now: Instant) {
        // Smooth constant-speed follow of the latest real bot pose (the pose
        // arrives 4x/s from the addon; moving the camera by the same delta
        // keeps the user's orbit angle/distance).
        if let (Some(target), Some(current)) = (self.target_bot_pos, self.bot_pos) {
            let step = target - current;
            let distance = step.length();
            if distance > 1e-4 {
                let max_step = self.follow_speed * dt;
                if max_step > 0.0 {
                    let delta = if distance > max_step {
                        step * (max_step / distance)
                    } else {
                        step
                    };
                    self.bot_pos = Some(current + delta);
                    self.camera.target += delta;
                }
            } else {
                self.bot_pos = Some(target);
                self.follow_speed = 0.0;
            }
        }

        if self.world_time_live {
            let time = self.world_time.unwrap_or(DEFAULT_DAY_TIME);
            self.world_time = Some((time + dt * TICKS_PER_SECOND) % TICKS_PER_DAY);
        }
        let time = self.world_time.unwrap_or(DEFAULT_DAY_TIME);
        let phase = (time / TICKS_PER_DAY) * std::f32::consts::TAU;
        let elevation = phase.sin();
        let daylight = smoothstep(-0.12, 0.28, elevation);
        self.daylight_factor = daylight;
        let sky_factor = daylight.max(SKY_LIGHT_NIGHT_FLOOR);
        if (sky_factor - self.baked_sky_factor).abs() >= 0.2 {
            self.baked_sky_factor = sky_factor;
            self.rebuild_all_meshes();
        }
        let twilight = (1.0 - elevation.abs() / 0.3).max(0.0);
        let zenith = lerp3(linear_color(SKY_NIGHT_ZENITH), linear_color(SKY_DAY_ZENITH), daylight);
        let mid = lerp3(linear_color(SKY_NIGHT_MID), linear_color(SKY_DAY_MID), daylight);
        let horizon = lerp3(
            lerp3(
                linear_color(SKY_NIGHT_HORIZON),
                linear_color(SKY_DAY_HORIZON),
                daylight,
            ),
            linear_color(SKY_TWILIGHT),
            twilight * 0.65,
        );
        self.sky_zenith = [zenith[0], zenith[1], zenith[2], 1.0];
        self.sky_mid = [mid[0], mid[1], mid[2], 1.0];
        self.sky_horizon = [horizon[0], horizon[1], horizon[2], 1.0];

        match self.last_animation_at {
            Some(last) if now.duration_since(last).as_secs_f32() * 1000.0 < FLUID_FRAME_MS => {}
            _ => {
                self.last_animation_at = Some(now);
                self.animation_frame = self.animation_frame.wrapping_add(1);
            }
        }

        // Interpolate the mob markers toward the latest snapshot (same
        // exponential follow as the legacy viewer, snap on teleports) and
        // advance their 20 Hz walk cycles + body yaw.
        let mob_step = 1.0 - (-MOB_FOLLOW_RATE * dt).exp();
        for marker in self.mob_markers.values_mut() {
            if marker.position.distance(marker.target) > MOB_TELEPORT_DISTANCE {
                marker.position = marker.target;
            } else {
                marker.position = marker.position.lerp(marker.target, mob_step);
            }
            marker.walk.update(dt, marker.position);
            let yaw_alpha = 1.0 - (-10.0 * dt).exp();
            marker.displayed_yaw =
                models::lerp_angle_deg(marker.displayed_yaw, marker.yaw, yaw_alpha);
        }

        if let Some(pos) = self.bot_pos {
            self.player.walk.update(dt, pos);
            let yaw_alpha = 1.0 - (-12.0 * dt).exp();
            self.player.displayed_yaw =
                models::lerp_angle_deg(self.player.displayed_yaw, self.bot_yaw, yaw_alpha);
        }

        self.sweep_chunk_window(now);
    }

    fn ensure_offscreen(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if let Some(existing) = &self.offscreen {
            if existing.width == width && existing.height == height {
                return;
            }
        }
        let color_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewer_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewer_depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let egui_id = {
            let mut renderer = self.egui_renderer.write();
            if let Some(existing) = &self.offscreen {
                renderer.update_egui_texture_from_wgpu_texture(
                    &self.device,
                    &color_view,
                    wgpu::FilterMode::Linear,
                    existing.egui_id,
                );
                existing.egui_id
            } else {
                renderer.register_native_texture(
                    &self.device,
                    &color_view,
                    wgpu::FilterMode::Linear,
                )
            }
        };
        self.offscreen = Some(Offscreen {
            _texture: color_texture,
            view: color_view,
            depth_view,
            width,
            height,
            egui_id,
        });
    }

    fn selection_box_for_overlay(&self) -> Option<(Vec3, Vec3)> {
        let (min, max) = self
            .selection()
            .or_else(|| self.pending_corner().map(|a| (a, a)))?;
        let sx = (max.x - min.x + 1) as f32;
        let sy = (max.y - min.y + 1) as f32;
        let sz = (max.z - min.z + 1) as f32;
        let center = Vec3::new(
            min.x as f32 + sx * 0.5,
            min.y as f32 + sy * 0.5,
            min.z as f32 + sz * 0.5,
        );
        let half = Vec3::new(sx * 0.5 + 0.001, sy * 0.5 + 0.001, sz * 0.5 + 0.001);
        Some((center, half))
    }

    fn rebuild_ghosts(&mut self) {
        self.ghosts_dirty = false;
        self.ghost_lines.clear();
        self.ghost_triangles.clear();
        let edits: Vec<((i32, i32, i32), Option<String>)> =
            self.edits.iter().map(|(&key, block)| (key, block.clone())).collect();
        for ((x, y, z), block) in edits {
            let breaking = block.is_none();
            if breaking {
                let valid = mesher::entry_at_chunks(&self.chunks, x, y, z)
                    .map(|entry| (entry.flags & VOXEL_FLAG_RENDER) != 0)
                    .unwrap_or(false);
                if !valid {
                    continue;
                }
            }
            let center = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
            let fill = if breaking {
                linear_rgba(COLOR_AMBER, 0.16)
            } else {
                linear_rgba(COLOR_AMBER, 0.28)
            };
            let wire = if breaking {
                linear_rgba(COLOR_AMBER, 0.42)
            } else {
                linear_rgba(COLOR_AMBER, 0.72)
            };
            add_box_triangles(&mut self.ghost_triangles, center, 0.5, fill);
            add_box_lines(&mut self.ghost_lines, center, 0.501, wire);
        }
    }

    fn rebuild_overlay(&mut self) {
        self.overlay_lines.clear();
        self.overlay_triangles.clear();
        self.overlay_always_lines.clear();

        let queued_color = linear_rgba(COLOR_AMBER, 0.45);
        let active_color = linear_rgba(COLOR_TEAL, 0.75);
        let targets = self.instruction_targets.clone();
        for (_, active, x, z) in targets {
            let Some(y) = mesher::surface_y_at(&self.chunks, x, z) else {
                continue;
            };
            let center = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
            add_box_lines(
                &mut self.overlay_lines,
                center,
                0.52,
                if active { active_color } else { queued_color },
            );
        }

        if let Some(block) = self.target_block {
            let center = Vec3::new(
                block.x as f32 + 0.5,
                block.y as f32 + 0.5,
                block.z as f32 + 0.5,
            );
            let fill = linear_rgba(COLOR_AMBER, 0.14);
            add_box_triangles(&mut self.overlay_triangles, center, 0.51, fill);
            add_box_lines(
                &mut self.overlay_lines,
                center,
                0.51,
                linear_rgba(COLOR_AMBER, 0.9),
            );
        }

        if let Some(bot) = self.bot_pos {
            let ring_color = linear_rgba(COLOR_TEAL, 0.7);
            let center = Vec3::new(bot.x, bot.y + 0.02, bot.z);
            add_ring(
                &mut self.overlay_triangles,
                center,
                0.30,
                0.42,
                ring_color,
            );
        }

        // Editor cursor + region box (always visible on top of the terrain).
        if let (Some(mode), Some(hover)) = (self.edit_mode, self.hovered) {
            let pos = if mode == EditMode::Place {
                BlockPos {
                    x: hover.pos.x + hover.normal[0],
                    y: hover.pos.y + hover.normal[1],
                    z: hover.pos.z + hover.normal[2],
                }
            } else {
                hover.pos
            };
            add_box_lines(
                &mut self.overlay_always_lines,
                Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5),
                0.51,
                linear_rgba(COLOR_TEAL, 0.95),
            );
        }
        if let Some((center, half)) = self.selection_box_for_overlay() {
            add_box_lines_ext(
                &mut self.overlay_always_lines,
                center,
                half,
                linear_rgba(COLOR_AMBER, 0.95),
            );
        }
    }

    fn upload_overlay(&mut self) {
        let device = self.device.clone();
        let queue = self.queue.clone();
        upload_overlay_buffer(
            &mut self.overlay_line_buf,
            &self.overlay_lines,
            &device,
            &queue,
        );
        upload_overlay_buffer(
            &mut self.overlay_tri_buf,
            &self.overlay_triangles,
            &device,
            &queue,
        );
        upload_overlay_buffer(
            &mut self.overlay_always_line_buf,
            &self.overlay_always_lines,
            &device,
            &queue,
        );
    }

    fn upload_ghosts(&mut self) {
        let device = self.device.clone();
        let queue = self.queue.clone();
        upload_overlay_buffer(
            &mut self.ghost_line_buf,
            &self.ghost_lines,
            &device,
            &queue,
        );
        upload_overlay_buffer(
            &mut self.ghost_tri_buf,
            &self.ghost_triangles,
            &device,
            &queue,
        );
    }

    fn build_model_batches(&self) -> HashMap<BatchKey, Vec<MeshVertex>> {
        let mut batches: HashMap<BatchKey, Vec<MeshVertex>> = HashMap::new();

        if let Some(pos) = self.bot_pos {
            let model_id = if self.player.slim {
                ModelId::PlayerSlim
            } else {
                ModelId::PlayerWide
            };
            let model = models::compiled_model(model_id);
            let mut rotations = models::initial_rotations(model);
            let state = AnimState {
                walk_position: self.player.walk.position,
                walk_speed: self.player.walk.speed,
                head_yaw_deg: 0.0,
                pitch_deg: 0.0,
            };
            models::animate(model, &mut rotations, &state, self.bot_pitch);
            let root = Mat4::from_translation(pos)
                * Mat4::from_rotation_y(-self.player.displayed_yaw.to_radians());
            let tint = if self.player_skin_texture.is_some() {
                [1.0, 1.0, 1.0]
            } else {
                models::linear_tint_hex(COLOR_PLACEHOLDER)
            };
            let vertices = batches.entry(BatchKey::Player).or_default();
            models::append_model(vertices, model, &rotations, root, tint);
        }

        for marker in self.mob_markers.values() {
            let Some(spec) = models::resolve_mob(&marker.kind, marker.is_baby, marker.tint.is_some())
            else {
                continue;
            };
            if !self.entity_textures.contains_key(spec.texture) {
                continue;
            }
            let model = models::compiled_model(spec.model);
            let mut rotations = models::initial_rotations(model);
            let state = AnimState {
                walk_position: marker.walk.position,
                walk_speed: marker.walk.speed,
                head_yaw_deg: marker.head_yaw,
                pitch_deg: marker.pitch,
            };
            models::animate(model, &mut rotations, &state, 0.0);
            let root = Mat4::from_translation(marker.position)
                * Mat4::from_rotation_y(-marker.displayed_yaw.to_radians())
                * Mat4::from_scale(Vec3::splat(spec.scale));
            let vertices = batches
                .entry(BatchKey::Entity {
                    texture: spec.texture.to_string(),
                })
                .or_default();
            models::append_model(vertices, model, &rotations, root, [1.0, 1.0, 1.0]);

            if let Some((overlay_model, overlay_texture)) = spec.overlay {
                if !self.entity_textures.contains_key(overlay_texture) {
                    continue;
                }
                let overlay = models::compiled_model(overlay_model);
                let mut overlay_rotations = models::initial_rotations(overlay);
                models::animate(overlay, &mut overlay_rotations, &state, 0.0);
                let tint = models::linear_tint_hex(marker.tint.unwrap_or(0xffffff));
                let vertices = batches
                    .entry(BatchKey::Entity {
                        texture: overlay_texture.to_string(),
                    })
                    .or_default();
                models::append_model(vertices, overlay, &overlay_rotations, root, tint);
            }
        }
        batches
    }

    fn upload_model_batches(&mut self, batches: &HashMap<BatchKey, Vec<MeshVertex>>) {
        self.model_gpu.retain(|key, _| batches.contains_key(key));
        let device = self.device.clone();
        let queue = self.queue.clone();
        for (key, vertices) in batches {
            if vertices.is_empty() {
                continue;
            }
            let bytes: &[u8] = bytemuck::cast_slice(vertices);
            let needed = bytes.len();
            let mut gpu = match self.model_gpu.remove(key) {
                Some(existing) if existing.capacity >= needed => existing,
                _ => {
                    let capacity = needed.next_power_of_two().max(256);
                    GpuModelBuffers {
                        vertex_buffer: device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("model_vertices"),
                            size: capacity as u64,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        }),
                        capacity,
                        vertex_count: 0,
                    }
                }
            };
            queue.write_buffer(&gpu.vertex_buffer, 0, bytes);
            gpu.vertex_count = vertices.len() as u32;
            self.model_gpu.insert(key.clone(), gpu);
        }
    }

    /// Renders the scene into the offscreen target and returns the egui
    /// texture id of the latest frame (also updates the UI-state timing).
    pub fn frame(&mut self, width_px: u32, height_px: u32, mesh_budget_ms: f32) -> Option<egui::TextureId> {
        let now = Instant::now();
        let dt = self
            .last_frame_at
            .map(|last| now.duration_since(last).as_secs_f32().clamp(0.0, 0.1))
            .unwrap_or(0.016);
        self.last_frame_at = Some(now);

        self.update_simulation(dt, now);
        self.drain_mesh_queue(mesh_budget_ms);
        self.ensure_offscreen(width_px, height_px);
        let (pixel_w, pixel_h) = {
            let offscreen = self.offscreen.as_ref()?;
            (offscreen.width, offscreen.height)
        };
        self.aspect = pixel_w as f32 / pixel_h.max(1) as f32;

        if self.ghosts_dirty {
            self.rebuild_ghosts();
            self.upload_ghosts();
        }
        self.rebuild_overlay();
        self.upload_overlay();

        let camera_position = self.camera.position();
        let view_proj = self.view_proj();
        let distance = (camera_position - self.camera.target).length();
        let fog_near = (self.fog_far * FOG_NEAR_RATIO).max(distance * 0.85);
        let horizon = self
            .fog_far
            .max(distance * 3.0)
            .min(self.keep_radius_chunks as f32 * 16.0 - 8.0)
            .max(1.0);
        let fog_far = horizon;
        let fog_near = fog_near.min(horizon * 0.6);
        let fog_color = self.sky_horizon;

        let camera_uniform = CameraUniform {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [camera_position.x, camera_position.y, camera_position.z, 1.0],
            fog_color,
            fog_params: [fog_near, fog_far, 0.0, self.daylight_factor],
        };
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera_uniform));
        let sky_uniform = SkyUniform {
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            camera_pos: [camera_position.x, camera_position.y, camera_position.z, 1.0],
            zenith: self.sky_zenith,
            mid: self.sky_mid,
            horizon: self.sky_horizon,
        };
        self.queue
            .write_buffer(&self.sky_buffer, 0, bytemuck::bytes_of(&sky_uniform));

        let model_batches = self.build_model_batches();
        self.upload_model_batches(&model_batches);

        if self.cloud_buffers.is_some() && self.cloud_start.is_none() {
            self.cloud_start = Some(now);
        }
        let cloud_opacity = if self.cloud_buffers.is_some() {
            let elapsed = self
                .cloud_start
                .map(|start| now.duration_since(start).as_secs_f32())
                .unwrap_or(0.0);
            let drift = (elapsed * CLOUD_DRIFT_PER_SECOND) % CLOUD_PERIOD_BLOCKS;
            let anchor_x = -drift;
            let anchor_z = -CLOUD_Z_OFFSET;
            let nearest = |anchor: f32, camera_coord: f32| {
                anchor
                    + ((camera_coord - anchor) / CLOUD_PERIOD_BLOCKS).round()
                        * CLOUD_PERIOD_BLOCKS
            };
            let group_x = nearest(anchor_x, camera_position.x);
            let group_z = nearest(anchor_z, camera_position.z);
            let fade_top = CLOUD_HEIGHT + CLOUD_THICKNESS + CLOUD_FADE_ABOVE;
            let fade = ((fade_top - camera_position.y) / (fade_top - CLOUD_HEIGHT))
                .clamp(0.0, 1.0);
            let opacity = if fade > 0.02 {
                CLOUD_ALPHA * fade
            } else {
                0.0
            };
            let cloud_color = lerp3(CLOUD_NIGHT_COLOR, CLOUD_DAY_COLOR, self.daylight_factor);
            let cloud_uniform = CloudUniform {
                view_proj: view_proj.to_cols_array_2d(),
                offset: [group_x, CLOUD_HEIGHT, group_z, 0.0],
                color: [
                    cloud_color[0],
                    cloud_color[1],
                    cloud_color[2],
                    opacity,
                ],
            };
            self.queue.write_buffer(
                &self.cloud_uniform_buffer,
                0,
                bytemuck::bytes_of(&cloud_uniform),
            );
            opacity
        } else {
            0.0
        };

        let target = self.offscreen.as_ref().unwrap();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("viewer_frame"),
            });
        {
            let clear = wgpu::Color {
                r: self.sky_horizon[0] as f64,
                g: self.sky_horizon[1] as f64,
                b: self.sky_horizon[2] as f64,
                a: 1.0,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // Sky gradient (no depth write).
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.sky_bind_group, &[]);
            pass.draw(0..3, 0..1);

            let anchors = self.anchors();
            let keep = self.keep_radius_chunks;
            let visible: Vec<(&ChunkPos, &ChunkMeshes)> = self
                .chunk_meshes
                .iter()
                .filter(|(pos, _)| Self::chunk_distance(&anchors, **pos) <= keep)
                .collect();

            // Opaque terrain.
            pass.set_pipeline(&self.opaque_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            let opaque_bg = self.bucket_bind_group(BUCKET_OPAQUE);
            pass.set_bind_group(1, opaque_bg, &[]);
            for (_, meshes) in &visible {
                if let Some(mesh) = &meshes.buckets[BUCKET_OPAQUE as usize] {
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.index_count, 0, 0..1);
                }
            }

            // Lava (opaque fluid, frame textures).
            pass.set_pipeline(&self.fluid_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for bucket in [BUCKET_LAVA_STILL, BUCKET_LAVA_FLOW] {
                let bg = self.bucket_bind_group(bucket);
                pass.set_bind_group(1, bg, &[]);
                for (_, meshes) in &visible {
                    if let Some(mesh) = &meshes.buckets[bucket as usize] {
                        pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                        pass.set_index_buffer(
                            mesh.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(0..mesh.index_count, 0, 0..1);
                    }
                }
            }

            // Player and mob models (real game geometry + local-jar entity
            // textures when present; CPU-posed into per-texture batches).
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for (key, gpu) in &self.model_gpu {
                if gpu.vertex_count == 0 {
                    continue;
                }
                match key {
                    BatchKey::Player => {
                        let bind_group = self
                            .player_skin_texture
                            .as_ref()
                            .map(|texture| &texture.bind_group)
                            .unwrap_or(&self.white_texture.bind_group);
                        pass.set_pipeline(&self.player_model_pipeline);
                        pass.set_bind_group(1, bind_group, &[]);
                    }
                    BatchKey::Entity { texture } => {
                        let Some(entity_texture) = self.entity_textures.get(texture) else {
                            continue;
                        };
                        pass.set_pipeline(&self.mob_model_pipeline);
                        pass.set_bind_group(1, &entity_texture.bind_group, &[]);
                    }
                }
                pass.set_vertex_buffer(0, gpu.vertex_buffer.slice(..));
                pass.draw(0..gpu.vertex_count, 0..1);
            }

            // Water (translucent, no depth write).
            pass.set_pipeline(&self.water_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for bucket in [BUCKET_WATER_STILL, BUCKET_WATER_FLOW] {
                let bg = self.bucket_bind_group(bucket);
                pass.set_bind_group(1, bg, &[]);
                for (_, meshes) in &visible {
                    if let Some(mesh) = &meshes.buckets[bucket as usize] {
                        pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                        pass.set_index_buffer(
                            mesh.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(0..mesh.index_count, 0, 0..1);
                    }
                }
            }

            // Vanilla cloud layer (3×3 tiles share one mesh via instance_index;
            // drift + camera anchor + fade are computed into the cloud uniform).
            if cloud_opacity > 0.0 {
                if let Some(clouds) = &self.cloud_buffers {
                    pass.set_pipeline(&self.cloud_pipeline);
                    pass.set_bind_group(0, &self.cloud_bind_group, &[]);
                    pass.set_vertex_buffer(0, clouds.vertex_buffer.slice(..));
                    pass.draw(0..clouds.vertex_count, 0..9);
                }
            }

            // Overlay markers (wire boxes, target fill/outline, bot ring,
            // editor ghosts/cursor/selection).
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            if let Some(buf) = &self.ghost_tri_buf {
                if buf.vertices > 0 {
                    pass.set_pipeline(&self.overlay_tri_pipeline);
                    pass.set_vertex_buffer(0, buf.buffer.slice(..));
                    pass.draw(0..buf.vertices, 0..1);
                }
            }
            if let Some(buf) = &self.overlay_tri_buf {
                if buf.vertices > 0 {
                    pass.set_pipeline(&self.overlay_tri_pipeline);
                    pass.set_vertex_buffer(0, buf.buffer.slice(..));
                    pass.draw(0..buf.vertices, 0..1);
                }
            }
            if let Some(buf) = &self.ghost_line_buf {
                if buf.vertices > 0 {
                    pass.set_pipeline(&self.overlay_line_pipeline);
                    pass.set_vertex_buffer(0, buf.buffer.slice(..));
                    pass.draw(0..buf.vertices, 0..1);
                }
            }
            if let Some(buf) = &self.overlay_line_buf {
                if buf.vertices > 0 {
                    pass.set_pipeline(&self.overlay_line_pipeline);
                    pass.set_vertex_buffer(0, buf.buffer.slice(..));
                    pass.draw(0..buf.vertices, 0..1);
                }
            }
            if let Some(buf) = &self.overlay_always_line_buf {
                if buf.vertices > 0 {
                    pass.set_pipeline(&self.overlay_line_always_pipeline);
                    pass.set_vertex_buffer(0, buf.buffer.slice(..));
                    pass.draw(0..buf.vertices, 0..1);
                }
            }
        }
        self.queue.submit(Some(encoder.finish()));
        Some(self.offscreen.as_ref().unwrap().egui_id)
    }
}

trait AtlasRgbaMips {
    fn rgba_to_mips(&self) -> (u32, u32, Vec<(u32, u32, Vec<u8>)>);
}

impl AtlasRgbaMips for LoadedAtlas {
    fn rgba_to_mips(&self) -> (u32, u32, Vec<(u32, u32, Vec<u8>)>) {
        let width = self.rgba.width();
        let height = self.rgba.height();
        (width, height, generate_mips(self.rgba.as_raw(), width, height))
    }
}

fn generate_mips(rgba: &[u8], width: u32, height: u32) -> Vec<(u32, u32, Vec<u8>)> {
    let mut mips = vec![(width, height, rgba.to_vec())];
    let mut w = width;
    let mut h = height;
    let mut data = rgba.to_vec();
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let mut next = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let sx = (x * 2 + dx).min(w - 1);
                        let sy = (y * 2 + dy).min(h - 1);
                        let idx = ((sy * w + sx) * 4) as usize;
                        for c in 0..4 {
                            sum[c] += data[idx + c] as u32;
                        }
                        count += 1;
                    }
                }
                for c in 0..4 {
                    next.push((sum[c] / count) as u8);
                }
            }
        }
        mips.push((nw, nh, next.clone()));
        w = nw;
        h = nh;
        data = next;
    }
    mips
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    label: &str,
    mips: &[(u32, u32, Vec<u8>)],
) -> TextureGpu {
    let (width, height, _) = mips[0];
    let level_count = mips.len() as u32;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, (mw, mh, data)) in mips.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(mw * 4),
                rows_per_image: Some(*mh),
            },
            wgpu::Extent3d {
                width: *mw,
                height: *mh,
                depth_or_array_layers: 1,
            },
        );
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    TextureGpu {
        _texture: texture,
        _view: view,
        bind_group,
    }
}

fn crop_tile(rgba: &image::RgbaImage, width: u32, height: u32, rect: UvRect) -> Vec<u8> {
    let x0 = (rect.u0 * width as f32).floor() as u32;
    let y0 = (rect.v0 * height as f32).floor() as u32;
    let x1 = (rect.u1 * width as f32).ceil() as u32;
    let y1 = (rect.v1 * height as f32).ceil() as u32;
    let sw = x1.saturating_sub(x0).max(1);
    let sh = y1.saturating_sub(y0).max(1);
    let mut out = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16u32 {
        let sy = (y0 + (y * sh / 16)).min(height - 1);
        for x in 0..16u32 {
            let sx = (x0 + (x * sw / 16)).min(width - 1);
            out.extend_from_slice(&rgba.get_pixel(sx, sy).0);
        }
    }
    out
}

/* ---------- overlay geometry helpers ---------- */

fn push_cloud_quad(out: &mut Vec<CloudVertex>, corners: [[f32; 3]; 4], shade: f32) {
    for i in [0usize, 1, 2, 0, 2, 3] {
        out.push(CloudVertex {
            position: corners[i],
            color: [shade, shade, shade],
        });
    }
}

fn upload_overlay_buffer(
    buf: &mut Option<OverlayBuffer>,
    vertices: &[OverlayVertex],
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) {
    if vertices.is_empty() {
        if let Some(existing) = buf.as_mut() {
            existing.vertices = 0;
        }
        return;
    }
    let bytes: &[u8] = bytemuck::cast_slice(vertices);
    let needed = bytes.len();
    let recreate = match buf.as_ref() {
        Some(existing) => existing.capacity < needed,
        None => true,
    };
    if recreate {
        let capacity = needed.next_power_of_two().max(256);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay_vertices"),
            size: capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *buf = Some(OverlayBuffer {
            buffer,
            capacity,
            vertices: 0,
        });
    }
    let entry = buf.as_mut().unwrap();
    queue.write_buffer(&entry.buffer, 0, bytes);
    entry.vertices = vertices.len() as u32;
}

fn add_box_lines(out: &mut Vec<OverlayVertex>, center: Vec3, half: f32, color: [f32; 4]) {
    add_box_lines_ext(out, center, Vec3::splat(half), color);
}

fn add_box_lines_ext(
    out: &mut Vec<OverlayVertex>,
    center: Vec3,
    half: Vec3,
    color: [f32; 4],
) {
    let corners = [
        Vec3::new(-1.0, -1.0, -1.0),
        Vec3::new(1.0, -1.0, -1.0),
        Vec3::new(1.0, 1.0, -1.0),
        Vec3::new(-1.0, 1.0, -1.0),
        Vec3::new(-1.0, -1.0, 1.0),
        Vec3::new(1.0, -1.0, 1.0),
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(-1.0, 1.0, 1.0),
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (a, b) in edges {
        for index in [a, b] {
            let corner = corners[index];
            let p = center
                + Vec3::new(
                    corner.x * half.x,
                    corner.y * half.y,
                    corner.z * half.z,
                );
            out.push(OverlayVertex {
                position: [p.x, p.y, p.z],
                color,
            });
        }
    }
}

fn add_box_triangles(out: &mut Vec<OverlayVertex>, center: Vec3, half: f32, color: [f32; 4]) {
    let faces: [[[f32; 3]; 4]; 6] = [
        [[1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0]],
        [[-1.0, -1.0, 1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [-1.0, 1.0, 1.0]],
        [[-1.0, 1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]],
        [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [-1.0, -1.0, -1.0]],
        [[-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, -1.0, 1.0]],
        [[1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0], [-1.0, -1.0, -1.0]],
    ];
    for face in faces {
        for index in [0usize, 1, 2, 0, 2, 3] {
            let c = face[index];
            let p = center + Vec3::new(c[0], c[1], c[2]) * half;
            out.push(OverlayVertex {
                position: [p.x, p.y, p.z],
                color,
            });
        }
    }
}

fn add_ring(
    out: &mut Vec<OverlayVertex>,
    center: Vec3,
    inner: f32,
    outer: f32,
    color: [f32; 4],
) {
    let segments = 32usize;
    for i in 0..segments {
        let a0 = i as f32 / segments as f32 * std::f32::consts::TAU;
        let a1 = (i + 1) as f32 / segments as f32 * std::f32::consts::TAU;
        let p = |angle: f32, radius: f32| {
            let v = center + Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius);
            OverlayVertex {
                position: [v.x, v.y, v.z],
                color,
            }
        };
        let i0 = p(a0, inner);
        let o0 = p(a0, outer);
        let i1 = p(a1, inner);
        let o1 = p(a1, outer);
        out.extend_from_slice(&[i0, o0, o1, i0, o1, i1]);
    }
}

/* ---------- shaders ---------- */

const WORLD_SHADER: &str = r#"
struct Camera {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,
    fog_params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var atlas_tex: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec3<f32>,
};
struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec3<f32>,
    @location(2) world_pos: vec3<f32>,
};

@vertex
fn vs(input: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_position = camera.view_proj * vec4<f32>(input.position, 1.0);
    out.uv = input.uv;
    out.color = input.color;
    out.world_pos = input.position;
    return out;
}

fn shade(in: VsOut) -> vec4<f32> {
    let tex = textureSample(atlas_tex, atlas_sampler, in.uv);
    let base = tex.rgb * in.color;
    let dist = distance(camera.camera_pos.xyz, in.world_pos);
    let fog_factor = smoothstep(camera.fog_params.x, camera.fog_params.y, dist);
    let mixed = mix(base, camera.fog_color.rgb, fog_factor);
    return vec4<f32>(mixed, 1.0);
}

@fragment
fn fs_opaque(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(atlas_tex, atlas_sampler, in.uv);
    if (tex.a < 0.5) {
        discard;
    }
    let base = tex.rgb * in.color;
    let dist = distance(camera.camera_pos.xyz, in.world_pos);
    let fog_factor = smoothstep(camera.fog_params.x, camera.fog_params.y, dist);
    let mixed = mix(base, camera.fog_color.rgb, fog_factor);
    return vec4<f32>(mixed, 1.0);
}

@fragment
fn fs_water(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(atlas_tex, atlas_sampler, in.uv);
    if (tex.a < 0.5) {
        discard;
    }
    let base = tex.rgb * in.color;
    let dist = distance(camera.camera_pos.xyz, in.world_pos);
    let fog_factor = smoothstep(camera.fog_params.x, camera.fog_params.y, dist);
    let mixed = mix(base, camera.fog_color.rgb, fog_factor);
    return vec4<f32>(mixed, 0.72);
}
"#;

const SKY_SHADER: &str = r#"
struct Sky {
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    zenith: vec4<f32>,
    mid: vec4<f32>,
    horizon: vec4<f32>,
};
@group(0) @binding(0) var<uniform> sky: Sky;

struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) index: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0)
    );
    let p = positions[index];
    var out: VsOut;
    out.clip_position = vec4<f32>(p, 1.0, 1.0);
    out.ndc = p;
    return out;
}

@fragment
fn fs(input: VsOut) -> @location(0) vec4<f32> {
    let world_clip = vec4<f32>(input.ndc, 1.0, 1.0);
    let world = sky.inv_view_proj * world_clip;
    let point = world.xyz / world.w;
    let dir = normalize(point - sky.camera_pos.xyz);
    let t = clamp(0.5 - 0.5 * dir.y, 0.0, 1.0);
    var color: vec3<f32>;
    if (t <= 0.55) {
        let k = t / 0.55;
        color = mix(sky.zenith.rgb, sky.mid.rgb, k);
    } else {
        let k = (t - 0.55) / 0.45;
        color = mix(sky.mid.rgb, sky.horizon.rgb, k);
    }
    return vec4<f32>(color, 1.0);
}
"#;

const OVERLAY_SHADER: &str = r#"
struct Camera {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,
    fog_params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs(input: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_position = camera.view_proj * vec4<f32>(input.position, 1.0);
    out.color = input.color;
    return out;
}

@fragment
fn fs(input: VsOut) -> @location(0) vec4<f32> {
    return input.color;
}
"#;

const MODEL_SHADER: &str = r#"
struct Camera {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,
    fog_params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var model_tex: texture_2d<f32>;
@group(1) @binding(1) var model_sampler: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec3<f32>,
};
struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec3<f32>,
    @location(2) world_pos: vec3<f32>,
};

@vertex
fn vs(input: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_position = camera.view_proj * vec4<f32>(input.position, 1.0);
    out.uv = input.uv;
    out.color = input.color;
    out.world_pos = input.position;
    return out;
}

@fragment
fn fs_model(input: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(model_tex, model_sampler, input.uv);
    if (tex.a < 0.5) {
        discard;
    }
    let base = tex.rgb * input.color;
    let dist = distance(camera.camera_pos.xyz, input.world_pos);
    let fog_factor = smoothstep(camera.fog_params.x, camera.fog_params.y, dist);
    let mixed = mix(base, camera.fog_color.rgb, fog_factor);
    return vec4<f32>(mixed, 1.0);
}

@fragment
fn fs_model_nofog(input: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(model_tex, model_sampler, input.uv);
    if (tex.a < 0.5) {
        discard;
    }
    return vec4<f32>(tex.rgb * input.color, 1.0);
}
"#;

const CLOUD_SHADER: &str = r#"
struct Cloud {
    view_proj: mat4x4<f32>,
    offset: vec4<f32>,
    color: vec4<f32>,
};
@group(0) @binding(0) var<uniform> cloud: Cloud;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};
struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs(input: VsIn, @builtin(instance_index) instance: u32) -> VsOut {
    let ix = f32(i32(instance % 3u) - 1);
    let iz = f32(i32(instance / 3u) - 1);
    let tile = vec3<f32>(ix * 3072.0, 0.0, iz * 3072.0);
    var out: VsOut;
    out.clip_position =
        cloud.view_proj * vec4<f32>(input.position + cloud.offset.xyz + tile, 1.0);
    out.color = input.color * cloud.color.rgb;
    return out;
}

@fragment
fn fs(input: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(input.color, cloud.color.a);
}
"#;
