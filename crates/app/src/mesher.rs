//! CPU chunk meshing for the wgpu viewer: decodes the real chunk voxels
//! (palette + indices + light + biome tints) and emits quads into per-bucket
//! vertex/index buffers. Port of the meshing path in the legacy
//! `src/viewer3d.ts` (`buildChunkMesh`, `pushQuadFlat`, `meshFluidFace`,
//! `meshModel`), keeping the game's face culling, smooth lighting, biome
//! tints and baked block models.

use crate::block_models::{parse_props, resolve_model_geometries, DecodedBlockModels};
use crate::palette::{face_rect, BlockFace};
use baritone_orchestrator_core::texture_atlas::UvRect;
use baritone_orchestrator_core::world_cache::{
    BlockPos, ChunkPos, ChunkSection, ChunkTints, DecodedVoxels, PaletteEntry, VOXEL_FLAG_FLUID,
    VOXEL_FLAG_OCCLUDES, VOXEL_FLAG_RENDER,
};
use std::collections::HashMap;

pub const BUCKET_OPAQUE: u8 = 0;
pub const BUCKET_WATER_STILL: u8 = 1;
pub const BUCKET_WATER_FLOW: u8 = 2;
pub const BUCKET_LAVA_STILL: u8 = 3;
pub const BUCKET_LAVA_FLOW: u8 = 4;
pub const BUCKET_COUNT: usize = 5;

pub const WHITE_TILE: &str = baritone_orchestrator_core::texture_atlas::WHITE_TILE_NAME;
const NO_ATLAS_RECT: UvRect = UvRect {
    u0: 0.0,
    v0: 0.0,
    u1: 1.0,
    v1: 1.0,
};
const COLOR_UNKNOWN_BLOCK: u32 = 0x3a3f47;
const GRASS_TINT: u32 = 0x79c05a;
const FOLIAGE_TINT: u32 = 0x59ae30;
const WATER_TINT: u32 = 0x3f76e4;
const GRASS_SIDE_OVERLAY: &str = "grass_block_side_overlay";
const GRASS_SIDE_OVERLAY_OFFSET: f32 = 0.002;
const RAY_MAX_STEPS: i32 = 1024;

pub static AIR: PaletteEntry = PaletteEntry {
    block: String::new(),
    flags: 0,
    level: 0,
    props: String::new(),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceKind {
    Top,
    Side,
    Bottom,
}

impl FaceKind {
    fn block_face(self) -> BlockFace {
        match self {
            FaceKind::Top => BlockFace::Top,
            FaceKind::Side => BlockFace::Side,
            FaceKind::Bottom => BlockFace::Bottom,
        }
    }
}

pub struct FaceDef {
    pub kind: FaceKind,
    pub dir: [i32; 3],
    pub corners: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub u_dir: [f32; 3],
    pub v_dir: [f32; 3],
}

/// Face order matches the legacy viewer (`FACES`): +X, -X, +Y, -Y, +Z, -Z.
pub const FACES: [FaceDef; 6] = [
    FaceDef {
        kind: FaceKind::Side,
        dir: [1, 0, 0],
        corners: [[1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0]],
        uv: [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
        u_dir: [0.0, 0.0, 1.0],
        v_dir: [0.0, -1.0, 0.0],
    },
    FaceDef {
        kind: FaceKind::Side,
        dir: [-1, 0, 0],
        corners: [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]],
        uv: [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
        u_dir: [0.0, 0.0, -1.0],
        v_dir: [0.0, -1.0, 0.0],
    },
    FaceDef {
        kind: FaceKind::Top,
        dir: [0, 1, 0],
        corners: [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]],
        uv: [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]],
        u_dir: [1.0, 0.0, 0.0],
        v_dir: [0.0, 0.0, 1.0],
    },
    FaceDef {
        kind: FaceKind::Bottom,
        dir: [0, -1, 0],
        corners: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        u_dir: [1.0, 0.0, 0.0],
        v_dir: [0.0, 0.0, 1.0],
    },
    FaceDef {
        kind: FaceKind::Side,
        dir: [0, 0, 1],
        corners: [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]],
        uv: [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
        u_dir: [-1.0, 0.0, 0.0],
        v_dir: [0.0, -1.0, 0.0],
    },
    FaceDef {
        kind: FaceKind::Side,
        dir: [0, 0, -1],
        corners: [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
        uv: [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
        u_dir: [1.0, 0.0, 0.0],
        v_dir: [0.0, -1.0, 0.0],
    },
];

const HORIZONTAL_NEIGHBORS: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

pub fn face_shade(face: &FaceDef) -> f32 {
    if face.dir[1] > 0 {
        1.0
    } else if face.dir[1] < 0 {
        0.5
    } else if face.dir[2] != 0 {
        0.8
    } else {
        0.6
    }
}

pub fn fluid_height(level: u8) -> f32 {
    let clamped = level.min(8);
    let surface = if clamped == 0 || clamped == 8 {
        8
    } else {
        8 - clamped
    };
    surface as f32 / 9.0
}

#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 3],
}

#[derive(Default)]
pub struct MeshBuffers {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
}

impl MeshBuffers {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

pub struct BuiltChunk {
    pub buckets: [MeshBuffers; BUCKET_COUNT],
}

impl Default for BuiltChunk {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| MeshBuffers::default()),
        }
    }
}

pub struct ChunkData {
    pub sections: Vec<ChunkSection>,
    section_index: HashMap<i32, usize>,
    pub tints: Option<ChunkTints>,
    pub max_section_y: i32,
}

impl ChunkData {
    pub fn from_decoded(decoded: DecodedVoxels) -> Self {
        let mut section_index = HashMap::with_capacity(decoded.sections.len());
        let mut max_section_y = i32::MIN;
        for (i, section) in decoded.sections.iter().enumerate() {
            let sy = section.y as i32;
            section_index.insert(sy, i);
            if sy > max_section_y {
                max_section_y = sy;
            }
        }
        if max_section_y == i32::MIN {
            max_section_y = 0;
        }
        Self {
            sections: decoded.sections,
            section_index,
            tints: decoded.tints,
            max_section_y,
        }
    }

    pub fn section(&self, y: i32) -> Option<&ChunkSection> {
        self.section_index
            .get(&y)
            .and_then(|&index| self.sections.get(index))
    }

    fn entry_local(&self, lx: usize, y: i32, lz: usize) -> &PaletteEntry {
        let Some(section) = self.section(y >> 4) else {
            return &AIR;
        };
        let index = (((y & 15) as usize) << 8) | (lz << 4) | lx;
        section
            .indices
            .get(index)
            .and_then(|&slot| section.palette.get(slot as usize))
            .unwrap_or(&AIR)
    }
}

pub struct WorldView<'a> {
    pub chunks: &'a HashMap<ChunkPos, ChunkData>,
    pub atlas_textures: Option<&'a HashMap<String, UvRect>>,
    pub degraded: bool,
    pub block_models: Option<&'a DecodedBlockModels>,
    pub baked_sky_factor: f32,
}

impl<'a> WorldView<'a> {
    fn chunk(&self, x: i32, z: i32) -> Option<&'a ChunkData> {
        self.chunks.get(&ChunkPos {
            x: x >> 4,
            z: z >> 4,
        })
    }

    /// `None` = chunk unknown (not loaded yet); section absent in a known
    /// chunk = air, like the game.
    pub fn entry_at(&self, x: i32, y: i32, z: i32) -> Option<&PaletteEntry> {
        let chunk = self.chunk(x, z)?;
        let lx = (x & 15) as usize;
        let lz = (z & 15) as usize;
        Some(chunk.entry_local(lx, y, lz))
    }

    pub fn light_at(&self, x: i32, y: i32, z: i32) -> u8 {
        if y > 319 {
            return 0xf0;
        }
        if y < -64 {
            return 0;
        }
        let Some(chunk) = self.chunk(x, z) else {
            return 0;
        };
        let section_y = y >> 4;
        let Some(section) = chunk.section(section_y) else {
            return if section_y > chunk.max_section_y { 0xf0 } else { 0 };
        };
        let index =
            (((y & 15) as usize) << 8) | (((z & 15) as usize) << 4) | ((x & 15) as usize);
        section.light.get(index).copied().unwrap_or(0)
    }

    fn resolve_face(&self, block: &str, face: BlockFace) -> Option<(UvRect, bool)> {
        match self.atlas_textures {
            Some(textures) => face_rect(textures, block, face),
            None if self.degraded => Some((NO_ATLAS_RECT, false)),
            None => None,
        }
    }

    fn block_model_geos(
        &self,
        entry: &PaletteEntry,
        cache: &mut HashMap<(String, String), Option<Vec<usize>>>,
    ) -> Option<Vec<usize>> {
        let models = self.block_models?;
        if self.atlas_textures.is_none() {
            return None;
        }
        let key = (entry.block.clone(), entry.props.clone());
        if let Some(cached) = cache.get(&key) {
            return cached.clone();
        }
        let props = parse_props(&entry.props);
        let geos = resolve_model_geometries(models, &entry.block, &props);
        cache.insert(key, geos.clone());
        geos
    }
}

fn rgb_to_u32(rgb: [u8; 3]) -> u32 {
    ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | (rgb[2] as u32)
}

fn srgb_channel_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

struct ColorCache {
    cache: HashMap<u32, [f32; 3]>,
}

impl ColorCache {
    fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    fn linear(&mut self, hex: u32) -> [f32; 3] {
        if let Some(&cached) = self.cache.get(&hex) {
            return cached;
        }
        let color = [
            srgb_channel_to_linear(((hex >> 16) & 0xff) as u8),
            srgb_channel_to_linear(((hex >> 8) & 0xff) as u8),
            srgb_channel_to_linear((hex & 0xff) as u8),
        ];
        self.cache.insert(hex, color);
        color
    }
}

fn tint_kind(block: &str) -> Option<&'static str> {
    match block {
        "grass_block" | "lily_pad" | "sugar_cane" => Some("grass"),
        "oak_leaves" | "jungle_leaves" | "acacia_leaves" | "dark_oak_leaves" | "mangrove_leaves"
        | "vine" => Some("foliage"),
        _ => None,
    }
}

fn fixed_block_tint(block: &str) -> Option<u32> {
    match block {
        "spruce_leaves" => Some(0x619961),
        "birch_leaves" => Some(0x80a755),
        "redstone_wire" => Some(0xff0000),
        _ => None,
    }
}

fn grass_tint_at(column: usize, tints: Option<&ChunkTints>) -> u32 {
    tints
        .and_then(|t| t.grass.get(column).map(|c| rgb_to_u32(*c)))
        .unwrap_or(GRASS_TINT)
}

fn foliage_tint_at(column: usize, tints: Option<&ChunkTints>) -> u32 {
    tints
        .and_then(|t| t.foliage.get(column).map(|c| rgb_to_u32(*c)))
        .unwrap_or(FOLIAGE_TINT)
}

fn water_tint_at(column: usize, tints: Option<&ChunkTints>) -> u32 {
    tints
        .and_then(|t| t.water.get(column).map(|c| rgb_to_u32(*c)))
        .unwrap_or(WATER_TINT)
}

fn face_tint(block: &str, kind: FaceKind, column: usize, tints: Option<&ChunkTints>) -> u32 {
    match tint_kind(block) {
        Some("grass") => {
            if block == "grass_block" && kind != FaceKind::Top {
                0xffffff
            } else {
                grass_tint_at(column, tints)
            }
        }
        Some("foliage") => foliage_tint_at(column, tints),
        _ => fixed_block_tint(block).unwrap_or(0xffffff),
    }
}

fn model_face_tint(block: &str, column: usize, tints: Option<&ChunkTints>) -> u32 {
    match tint_kind(block) {
        Some("grass") => grass_tint_at(column, tints),
        Some("foliage") => foliage_tint_at(column, tints),
        _ => fixed_block_tint(block).unwrap_or_else(|| grass_tint_at(column, tints)),
    }
}

pub fn light_curve(level: f32) -> f32 {
    let f = level / 15.0;
    f / (4.0 - 3.0 * f)
}

#[derive(Debug, Clone)]
struct FaceRender {
    uv: [[f32; 2]; 4],
    known: bool,
}

fn face_render(
    world: &WorldView,
    cache: &mut HashMap<(String, u8), Option<FaceRender>>,
    face_cache: &mut HashMap<(String, BlockFace), Option<(UvRect, bool)>>,
    block: &str,
    face_index: usize,
    require_known: bool,
) -> Option<FaceRender> {
    if let Some(cached) = cache.get(&(block.to_string(), face_index as u8)) {
        if !require_known || cached.as_ref().map(|r| r.known).unwrap_or(false) {
            return cached.clone();
        }
    }
    let face = &FACES[face_index];
    let block_face = face.kind.block_face();
    let resolved = if let Some(cached) = face_cache.get(&(block.to_string(), block_face)) {
        *cached
    } else {
        let resolved = world.resolve_face(block, block_face);
        face_cache.insert((block.to_string(), block_face), resolved);
        resolved
    };
    let result = match resolved {
        Some((rect, known)) if !require_known || known => {
            let mut uv = [[0.0f32; 2]; 4];
            for i in 0..4 {
                uv[i][0] = rect.u0 + face.uv[i][0] * (rect.u1 - rect.u0);
                uv[i][1] = rect.v0 + face.uv[i][1] * (rect.v1 - rect.v0);
            }
            Some(FaceRender { uv, known })
        }
        _ => None,
    };
    if !require_known {
        cache.insert((block.to_string(), face_index as u8), result.clone());
    }
    result
}

fn corner_brightness(
    world: &WorldView,
    face: &FaceDef,
    corner: &[f32; 3],
    x: i32,
    y: i32,
    z: i32,
) -> f32 {
    let mut axes = [0usize; 2];
    let mut found = 0;
    for (axis, dir) in face.dir.iter().enumerate() {
        if *dir == 0 {
            axes[found] = axis;
            found += 1;
        }
    }
    let sign0 = if corner[axes[0]] >= 0.5 { 1 } else { -1 };
    let sign1 = if corner[axes[1]] >= 0.5 { 1 } else { -1 };
    let mut o0 = [0i32; 3];
    o0[axes[0]] = sign0;
    let mut o1 = [0i32; 3];
    o1[axes[1]] = sign1;
    let bx = x + face.dir[0];
    let by = y + face.dir[1];
    let bz = z + face.dir[2];
    let samples = [
        (bx, by, bz),
        (bx + o0[0], by + o0[1], bz + o0[2]),
        (bx + o1[0], by + o1[1], bz + o1[2]),
        (
            bx + o0[0] + o1[0],
            by + o0[1] + o1[1],
            bz + o0[2] + o1[2],
        ),
    ];
    let mut block = 0i32;
    let mut sky = 0i32;
    for (sx, sy, sz) in samples {
        let value = world.light_at(sx, sy, sz);
        block += (value & 15) as i32;
        sky += (value >> 4) as i32;
    }
    light_curve(
        ((block >> 2) as f32).max((sky >> 2) as f32 * world.baked_sky_factor),
    )
}

fn face_corner_brightness(
    world: &WorldView,
    face_index: usize,
    x: i32,
    y: i32,
    z: i32,
) -> [f32; 4] {
    let face = &FACES[face_index];
    [
        corner_brightness(world, face, &face.corners[0], x, y, z),
        corner_brightness(world, face, &face.corners[1], x, y, z),
        corner_brightness(world, face, &face.corners[2], x, y, z),
        corner_brightness(world, face, &face.corners[3], x, y, z),
    ]
}

#[allow(clippy::too_many_arguments)]
fn push_quad_flat(
    buffers: &mut MeshBuffers,
    face_index: usize,
    x: i32,
    y: i32,
    z: i32,
    low: f32,
    high: f32,
    uv: [[f32; 2]; 4],
    r: f32,
    g: f32,
    b: f32,
    light: [f32; 4],
    offset: f32,
) {
    let face = &FACES[face_index];
    let shade = face_shade(face);
    let ox = face.dir[0] as f32 * offset;
    let oy = face.dir[1] as f32 * offset;
    let oz = face.dir[2] as f32 * offset;
    let base = buffers.vertices.len() as u32;
    for i in 0..4 {
        let corner = &face.corners[i];
        let vy = if corner[1] == 1.0 { high } else { low };
        let brightness = light[i] * shade;
        buffers.vertices.push(MeshVertex {
            position: [
                x as f32 + corner[0] + ox,
                y as f32 + vy + oy,
                z as f32 + corner[2] + oz,
            ],
            uv: uv[i],
            color: [r * brightness, g * brightness, b * brightness],
        });
    }
    buffers.indices.extend_from_slice(&[
        base,
        base + 1,
        base + 2,
        base,
        base + 2,
        base + 3,
    ]);
}

fn fluid_flow_vector(world: &WorldView, x: i32, y: i32, z: i32, entry: &PaletteEntry) -> [f32; 3] {
    if entry.level >= 8 {
        return [0.0, -1.0, 0.0];
    }
    let own = fluid_height(entry.level);
    let mut fx = 0.0f32;
    let mut fz = 0.0f32;
    for [dx, dz] in HORIZONTAL_NEIGHBORS {
        let Some(neighbor) = world.entry_at(x + dx, y, z + dz) else {
            continue;
        };
        let mut neighbor_height = 0.0f32;
        if (neighbor.flags & VOXEL_FLAG_FLUID) != 0 && neighbor.block == entry.block {
            neighbor_height = fluid_height(neighbor.level);
        }
        fx += dx as f32 * (neighbor_height - own);
        fz += dz as f32 * (neighbor_height - own);
    }
    if fx.abs() < 1e-4 && fz.abs() < 1e-4 {
        let below = world.entry_at(x, y - 1, z);
        let below_same = below
            .map(|b| (b.flags & VOXEL_FLAG_FLUID) != 0 && b.block == entry.block)
            .unwrap_or(false);
        return if below.is_none() || !below_same {
            [0.0, -1.0, 0.0]
        } else {
            [0.0, 0.0, 0.0]
        };
    }
    [fx, 0.0, fz]
}

fn flow_rotation(face_index: usize, flow: [f32; 3]) -> usize {
    let face = &FACES[face_index];
    let v_dot = flow[0] * face.v_dir[0] + flow[1] * face.v_dir[1] + flow[2] * face.v_dir[2];
    let u_dot = flow[0] * face.u_dir[0] + flow[1] * face.u_dir[1] + flow[2] * face.u_dir[2];
    let candidates = [v_dot, u_dot, -v_dot, -u_dot];
    let mut best = 0usize;
    for i in 1..4 {
        if candidates[i] > candidates[best] {
            best = i;
        }
    }
    best
}

fn rotated_fluid_uv(face_index: usize, rotation: usize) -> [[f32; 2]; 4] {
    let mut uv = FACES[face_index].uv;
    for _ in 0..rotation {
        for point in &mut uv {
            *point = [1.0 - point[1], point[0]];
        }
    }
    uv
}

#[allow(clippy::too_many_arguments)]
fn mesh_fluid_face(
    world: &WorldView,
    buffers: &mut MeshBuffers,
    colors: &mut ColorCache,
    face_index: usize,
    x: i32,
    y: i32,
    z: i32,
    entry: &PaletteEntry,
    neighbor: Option<&PaletteEntry>,
    flow: Option<[f32; 3]>,
    color: u32,
) {
    let own_height = fluid_height(entry.level);
    let mut low = 0.0f32;
    let high = own_height;
    let same_fluid = neighbor
        .map(|n| (n.flags & VOXEL_FLAG_FLUID) != 0 && n.block == entry.block)
        .unwrap_or(false);
    if same_fluid {
        let neighbor_height = fluid_height(neighbor.unwrap().level);
        if neighbor_height >= own_height - 1e-4 {
            return;
        }
        low = neighbor_height;
    } else if let Some(neighbor) = neighbor {
        if (neighbor.flags & VOXEL_FLAG_RENDER) != 0 && (neighbor.flags & VOXEL_FLAG_OCCLUDES) != 0 {
            return;
        }
    }

    let rotation = flow.map(|f| flow_rotation(face_index, f)).unwrap_or(0);
    let uv = rotated_fluid_uv(face_index, rotation);
    let [r, g, b] = colors.linear(color);
    let light = face_corner_brightness(world, face_index, x, y, z);
    push_quad_flat(
        buffers, face_index, x, y, z, low, high, uv, r, g, b, light, 0.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn mesh_model(
    world: &WorldView,
    buffers: &mut MeshBuffers,
    colors: &mut ColorCache,
    models: &DecodedBlockModels,
    x: i32,
    y: i32,
    z: i32,
    geos: &[usize],
    tint_hex: u32,
) {
    let Some(atlas) = world.atlas_textures else {
        return;
    };
    let [tinted_r, tinted_g, tinted_b] = colors.linear(tint_hex);
    let packed = world.light_at(x, y, z);
    let brightness = light_curve(
        ((packed & 15) as f32).max(((packed >> 4) & 15) as f32 * world.baked_sky_factor),
    );
    for &geo in geos {
        let Some(range) = models.geos.get(geo) else {
            continue;
        };
        for q in range.start..range.start + range.count {
            let cull = models.quads.cull[q];
            if cull >= 0 {
                let dir = FACES[cull as usize].dir;
                let neighbor = world.entry_at(x + dir[0], y + dir[1], z + dir[2]);
                if let Some(neighbor) = neighbor {
                    if (neighbor.flags & VOXEL_FLAG_RENDER) != 0
                        && (neighbor.flags & VOXEL_FLAG_OCCLUDES) != 0
                    {
                        continue;
                    }
                }
            }

            let texture_name = &models.textures[models.quads.tex[q] as usize];
            let Some(rect) = atlas
                .get(texture_name)
                .or_else(|| atlas.get(WHITE_TILE))
                .copied()
            else {
                continue;
            };

            let mut pos = [[0.0f32; 3]; 4];
            for i in 0..4 {
                let p = &models.quads.p[q * 12 + i * 3..q * 12 + i * 3 + 3];
                pos[i] = [
                    x as f32 + p[0] as f32 / 256.0,
                    y as f32 + p[1] as f32 / 256.0,
                    z as f32 + p[2] as f32 / 256.0,
                ];
            }
            let ux = pos[1][0] - pos[0][0];
            let uy = pos[1][1] - pos[0][1];
            let uz = pos[1][2] - pos[0][2];
            let wx = pos[2][0] - pos[0][0];
            let wy = pos[2][1] - pos[0][1];
            let wz = pos[2][2] - pos[0][2];
            let mut nx = uy * wz - uz * wy;
            let mut ny = uz * wx - ux * wz;
            let mut nz = ux * wy - uy * wx;
            let length = (nx * nx + ny * ny + nz * nz).sqrt();
            if length > 1e-8 {
                nx /= length;
                ny /= length;
                nz /= length;
            } else {
                nx = 0.0;
                ny = 1.0;
                nz = 0.0;
            }
            let use_tint = models.quads.tint[q] >= 0;
            let shade = if ny > 0.5 {
                1.0
            } else if ny < -0.5 {
                0.5
            } else if nx.abs() > nz.abs() {
                0.6
            } else {
                0.8
            };
            let lit = brightness * shade;
            let r = (if use_tint { tinted_r } else { 1.0 }) * lit;
            let g = (if use_tint { tinted_g } else { 1.0 }) * lit;
            let b = (if use_tint { tinted_b } else { 1.0 }) * lit;

            let base = buffers.vertices.len() as u32;
            for i in 0..4 {
                let u = models.quads.uv[q * 8 + i * 2] as f32 / 256.0;
                let v = models.quads.uv[q * 8 + i * 2 + 1] as f32 / 256.0;
                buffers.vertices.push(MeshVertex {
                    position: pos[i],
                    uv: [
                        rect.u0 + u * (rect.u1 - rect.u0),
                        rect.v0 + v * (rect.v1 - rect.v0),
                    ],
                    color: [r, g, b],
                });
            }
            buffers.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
        }
    }
}

pub fn build_chunk_mesh(chunk_pos: ChunkPos, world: &WorldView, chunk: &ChunkData) -> BuiltChunk {
    let mut out = BuiltChunk::default();
    let mut colors = ColorCache::new();
    let mut face_cache: HashMap<(String, u8), Option<FaceRender>> = HashMap::new();
    let mut face_rect_cache: HashMap<(String, BlockFace), Option<(UvRect, bool)>> = HashMap::new();
    let mut model_cache: HashMap<(String, String), Option<Vec<usize>>> = HashMap::new();
    let tints = chunk.tints.as_ref();

    for section in &chunk.sections {
        let section_y = section.y as i32;
        for ly in 0..16usize {
            for lz in 0..16usize {
                for lx in 0..16usize {
                    let index = (ly << 8) | (lz << 4) | lx;
                    let Some(&slot) = section.indices.get(index) else {
                        continue;
                    };
                    let Some(entry) = section.palette.get(slot as usize) else {
                        continue;
                    };
                    if (entry.flags & VOXEL_FLAG_RENDER) == 0 {
                        continue;
                    }
                    let x = chunk_pos.x * 16 + lx as i32;
                    let y = section_y * 16 + ly as i32;
                    let z = chunk_pos.z * 16 + lz as i32;
                    let column = (lz << 4) | lx;
                    let is_fluid = (entry.flags & VOXEL_FLAG_FLUID) != 0;

                    if !is_fluid {
                        if let Some(geos) = world.block_model_geos(entry, &mut model_cache) {
                            let models = world.block_models.unwrap();
                            let tint_hex = model_face_tint(&entry.block, column, tints);
                            mesh_model(
                                world,
                                &mut out.buckets[BUCKET_OPAQUE as usize],
                                &mut colors,
                                models,
                                x,
                                y,
                                z,
                                &geos,
                                tint_hex,
                            );
                            continue;
                        }
                    }

                    let fluid_bucket = if is_fluid {
                        match entry.block.as_str() {
                            "water" => {
                                if entry.level == 0 {
                                    BUCKET_WATER_STILL
                                } else {
                                    BUCKET_WATER_FLOW
                                }
                            }
                            "lava" => {
                                if entry.level == 0 {
                                    BUCKET_LAVA_STILL
                                } else {
                                    BUCKET_LAVA_FLOW
                                }
                            }
                            _ => BUCKET_OPAQUE,
                        }
                    } else {
                        BUCKET_OPAQUE
                    };
                    let mut flow: Option<[f32; 3]> = None;
                    let mut flow_needed = is_fluid && entry.level != 0;

                    for f in 0..6usize {
                        let face = &FACES[f];
                        let neighbor = world.entry_at(
                            x + face.dir[0],
                            y + face.dir[1],
                            z + face.dir[2],
                        );
                        if is_fluid {
                            if flow_needed {
                                flow = Some(fluid_flow_vector(world, x, y, z, entry));
                                flow_needed = false;
                            }
                            let color = if entry.block == "water" {
                                water_tint_at(column, tints)
                            } else {
                                0xffffff
                            };
                            mesh_fluid_face(
                                world,
                                &mut out.buckets[fluid_bucket as usize],
                                &mut colors,
                                f,
                                x,
                                y,
                                z,
                                entry,
                                neighbor,
                                flow,
                                color,
                            );
                            continue;
                        }
                        if let Some(neighbor) = neighbor {
                            if (neighbor.flags & VOXEL_FLAG_RENDER) != 0
                                && (neighbor.flags & VOXEL_FLAG_OCCLUDES) != 0
                            {
                                continue;
                            }
                        }
                        let Some(render) = face_render(
                            world,
                            &mut face_cache,
                            &mut face_rect_cache,
                            &entry.block,
                            f,
                            false,
                        ) else {
                            continue;
                        };
                        let color = if render.known {
                            face_tint(&entry.block, face.kind, column, tints)
                        } else {
                            COLOR_UNKNOWN_BLOCK
                        };
                        let [r, g, b] = colors.linear(color);
                        let light = face_corner_brightness(world, f, x, y, z);
                        push_quad_flat(
                            &mut out.buckets[BUCKET_OPAQUE as usize],
                            f,
                            x,
                            y,
                            z,
                            0.0,
                            1.0,
                            render.uv,
                            r,
                            g,
                            b,
                            light,
                            0.0,
                        );
                        if entry.block == "grass_block" && face.kind == FaceKind::Side {
                            if let Some(overlay) = face_render(
                                world,
                                &mut face_cache,
                                &mut face_rect_cache,
                                GRASS_SIDE_OVERLAY,
                                f,
                                true,
                            ) {
                                let [or, og, ob] =
                                    colors.linear(grass_tint_at(column, tints));
                                push_quad_flat(
                                    &mut out.buckets[BUCKET_OPAQUE as usize],
                                    f,
                                    x,
                                    y,
                                    z,
                                    0.0,
                                    1.0,
                                    overlay.uv,
                                    or,
                                    og,
                                    ob,
                                    light,
                                    GRASS_SIDE_OVERLAY_OFFSET,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// `true` if the border column of the chunk against `(dx, dz)` has any
/// renderable block (a neighbor's mesh only changes if it does).
pub fn chunk_border_has_content(chunk: &ChunkData, dx: i32, dz: i32) -> bool {
    for section in &chunk.sections {
        for a in 0..16usize {
            let lx = if dx < 0 {
                0
            } else if dx > 0 {
                15
            } else {
                a
            };
            let lz = if dz < 0 {
                0
            } else if dz > 0 {
                15
            } else {
                a
            };
            for ly in 0..16usize {
                let index = (ly << 8) | (lz << 4) | lx;
                if let Some(&slot) = section.indices.get(index) {
                    if let Some(entry) = section.palette.get(slot as usize) {
                        if (entry.flags & VOXEL_FLAG_RENDER) != 0 {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/* ---------- picking + surface scan ---------- */

#[derive(Debug, Clone, Copy)]
pub struct PickedBlock {
    pub pos: BlockPos,
    #[allow(dead_code)]
    pub normal: [i32; 3],
}

/// Entry lookup over the viewer's decoded chunk map (`None` = chunk unknown).
pub fn entry_at_chunks(
    chunks: &HashMap<ChunkPos, ChunkData>,
    x: i32,
    y: i32,
    z: i32,
) -> Option<&PaletteEntry> {
    let chunk = chunks.get(&ChunkPos {
        x: x >> 4,
        z: z >> 4,
    })?;
    Some(chunk.entry_local((x & 15) as usize, y, (z & 15) as usize))
}

/// Voxel DDA (Amanatides & Woo) over the decoded chunks; unknown columns are
/// skipped instead of aborting (mirrors the legacy `pickBlock`).
pub fn pick_block(
    chunks: &HashMap<ChunkPos, ChunkData>,
    origin: [f32; 3],
    direction: [f32; 3],
) -> Option<PickedBlock> {
    let len = (direction[0] * direction[0]
        + direction[1] * direction[1]
        + direction[2] * direction[2])
        .sqrt();
    if len < 1e-8 {
        return None;
    }
    let dir = [direction[0] / len, direction[1] / len, direction[2] / len];
    let world = WorldView {
        chunks,
        atlas_textures: None,
        degraded: true,
        block_models: None,
        baked_sky_factor: 1.0,
    };
    let mut x = origin[0].floor() as i32;
    let mut y = origin[1].floor() as i32;
    let mut z = origin[2].floor() as i32;
    let step_x = if dir[0] > 0.0 {
        1
    } else if dir[0] < 0.0 {
        -1
    } else {
        0
    };
    let step_y = if dir[1] > 0.0 {
        1
    } else if dir[1] < 0.0 {
        -1
    } else {
        0
    };
    let step_z = if dir[2] > 0.0 {
        1
    } else if dir[2] < 0.0 {
        -1
    } else {
        0
    };
    let delta_x = if step_x != 0 {
        (1.0 / dir[0]).abs()
    } else {
        f32::INFINITY
    };
    let delta_y = if step_y != 0 {
        (1.0 / dir[1]).abs()
    } else {
        f32::INFINITY
    };
    let delta_z = if step_z != 0 {
        (1.0 / dir[2]).abs()
    } else {
        f32::INFINITY
    };
    let mut max_x = if step_x > 0 {
        (x as f32 + 1.0 - origin[0]) * delta_x
    } else if step_x < 0 {
        (origin[0] - x as f32) * delta_x
    } else {
        f32::INFINITY
    };
    let mut max_y = if step_y > 0 {
        (y as f32 + 1.0 - origin[1]) * delta_y
    } else if step_y < 0 {
        (origin[1] - y as f32) * delta_y
    } else {
        f32::INFINITY
    };
    let mut max_z = if step_z > 0 {
        (z as f32 + 1.0 - origin[2]) * delta_z
    } else if step_z < 0 {
        (origin[2] - z as f32) * delta_z
    } else {
        f32::INFINITY
    };
    let mut normal = [0, 0, 0];
    for _ in 0..RAY_MAX_STEPS {
        if let Some(entry) = world.entry_at(x, y, z) {
            if (entry.flags & VOXEL_FLAG_RENDER) != 0 {
                return Some(PickedBlock {
                    pos: BlockPos { x, y, z },
                    normal,
                });
            }
        }
        if max_x < max_y && max_x < max_z {
            x += step_x;
            max_x += delta_x;
            normal = [-step_x, 0, 0];
        } else if max_y < max_z {
            y += step_y;
            max_y += delta_y;
            normal = [0, -step_y, 0];
        } else {
            z += step_z;
            max_z += delta_z;
            normal = [0, 0, -step_z];
        }
    }
    None
}

/// First renderable block scanning down a column (`surfaceYAt`).
pub fn surface_y_at(chunks: &HashMap<ChunkPos, ChunkData>, x: i32, z: i32) -> Option<i32> {
    let world = WorldView {
        chunks,
        atlas_textures: None,
        degraded: true,
        block_models: None,
        baked_sky_factor: 1.0,
    };
    for y in (-64..=319).rev() {
        if let Some(entry) = world.entry_at(x, y, z) {
            if (entry.flags & VOXEL_FLAG_RENDER) != 0 {
                return Some(y);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use baritone_orchestrator_core::world_cache::ChunkSection;

    fn sample_chunk() -> ChunkData {
        let air = PaletteEntry {
            block: "air".to_string(),
            flags: 0,
            level: 0,
            props: String::new(),
        };
        let stone = PaletteEntry {
            block: "stone".to_string(),
            flags: VOXEL_FLAG_RENDER | VOXEL_FLAG_OCCLUDES,
            level: 0,
            props: String::new(),
        };
        let mut indices = vec![0u16; 4096];
        // A single full layer at ly=0
        for lz in 0..16 {
            for lx in 0..16 {
                indices[(lz << 4) | lx] = 1;
            }
        }
        ChunkData::from_decoded(DecodedVoxels {
            sections: vec![ChunkSection {
                y: 0,
                palette: vec![air, stone],
                indices,
                light: vec![0xf0; 4096],
            }],
            tints: None,
        })
    }

    fn test_textures() -> HashMap<String, UvRect> {
        let white = UvRect {
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
        };
        let mut textures = HashMap::new();
        textures.insert(WHITE_TILE.to_string(), white);
        textures.insert("stone".to_string(), white);
        textures
    }

    #[test]
    fn builds_visible_faces_with_lighting() {
        let mut chunks = HashMap::new();
        chunks.insert(ChunkPos { x: 0, z: 0 }, sample_chunk());
        let textures = test_textures();
        let world = WorldView {
            chunks: &chunks,
            atlas_textures: Some(&textures),
            degraded: false,
            block_models: None,
            baked_sky_factor: 1.0,
        };
        let built = build_chunk_mesh(ChunkPos { x: 0, z: 0 }, &world, &chunks[&ChunkPos { x: 0, z: 0 }]);
        let opaque = &built.buckets[BUCKET_OPAQUE as usize];
        // 256 blocks in one layer: 256 top + 256 bottom + 4*16 outer side
        // faces = 576 visible faces (interior side faces are culled).
        assert_eq!(opaque.vertices.len(), 576 * 4);
        assert_eq!(opaque.indices.len(), 576 * 6);
        // Top faces are brighter than side faces with full sky light.
        assert!(opaque.vertices.iter().any(|v| v.color[0] > 0.9));
        assert!(opaque.vertices.iter().all(|v| v.color[0] <= 1.0));
    }

    #[test]
    fn picks_a_block_along_a_ray() {
        let mut chunks = HashMap::new();
        chunks.insert(ChunkPos { x: 0, z: 0 }, sample_chunk());
        let hit = pick_block(&chunks, [0.5, 5.0, 0.5], [0.0, -1.0, 0.0]).unwrap();
        assert_eq!((hit.pos.x, hit.pos.y, hit.pos.z), (0, 0, 0));
        assert_eq!(hit.normal, [0, 1, 0]);
        assert_eq!(surface_y_at(&chunks, 3, 4), Some(0));
    }

    #[test]
    fn culls_faces_against_neighbor_blocks() {
        let mut chunks = HashMap::new();
        chunks.insert(ChunkPos { x: 0, z: 0 }, sample_chunk());
        let textures = test_textures();
        let world = WorldView {
            chunks: &chunks,
            atlas_textures: Some(&textures),
            degraded: false,
            block_models: None,
            baked_sky_factor: 1.0,
        };
        let built = build_chunk_mesh(ChunkPos { x: 0, z: 0 }, &world, &chunks[&ChunkPos { x: 0, z: 0 }]);
        // Internal faces between the 256 solid blocks are culled: only the
        // top/bottom and the outer boundary sides remain.
        let opaque = &built.buckets[BUCKET_OPAQUE as usize];
        assert_eq!(opaque.vertices.len(), 576 * 4);
        assert!(opaque.vertices.len() < 256 * 6 * 4);
    }
}
