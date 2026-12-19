//! Real Minecraft models for the player and supported mobs, ported from the
//! legacy `player_model.ts` / `entity_models.ts` (ModelPart.Cube geometry/UVs,
//! PartPose pivots/rotations, 20 Hz walk animation and setupAnim formulas).

use crate::mesher::MeshVertex;
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use std::sync::OnceLock;

const PX: f32 = 1.0 / 16.0;
const GROUND_PX: f32 = 24.0;
const PI: f32 = std::f32::consts::PI;
pub const COLOR_PLACEHOLDER: u32 = 0x3a3f47;

#[derive(Clone, Debug)]
pub struct BoxSpec {
    pub tex_offs: [i32; 2],
    pub min: [f32; 3],
    pub size: [f32; 3],
    pub grow: f32,
    pub mirror: bool,
}

fn b(offs: [i32; 2], min: [f32; 3], size: [f32; 3]) -> BoxSpec {
    BoxSpec {
        tex_offs: offs,
        min,
        size,
        grow: 0.0,
        mirror: false,
    }
}
fn bg(offs: [i32; 2], min: [f32; 3], size: [f32; 3], grow: f32) -> BoxSpec {
    BoxSpec {
        grow,
        ..b(offs, min, size)
    }
}
fn bm(offs: [i32; 2], min: [f32; 3], size: [f32; 3]) -> BoxSpec {
    BoxSpec {
        mirror: true,
        ..b(offs, min, size)
    }
}
fn bo(offs: [i32; 2], min: [f32; 3], size: [f32; 3], grow: f32) -> BoxSpec {
    BoxSpec {
        grow,
        ..b(offs, min, size)
    }
}

#[derive(Clone)]
pub struct PartSpec {
    pub name: &'static str,
    pub pivot: [f32; 3],
    pub rot: [f32; 3],
    pub boxes: Vec<BoxSpec>,
    pub children: Vec<PartSpec>,
}

fn part(name: &'static str, pivot: [f32; 3], boxes: Vec<BoxSpec>) -> PartSpec {
    PartSpec {
        name,
        pivot,
        rot: [0.0; 3],
        boxes,
        children: Vec::new(),
    }
}
fn part_rot(name: &'static str, pivot: [f32; 3], rot: [f32; 3], boxes: Vec<BoxSpec>) -> PartSpec {
    PartSpec {
        name,
        pivot,
        rot,
        boxes,
        children: Vec::new(),
    }
}
fn with_children(mut p: PartSpec, children: Vec<PartSpec>) -> PartSpec {
    p.children = children;
    p
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ModelId {
    PlayerWide,
    PlayerSlim,
    Humanoid,
    BabyZombie,
    Skeleton,
    Creeper,
    Spider,
    Cow,
    BabyCow,
    Pig,
    BabyPig,
    Sheep,
    SheepFur,
    BabySheep,
    Chicken,
    BabyChicken,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnimKind {
    Player,
    HumanoidWalk,
    Zombie,
    Quadruped,
    Creeper,
    Spider,
    Chicken,
}

pub struct CompiledBox {
    pub vertices: Vec<MeshVertex>,
}

pub struct CompiledPart {
    pub name: &'static str,
    pub parent: Option<usize>,
    pub root_pivot: Vec3,
    pub child_pivot: Vec3,
    pub base_rot: Vec3,
    pub boxes: Vec<CompiledBox>,
}

pub struct CompiledModel {
    pub anim: AnimKind,
    pub parts: Vec<CompiledPart>,
}

pub fn linear_tint_hex(hex: u32) -> [f32; 3] {
    fn ch(c: u8) -> f32 {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    [
        ch(((hex >> 16) & 0xff) as u8),
        ch(((hex >> 8) & 0xff) as u8),
        ch((hex & 0xff) as u8),
    ]
}

fn build_box_geometry(spec: &BoxSpec, tex_w: f32, tex_h: f32) -> Vec<MeshVertex> {
    let [ox, oy] = [spec.tex_offs[0] as f32, spec.tex_offs[1] as f32];
    let [w, h, d] = spec.size;
    let grow = spec.grow;
    let min_x = spec.min[0] - grow;
    let min_y = spec.min[1] - grow;
    let min_z = spec.min[2] - grow;
    let max_x = spec.min[0] + w + grow;
    let max_y = spec.min[1] + h + grow;
    let max_z = spec.min[2] + d + grow;

    let t0 = [min_x, min_y, min_z];
    let t1 = [max_x, min_y, min_z];
    let t2 = [max_x, max_y, min_z];
    let t3 = [min_x, max_y, min_z];
    let l0 = [min_x, min_y, max_z];
    let l1 = [max_x, min_y, max_z];
    let l2 = [max_x, max_y, max_z];
    let l3 = [min_x, max_y, max_z];

    let u0 = ox;
    let u1 = ox + d;
    let u2 = ox + d + w;
    let u22 = ox + d + 2.0 * w;
    let u3 = ox + w + 2.0 * d;
    let u4 = ox + 2.0 * w + 2.0 * d;
    let v0 = oy;
    let v1 = oy + d;
    let v2 = oy + d + h;

    let face_defs: [([[f32; 3]; 4], [[f32; 2]; 4], [f32; 2]); 6] = [
        // Model minY (geometrically the top after the Y flip): the game's
        // Cube maps this W×D face to the strip right after the D×D corner
        // (u + D .. u + D + W, v .. v + D), not to the unused corner.
        ([l1, l0, t0, t1], [[u2, v0], [u1, v0], [u1, v1], [u2, v1]], [w, d]),
        ([t2, t3, l3, l2], [[u22, v1], [u2, v1], [u2, v0], [u22, v0]], [w, d]),
        ([t0, l0, l3, t3], [[u1, v1], [u0, v1], [u0, v2], [u1, v2]], [d, h]),
        ([t1, t0, t3, t2], [[u2, v1], [u1, v1], [u1, v2], [u2, v2]], [w, h]),
        ([l1, t1, t2, l2], [[u3, v1], [u2, v1], [u2, v2], [u3, v2]], [d, h]),
        ([l0, l1, l2, l3], [[u4, v1], [u3, v1], [u3, v2], [u4, v2]], [w, h]),
    ];

    let mut out = Vec::with_capacity(36);
    for (verts, mut uvs, span) in face_defs {
        if span[0] == 0.0 || span[1] == 0.0 {
            continue;
        }
        if spec.mirror {
            uvs.reverse();
        }
        let p: [Vec3; 4] = [
            Vec3::new(verts[0][0] * PX, -verts[0][1] * PX, -verts[0][2] * PX),
            Vec3::new(verts[1][0] * PX, -verts[1][1] * PX, -verts[1][2] * PX),
            Vec3::new(verts[2][0] * PX, -verts[2][1] * PX, -verts[2][2] * PX),
            Vec3::new(verts[3][0] * PX, -verts[3][1] * PX, -verts[3][2] * PX),
        ];
        let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let shade = 0.62 + 0.38 * (0.5 + 0.5 * normal.y).clamp(0.0, 1.0);
        for i in [0usize, 1, 2, 0, 2, 3] {
            out.push(MeshVertex {
                position: p[i].to_array(),
                uv: [uvs[i][0] / tex_w, uvs[i][1] / tex_h],
                color: [shade, shade, shade],
            });
        }
    }
    out
}

fn compile_part(
    spec: &PartSpec,
    parent: Option<usize>,
    tex_size: [f32; 2],
    out: &mut Vec<CompiledPart>,
) {
    let index = out.len();
    let root_pivot = Vec3::new(
        spec.pivot[0] * PX,
        (GROUND_PX - spec.pivot[1]) * PX,
        -spec.pivot[2] * PX,
    );
    let child_pivot = Vec3::new(spec.pivot[0] * PX, -spec.pivot[1] * PX, -spec.pivot[2] * PX);
    let base_rot = Vec3::new(spec.rot[0], -spec.rot[1], -spec.rot[2]);
    let boxes = spec
        .boxes
        .iter()
        .map(|box_spec| CompiledBox {
            vertices: build_box_geometry(box_spec, tex_size[0], tex_size[1]),
        })
        .collect();
    out.push(CompiledPart {
        name: spec.name,
        parent,
        root_pivot,
        child_pivot,
        base_rot,
        boxes,
    });
    for child in &spec.children {
        compile_part(child, Some(index), tex_size, out);
    }
}

fn compile(anim: AnimKind, tex_size: [f32; 2], parts: &[PartSpec]) -> CompiledModel {
    let mut compiled = Vec::new();
    for part in parts {
        compile_part(part, None, tex_size, &mut compiled);
    }
    CompiledModel {
        anim,
        parts: compiled,
    }
}

/* ---------- model definitions ---------- */

fn human_hat() -> PartSpec {
    part("hat", [0.0, 0.0, 0.0], vec![bg([32, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], 0.5)])
}

fn humanoid() -> CompiledModel {
    let head = with_children(
        part("head", [0.0, 0.0, 0.0], vec![b([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0])]),
        vec![human_hat()],
    );
    compile(
        AnimKind::Zombie,
        [64.0, 64.0],
        &[
            head,
            part("body", [0.0, 0.0, 0.0], vec![b([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0])]),
            part("right_arm", [-5.0, 2.0, 0.0], vec![b([40, 16], [-3.0, -2.0, -2.0], [4.0, 12.0, 4.0])]),
            part("left_arm", [5.0, 2.0, 0.0], vec![bm([40, 16], [-1.0, -2.0, -2.0], [4.0, 12.0, 4.0])]),
            part("right_leg", [-1.9, 12.0, 0.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("left_leg", [1.9, 12.0, 0.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
        ],
    )
}

fn baby_zombie() -> CompiledModel {
    compile(
        AnimKind::Zombie,
        [64.0, 64.0],
        &[
            part(
                "head",
                [0.0, 15.25, 0.0],
                vec![
                    b([3, 3], [-3.0, -6.25, -3.0], [6.0, 6.0, 6.0]),
                    bg([35, 3], [-3.0, -6.15, -3.0], [6.0, 6.0, 6.0], 0.25),
                ],
            ),
            part("body", [0.0, 17.5, 0.0], vec![b([16, 16], [-2.0, -2.5, -1.0], [4.0, 5.0, 2.0])]),
            part("right_arm", [-3.0, 15.5, 0.0], vec![b([36, 16], [-1.0, -0.5, -1.0], [2.0, 5.0, 2.0])]),
            part("left_arm", [3.0, 15.5, 0.0], vec![b([28, 16], [-1.0, -0.5, -1.0], [2.0, 5.0, 2.0])]),
            part("right_leg", [-1.0, 20.0, 0.0], vec![b([8, 16], [-1.0, 0.0, -1.0], [2.0, 4.0, 2.0])]),
            part("left_leg", [1.0, 20.0, 0.0], vec![b([0, 16], [-1.0, 0.0, -1.0], [2.0, 4.0, 2.0])]),
        ],
    )
}

fn skeleton() -> CompiledModel {
    let head = with_children(
        part("head", [0.0, 0.0, 0.0], vec![b([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0])]),
        vec![human_hat()],
    );
    compile(
        AnimKind::HumanoidWalk,
        [64.0, 32.0],
        &[
            head,
            part("body", [0.0, 0.0, 0.0], vec![b([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0])]),
            part("right_arm", [-5.0, 2.0, 0.0], vec![b([40, 16], [-1.0, -2.0, -1.0], [2.0, 12.0, 2.0])]),
            part("left_arm", [5.0, 2.0, 0.0], vec![bm([40, 16], [-1.0, -2.0, -1.0], [2.0, 12.0, 2.0])]),
            part("right_leg", [-2.0, 12.0, 0.0], vec![b([0, 16], [-1.0, 0.0, -1.0], [2.0, 12.0, 2.0])]),
            part("left_leg", [2.0, 12.0, 0.0], vec![bm([0, 16], [-1.0, 0.0, -1.0], [2.0, 12.0, 2.0])]),
        ],
    )
}

fn creeper() -> CompiledModel {
    compile(
        AnimKind::Creeper,
        [64.0, 32.0],
        &[
            part("head", [0.0, 6.0, 0.0], vec![b([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0])]),
            part("body", [0.0, 6.0, 0.0], vec![b([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0])]),
            part("right_hind_leg", [-2.0, 18.0, 4.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
            part("left_hind_leg", [2.0, 18.0, 4.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
            part("right_front_leg", [-2.0, 18.0, -4.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
            part("left_front_leg", [2.0, 18.0, -4.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
        ],
    )
}

fn spider_leg(angle: f32) -> [f32; 3] {
    [0.0, angle, -angle]
}

fn spider() -> CompiledModel {
    compile(
        AnimKind::Spider,
        [64.0, 32.0],
        &[
            part("head", [0.0, 15.0, -3.0], vec![b([32, 4], [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0])]),
            part("body0", [0.0, 15.0, 0.0], vec![b([0, 0], [-3.0, -3.0, -3.0], [6.0, 6.0, 6.0])]),
            part("body1", [0.0, 15.0, 9.0], vec![b([0, 12], [-5.0, -4.0, -6.0], [10.0, 8.0, 12.0])]),
            part_rot("right_hind_leg", [-4.0, 15.0, 2.0], spider_leg(PI / 4.0), vec![b([18, 0], [-15.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("left_hind_leg", [4.0, 15.0, 2.0], spider_leg(-PI / 4.0), vec![bm([18, 0], [-1.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("right_middle_hind_leg", [-4.0, 15.0, 1.0], [0.0, PI / 8.0, -0.58119464], vec![b([18, 0], [-15.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("left_middle_hind_leg", [4.0, 15.0, 1.0], [0.0, -PI / 8.0, 0.58119464], vec![bm([18, 0], [-1.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("right_middle_front_leg", [-4.0, 15.0, 0.0], [0.0, -PI / 8.0, -0.58119464], vec![b([18, 0], [-15.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("left_middle_front_leg", [4.0, 15.0, 0.0], [0.0, PI / 8.0, 0.58119464], vec![bm([18, 0], [-1.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("right_front_leg", [-4.0, 15.0, -1.0], [0.0, -PI / 4.0, -PI / 4.0], vec![b([18, 0], [-15.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
            part_rot("left_front_leg", [4.0, 15.0, -1.0], [0.0, PI / 4.0, PI / 4.0], vec![bm([18, 0], [-1.0, -1.0, -1.0], [16.0, 2.0, 2.0])]),
        ],
    )
}

fn cow() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [64.0, 64.0],
        &[
            part("head", [0.0, 4.0, -8.0], vec![
                b([0, 0], [-4.0, -4.0, -6.0], [8.0, 8.0, 6.0]),
                b([1, 33], [-3.0, 1.0, -7.0], [6.0, 3.0, 1.0]),
                b([22, 0], [-5.0, -5.0, -5.0], [1.0, 3.0, 1.0]),
                b([22, 0], [4.0, -5.0, -5.0], [1.0, 3.0, 1.0]),
            ]),
            part_rot("body", [0.0, 5.0, 2.0], [PI / 2.0, 0.0, 0.0], vec![
                b([18, 4], [-6.0, -10.0, -7.0], [12.0, 18.0, 10.0]),
                b([52, 0], [-2.0, 2.0, -8.0], [4.0, 6.0, 1.0]),
            ]),
            part("right_hind_leg", [-4.0, 12.0, 7.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("left_hind_leg", [4.0, 12.0, 7.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("right_front_leg", [-4.0, 12.0, -5.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("left_front_leg", [4.0, 12.0, -5.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
        ],
    )
}

fn baby_cow() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [64.0, 64.0],
        &[
            part("head", [0.0, 13.569, -5.1667], vec![
                b([0, 18], [-3.0, -4.569, -4.8333], [6.0, 6.0, 5.0]),
                b([8, 29], [3.0, -5.569, -3.8333], [1.0, 2.0, 1.0]),
                bm([4, 29], [-4.0, -5.569, -3.8333], [1.0, 2.0, 1.0]),
                b([12, 29], [-2.0, -1.569, -5.8333], [4.0, 3.0, 1.0]),
            ]),
            part("body", [3.0, 19.0, -5.0], vec![b([0, 0], [-7.0, -7.0, -1.0], [8.0, 6.0, 12.0])]),
            part("right_front_leg", [-2.5, 18.0, -3.5], vec![b([22, 18], [-1.5, 0.0, -1.5], [3.0, 6.0, 3.0])]),
            part("left_front_leg", [2.5, 18.0, -3.5], vec![b([34, 18], [-1.5, 0.0, -1.5], [3.0, 6.0, 3.0])]),
            part("right_hind_leg", [-2.5, 18.0, 3.5], vec![b([22, 27], [-1.5, 0.0, -1.5], [3.0, 6.0, 3.0])]),
            part("left_hind_leg", [2.5, 18.0, 3.5], vec![b([34, 27], [-1.5, 0.0, -1.5], [3.0, 6.0, 3.0])]),
        ],
    )
}

fn pig() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [64.0, 64.0],
        &[
            part("head", [0.0, 12.0, -6.0], vec![
                b([0, 0], [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0]),
                b([16, 16], [-2.0, 0.0, -9.0], [4.0, 3.0, 1.0]),
            ]),
            part_rot("body", [0.0, 11.0, 2.0], [PI / 2.0, 0.0, 0.0], vec![b([28, 8], [-5.0, -10.0, -7.0], [10.0, 16.0, 8.0])]),
            part("right_hind_leg", [-3.0, 18.0, 7.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
            part("left_hind_leg", [3.0, 18.0, 7.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
            part("right_front_leg", [-3.0, 18.0, -5.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
            part("left_front_leg", [3.0, 18.0, -5.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])]),
        ],
    )
}

fn baby_pig() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [32.0, 32.0],
        &[
            part("body", [0.0, 19.0, 0.5], vec![b([0, 0], [-3.5, -3.0, -4.5], [7.0, 6.0, 9.0])]),
            part("head", [0.0, 19.0, -2.0], vec![
                bg([0, 15], [-3.5, -5.0, -5.0], [7.0, 6.0, 6.0], 0.025),
                bg([6, 27], [-1.5, -1.975, -6.0], [3.0, 2.0, 1.0], 0.015),
            ]),
            part("left_front_leg", [2.5, 22.0, -3.0], vec![b([0, 0], [-1.0, 0.0, -1.0], [2.0, 2.0, 2.0])]),
            part("right_front_leg", [-2.5, 22.0, -3.0], vec![b([23, 0], [-1.0, 0.0, -1.0], [2.0, 2.0, 2.0])]),
            part("left_hind_leg", [2.5, 22.0, 4.0], vec![b([0, 4], [-1.0, 0.0, -1.0], [2.0, 2.0, 2.0])]),
            part("right_hind_leg", [-2.5, 22.0, 4.0], vec![b([23, 4], [-1.0, 0.0, -1.0], [2.0, 2.0, 2.0])]),
        ],
    )
}

fn sheep() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [64.0, 32.0],
        &[
            part("head", [0.0, 6.0, -8.0], vec![b([0, 0], [-3.0, -4.0, -6.0], [6.0, 6.0, 8.0])]),
            part_rot("body", [0.0, 5.0, 2.0], [PI / 2.0, 0.0, 0.0], vec![b([28, 8], [-4.0, -10.0, -7.0], [8.0, 16.0, 6.0])]),
            part("right_hind_leg", [-3.0, 12.0, 7.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("left_hind_leg", [3.0, 12.0, 7.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("right_front_leg", [-3.0, 12.0, -5.0], vec![bm([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
            part("left_front_leg", [3.0, 12.0, -5.0], vec![b([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])]),
        ],
    )
}

fn sheep_fur() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [64.0, 32.0],
        &[
            part("head", [0.0, 6.0, -8.0], vec![bg([0, 0], [-3.0, -4.0, -4.0], [6.0, 6.0, 6.0], 0.6)]),
            part_rot("body", [0.0, 5.0, 2.0], [PI / 2.0, 0.0, 0.0], vec![bg([28, 8], [-4.0, -10.0, -7.0], [8.0, 16.0, 6.0], 1.75)]),
            part("right_hind_leg", [-3.0, 12.0, 7.0], vec![bg([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0], 0.5)]),
            part("left_hind_leg", [3.0, 12.0, 7.0], vec![bg([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0], 0.5)]),
            part("right_front_leg", [-3.0, 12.0, -5.0], vec![bg([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0], 0.5)]),
            part("left_front_leg", [3.0, 12.0, -5.0], vec![bg([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0], 0.5)]),
        ],
    )
}

fn baby_sheep() -> CompiledModel {
    compile(
        AnimKind::Quadruped,
        [64.0, 32.0],
        &[
            part("body", [0.0, 17.0, 0.5], vec![b([0, 10], [-3.0, -2.0, -4.5], [6.0, 4.0, 9.0])]),
            part("head", [0.0, 15.5, -2.5], vec![b([0, 0], [-2.5, -4.5, -3.5], [5.0, 5.0, 5.0])]),
            part("right_hind_leg", [-2.0, 19.0, 3.0], vec![b([0, 23], [-1.0, 0.0, -1.0], [2.0, 5.0, 2.0])]),
            part("left_hind_leg", [2.0, 19.0, 3.0], vec![b([24, 12], [-1.0, 0.0, -1.0], [2.0, 5.0, 2.0])]),
            part("right_front_leg", [-2.0, 19.0, -2.0], vec![b([8, 23], [-1.0, 0.0, -1.0], [2.0, 5.0, 2.0])]),
            part("left_front_leg", [2.0, 19.0, -2.0], vec![b([24, 5], [-1.0, 0.0, -1.0], [2.0, 5.0, 2.0])]),
        ],
    )
}

fn chicken() -> CompiledModel {
    let head = with_children(
        part("head", [0.0, 15.0, -4.0], vec![b([0, 0], [-2.0, -6.0, -2.0], [4.0, 6.0, 3.0])]),
        vec![
            part("beak", [0.0, 0.0, 0.0], vec![b([14, 0], [-2.0, -4.0, -4.0], [4.0, 2.0, 2.0])]),
            part("red_thing", [0.0, 0.0, 0.0], vec![b([14, 4], [-1.0, -2.0, -3.0], [2.0, 2.0, 2.0])]),
        ],
    );
    compile(
        AnimKind::Chicken,
        [64.0, 32.0],
        &[
            head,
            part_rot("body", [0.0, 16.0, 0.0], [PI / 2.0, 0.0, 0.0], vec![b([0, 9], [-3.0, -4.0, -3.0], [6.0, 8.0, 6.0])]),
            part("right_leg", [-2.0, 19.0, 1.0], vec![b([26, 0], [-1.0, 0.0, -3.0], [3.0, 5.0, 3.0])]),
            part("left_leg", [1.0, 19.0, 1.0], vec![b([26, 0], [-1.0, 0.0, -3.0], [3.0, 5.0, 3.0])]),
            part("right_wing", [-4.0, 13.0, 0.0], vec![b([24, 13], [0.0, 0.0, -3.0], [1.0, 4.0, 6.0])]),
            part("left_wing", [4.0, 13.0, 0.0], vec![b([24, 13], [-1.0, 0.0, -3.0], [1.0, 4.0, 6.0])]),
        ],
    )
}

fn baby_chicken() -> CompiledModel {
    compile(
        AnimKind::Chicken,
        [16.0, 16.0],
        &[
            part("body", [0.0, 20.25, -1.25], vec![
                b([0, 0], [-2.0, -2.25, -0.75], [4.0, 4.0, 4.0]),
                b([10, 8], [-1.0, -0.25, -1.75], [2.0, 1.0, 1.0]),
            ]),
            part("left_leg", [1.0, 22.0, 0.5], vec![
                b([2, 2], [-0.5, 0.0, 0.0], [1.0, 2.0, 0.0]),
                b([0, 1], [-0.5, 2.0, -1.0], [1.0, 0.0, 1.0]),
            ]),
            part("right_leg", [-1.0, 22.0, 0.5], vec![
                b([0, 2], [-0.5, 0.0, 0.0], [1.0, 2.0, 0.0]),
                b([0, 0], [-0.5, 2.0, -1.0], [1.0, 0.0, 1.0]),
            ]),
            part("right_wing", [2.0, 20.0, 0.0], vec![b([6, 8], [0.0, 0.0, -1.0], [1.0, 0.0, 2.0])]),
            part("left_wing", [-2.0, 20.0, 0.0], vec![b([4, 8], [-1.0, 0.0, -1.0], [1.0, 0.0, 2.0])]),
        ],
    )
}

fn player_parts(slim: bool) -> CompiledModel {
    let arm_width = if slim { 3.0 } else { 4.0 };
    let arm_right_min = if slim { -2.0 } else { -3.0 };
    let arm_left_min = -1.0;
    compile(
        AnimKind::Player,
        [64.0, 64.0],
        &[
            part("head", [0.0, 0.0, 0.0], vec![
                b([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]),
                bo([32, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], 0.5),
            ]),
            part("body", [0.0, 0.0, 0.0], vec![
                b([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0]),
                bo([16, 32], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], 0.25),
            ]),
            part("rightArm", [-5.0, 2.0, 0.0], vec![
                b([40, 16], [arm_right_min, -2.0, -2.0], [arm_width, 12.0, 4.0]),
                bo([40, 32], [arm_right_min, -2.0, -2.0], [arm_width, 12.0, 4.0], 0.25),
            ]),
            part("leftArm", [5.0, 2.0, 0.0], vec![
                b([32, 48], [arm_left_min, -2.0, -2.0], [arm_width, 12.0, 4.0]),
                bo([48, 48], [arm_left_min, -2.0, -2.0], [arm_width, 12.0, 4.0], 0.25),
            ]),
            part("rightLeg", [-1.9, 12.0, 0.0], vec![
                b([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
                bo([0, 32], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], 0.25),
            ]),
            part("leftLeg", [1.9, 12.0, 0.0], vec![
                b([16, 48], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
                bo([0, 48], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], 0.25),
            ]),
        ],
    )
}

static MODELS: OnceLock<HashMap<ModelId, CompiledModel>> = OnceLock::new();

fn library() -> &'static HashMap<ModelId, CompiledModel> {
    MODELS.get_or_init(|| {
        let mut map = HashMap::new();
        map.insert(ModelId::PlayerWide, player_parts(false));
        map.insert(ModelId::PlayerSlim, player_parts(true));
        map.insert(ModelId::Humanoid, humanoid());
        map.insert(ModelId::BabyZombie, baby_zombie());
        map.insert(ModelId::Skeleton, skeleton());
        map.insert(ModelId::Creeper, creeper());
        map.insert(ModelId::Spider, spider());
        map.insert(ModelId::Cow, cow());
        map.insert(ModelId::BabyCow, baby_cow());
        map.insert(ModelId::Pig, pig());
        map.insert(ModelId::BabyPig, baby_pig());
        map.insert(ModelId::Sheep, sheep());
        map.insert(ModelId::SheepFur, sheep_fur());
        map.insert(ModelId::BabySheep, baby_sheep());
        map.insert(ModelId::Chicken, chicken());
        map.insert(ModelId::BabyChicken, baby_chicken());
        map
    })
}

pub fn compiled_model(id: ModelId) -> &'static CompiledModel {
    &library()[&id]
}

/* ---------- mob kind -> model/texture mapping ---------- */

pub struct ResolvedMob {
    pub model: ModelId,
    pub texture: &'static str,
    pub overlay: Option<(ModelId, &'static str)>,
    pub scale: f32,
}

struct MobKindSpec {
    model: ModelId,
    texture: &'static str,
    baby_model: Option<ModelId>,
    baby_texture: Option<&'static str>,
    scale: f32,
    wool: Option<(ModelId, &'static str, Option<ModelId>, Option<&'static str>)>,
}

pub fn resolve_mob(kind: &str, is_baby: bool, has_wool: bool) -> Option<ResolvedMob> {
    let spec = match kind {
        "zombie" => MobKindSpec { model: ModelId::Humanoid, texture: "entity/zombie/zombie.png", baby_model: Some(ModelId::BabyZombie), baby_texture: Some("entity/zombie/zombie_baby.png"), scale: 1.0, wool: None },
        "husk" => MobKindSpec { model: ModelId::Humanoid, texture: "entity/zombie/husk.png", baby_model: Some(ModelId::BabyZombie), baby_texture: Some("entity/zombie/husk_baby.png"), scale: 1.0, wool: None },
        "drowned" => MobKindSpec { model: ModelId::Humanoid, texture: "entity/zombie/drowned.png", baby_model: Some(ModelId::BabyZombie), baby_texture: Some("entity/zombie/drowned_baby.png"), scale: 1.0, wool: None },
        "skeleton" => MobKindSpec { model: ModelId::Skeleton, texture: "entity/skeleton/skeleton.png", baby_model: None, baby_texture: None, scale: 1.0, wool: None },
        "stray" => MobKindSpec { model: ModelId::Skeleton, texture: "entity/skeleton/stray.png", baby_model: None, baby_texture: None, scale: 1.0, wool: None },
        "wither_skeleton" => MobKindSpec { model: ModelId::Skeleton, texture: "entity/skeleton/wither_skeleton.png", baby_model: None, baby_texture: None, scale: 1.0, wool: None },
        "bogged" => MobKindSpec { model: ModelId::Skeleton, texture: "entity/skeleton/bogged.png", baby_model: None, baby_texture: None, scale: 1.0, wool: None },
        "creeper" => MobKindSpec { model: ModelId::Creeper, texture: "entity/creeper/creeper.png", baby_model: None, baby_texture: None, scale: 1.0, wool: None },
        "spider" => MobKindSpec { model: ModelId::Spider, texture: "entity/spider/spider.png", baby_model: None, baby_texture: None, scale: 1.0, wool: None },
        "cave_spider" => MobKindSpec { model: ModelId::Spider, texture: "entity/spider/cave_spider.png", baby_model: None, baby_texture: None, scale: 0.7, wool: None },
        "cow" => MobKindSpec { model: ModelId::Cow, texture: "entity/cow/cow_temperate.png", baby_model: Some(ModelId::BabyCow), baby_texture: Some("entity/cow/cow_temperate_baby.png"), scale: 1.0, wool: None },
        "mooshroom" => MobKindSpec { model: ModelId::Cow, texture: "entity/cow/mooshroom_red.png", baby_model: Some(ModelId::BabyCow), baby_texture: Some("entity/cow/mooshroom_red_baby.png"), scale: 1.0, wool: None },
        "pig" => MobKindSpec { model: ModelId::Pig, texture: "entity/pig/pig_temperate.png", baby_model: Some(ModelId::BabyPig), baby_texture: Some("entity/pig/pig_temperate_baby.png"), scale: 1.0, wool: None },
        "sheep" => MobKindSpec { model: ModelId::Sheep, texture: "entity/sheep/sheep.png", baby_model: Some(ModelId::BabySheep), baby_texture: Some("entity/sheep/sheep_baby.png"), scale: 1.0, wool: Some((ModelId::SheepFur, "entity/sheep/sheep_wool.png", Some(ModelId::BabySheep), Some("entity/sheep/sheep_wool_baby.png"))) },
        "chicken" => MobKindSpec { model: ModelId::Chicken, texture: "entity/chicken/chicken_temperate.png", baby_model: Some(ModelId::BabyChicken), baby_texture: Some("entity/chicken/chicken_temperate_baby.png"), scale: 1.0, wool: None },
        _ => return None,
    };
    let use_baby = is_baby && spec.baby_model.is_some();
    let model = if use_baby { spec.baby_model.unwrap() } else { spec.model };
    let texture = if use_baby {
        spec.baby_texture.unwrap_or(spec.texture)
    } else {
        spec.texture
    };
    let overlay = if has_wool {
        spec.wool.map(|(wool, wool_tex, baby_wool, baby_wool_tex)| {
            if use_baby && baby_wool.is_some() {
                (baby_wool.unwrap(), baby_wool_tex.unwrap_or(wool_tex))
            } else {
                (wool, wool_tex)
            }
        })
    } else {
        None
    };
    Some(ResolvedMob {
        model,
        texture,
        overlay,
        scale: spec.scale,
    })
}

/* ---------- animation ---------- */

#[derive(Clone, Copy, Default)]
pub struct AnimState {
    pub walk_position: f32,
    pub walk_speed: f32,
    pub head_yaw_deg: f32,
    pub pitch_deg: f32,
}

fn find(parts: &[CompiledPart], name: &str) -> Option<usize> {
    parts.iter().position(|p| p.name == name)
}

fn pose(parts: &[CompiledPart], rots: &mut [Vec3], name: &str, x: f32, y: f32, z: f32) {
    if let Some(index) = find(parts, name) {
        rots[index] = Vec3::new(x, -y, -z);
    }
}

fn pose_head(parts: &[CompiledPart], rots: &mut [Vec3], state: &AnimState) {
    pose(
        parts,
        rots,
        "head",
        state.pitch_deg * PI / 180.0,
        state.head_yaw_deg * PI / 180.0,
        0.0,
    );
}

fn pose_delta(parts: &[CompiledPart], rots: &mut [Vec3], name: &str, x: f32, y: f32, z: f32) {
    if let Some(index) = find(parts, name) {
        let base = parts[index].base_rot;
        rots[index] = Vec3::new(base.x + x, base.y - y, base.z - z);
    }
}

pub fn initial_rotations(model: &CompiledModel) -> Vec<Vec3> {
    model.parts.iter().map(|p| p.base_rot).collect()
}

pub fn animate(
    model: &CompiledModel,
    rots: &mut [Vec3],
    state: &AnimState,
    player_pitch_deg: f32,
) {
    let parts = &model.parts;
    match model.anim {
        AnimKind::Player => {
            let phase = state.walk_position * 0.6662;
            let speed = state.walk_speed;
            pose(parts, rots, "rightArm", (phase + PI).cos() * speed, 0.0, 0.0);
            pose(parts, rots, "leftArm", phase.cos() * speed, 0.0, 0.0);
            pose(parts, rots, "rightLeg", phase.cos() * 1.4 * speed, 0.0, 0.0);
            pose(parts, rots, "leftLeg", (phase + PI).cos() * 1.4 * speed, 0.0, 0.0);
            pose(parts, rots, "head", player_pitch_deg.to_radians(), 0.0, 0.0);
        }
        AnimKind::HumanoidWalk => {
            pose_head(parts, rots, state);
            let phase = state.walk_position * 0.6662;
            pose(parts, rots, "right_arm", (phase + PI).cos() * state.walk_speed, 0.0, 0.0);
            pose(parts, rots, "left_arm", phase.cos() * state.walk_speed, 0.0, 0.0);
            pose(parts, rots, "right_leg", phase.cos() * 1.4 * state.walk_speed, 0.0, 0.0);
            pose(parts, rots, "left_leg", (phase + PI).cos() * 1.4 * state.walk_speed, 0.0, 0.0);
        }
        AnimKind::Zombie => {
            pose_head(parts, rots, state);
            let phase = state.walk_position * 0.6662;
            pose(parts, rots, "right_leg", phase.cos() * 1.4 * state.walk_speed, 0.0, 0.0);
            pose(parts, rots, "left_leg", (phase + PI).cos() * 1.4 * state.walk_speed, 0.0, 0.0);
            let drop = -PI / 2.25;
            pose(parts, rots, "right_arm", drop, -0.1, 0.0);
            pose(parts, rots, "left_arm", drop, 0.1, 0.0);
        }
        AnimKind::Quadruped => {
            pose_head(parts, rots, state);
            let phase = state.walk_position * 0.6662;
            let swing = 1.4 * state.walk_speed;
            pose(parts, rots, "right_hind_leg", phase.cos() * swing, 0.0, 0.0);
            pose(parts, rots, "left_hind_leg", (phase + PI).cos() * swing, 0.0, 0.0);
            pose(parts, rots, "right_front_leg", (phase + PI).cos() * swing, 0.0, 0.0);
            pose(parts, rots, "left_front_leg", phase.cos() * swing, 0.0, 0.0);
        }
        AnimKind::Creeper => {
            pose_head(parts, rots, state);
            let phase = state.walk_position * 0.6662;
            let swing = 1.4 * state.walk_speed;
            pose(parts, rots, "left_hind_leg", phase.cos() * swing, 0.0, 0.0);
            pose(parts, rots, "right_hind_leg", (phase + PI).cos() * swing, 0.0, 0.0);
            pose(parts, rots, "left_front_leg", (phase + PI).cos() * swing, 0.0, 0.0);
            pose(parts, rots, "right_front_leg", phase.cos() * swing, 0.0, 0.0);
        }
        AnimKind::Spider => {
            pose_head(parts, rots, state);
            let pos = state.walk_position * 0.6662;
            let speed = state.walk_speed;
            let swing = |offset: f32| -( (pos * 2.0 + offset).cos() * 0.4) * speed;
            let step = |offset: f32| ((pos + offset).sin() * 0.4).abs() * speed;
            let hind = (swing(0.0), step(0.0));
            let middle_hind = (swing(PI), step(PI));
            let middle_front = (swing(PI / 2.0), step(PI / 2.0));
            let front = (swing(PI * 3.0 / 2.0), step(PI * 3.0 / 2.0));
            pose_delta(parts, rots, "right_hind_leg", 0.0, hind.0, hind.1);
            pose_delta(parts, rots, "left_hind_leg", 0.0, -hind.0, -hind.1);
            pose_delta(parts, rots, "right_middle_hind_leg", 0.0, middle_hind.0, middle_hind.1);
            pose_delta(parts, rots, "left_middle_hind_leg", 0.0, -middle_hind.0, -middle_hind.1);
            pose_delta(parts, rots, "right_middle_front_leg", 0.0, middle_front.0, middle_front.1);
            pose_delta(parts, rots, "left_middle_front_leg", 0.0, -middle_front.0, -middle_front.1);
            pose_delta(parts, rots, "right_front_leg", 0.0, front.0, front.1);
            pose_delta(parts, rots, "left_front_leg", 0.0, -front.0, -front.1);
        }
        AnimKind::Chicken => {
            pose_head(parts, rots, state);
            let phase = state.walk_position * 0.6662;
            pose(parts, rots, "right_leg", phase.cos() * 1.4 * state.walk_speed, 0.0, 0.0);
            pose(parts, rots, "left_leg", (phase + PI).cos() * 1.4 * state.walk_speed, 0.0, 0.0);
            pose(parts, rots, "right_wing", 0.0, 0.0, 0.0);
            pose(parts, rots, "left_wing", 0.0, 0.0, 0.0);
        }
    }
}

/* ---------- transforms ---------- */

/// Part world matrices for a compiled model. `root` is the group transform
/// (translation * yaw * scale); rotations are Three-space Euler angles (ZYX).
fn world_matrices(
    model: &CompiledModel,
    rotations: &[Vec3],
    root: Mat4,
) -> Vec<Mat4> {
    let mut worlds = Vec::with_capacity(model.parts.len());
    for (i, part) in model.parts.iter().enumerate() {
        let parent = match part.parent {
            Some(parent_index) => worlds[parent_index],
            None => root,
        };
        let translation = if part.parent.is_some() {
            part.child_pivot
        } else {
            part.root_pivot
        };
        let r = rotations.get(i).copied().unwrap_or(part.base_rot);
        let local_rot = euler_zyx_matrix(r.x, r.y, r.z);
        worlds.push(parent * Mat4::from_translation(translation) * local_rot);
    }
    worlds
}

/// Appends a posed model to a world-space vertex batch: every box face is
/// transformed by its part matrix and tinted (white for normal textures, the
/// real wool color for the sheep fur layer, the neutral placeholder gray
/// when the player skin is absent).
pub fn append_model(
    out: &mut Vec<MeshVertex>,
    model: &CompiledModel,
    rotations: &[Vec3],
    root: Mat4,
    tint: [f32; 3],
) {
    let worlds = world_matrices(model, rotations, root);
    for (part, world) in model.parts.iter().zip(worlds.iter()) {
        for b in &part.boxes {
            for vertex in &b.vertices {
                let pos = world.transform_point3(Vec3::from(vertex.position));
                out.push(MeshVertex {
                    position: [pos.x, pos.y, pos.z],
                    uv: vertex.uv,
                    color: [
                        vertex.color[0] * tint[0],
                        vertex.color[1] * tint[1],
                        vertex.color[2] * tint[2],
                    ],
                });
            }
        }
    }
}

fn euler_zyx_matrix(x: f32, y: f32, z: f32) -> Mat4 {
    // sin_cos returns (sin, cos); Three's makeRotationFromEuler names them
    // a=cos(x), b=sin(x), c=cos(y), d=sin(y), e=cos(z), f=sin(z).
    let (b, a) = x.sin_cos();
    let (d, c) = y.sin_cos();
    let (f, e) = z.sin_cos();
    // Columns from Matrix4.makeRotationFromEuler order 'ZYX'.
    Mat4::from_cols_array(&[
        c * e,
        c * f,
        -d,
        0.0,
        b * e * d - a * f,
        b * f * d + a * e,
        b * c,
        0.0,
        a * e * d + b * f,
        a * f * d - b * e,
        a * c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ])
}

/* ---------- walk cycle ---------- */

#[derive(Default)]
pub struct WalkCycle {
    last_pos: Vec3,
    has_last: bool,
    accumulator: f32,
    pub position: f32,
    pub speed: f32,
}

impl WalkCycle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.position = 0.0;
        self.speed = 0.0;
        self.accumulator = 0.0;
        self.has_last = false;
    }

    pub fn update(&mut self, dt: f32, pos: Vec3) {
        self.accumulator += dt.min(0.1);
        let step = 1.0 / 20.0;
        while self.accumulator >= step {
            self.accumulator -= step;
            if self.has_last {
                let dx = pos.x - self.last_pos.x;
                let dz = pos.z - self.last_pos.z;
                let distance = (dx * dx + dz * dz).sqrt();
                let target = if distance < 0.002 {
                    0.0
                } else {
                    (distance * 4.0).min(1.0)
                };
                self.speed += (target - self.speed) * 0.4;
                if self.speed < 0.005 {
                    self.speed = 0.0;
                }
                self.position += self.speed;
            }
            self.last_pos = pos;
            self.has_last = true;
        }
    }
}

pub fn lerp_angle_deg(current: f32, target: f32, alpha: f32) -> f32 {
    let delta = ((target - current + 540.0) % 360.0) - 180.0;
    current + delta * alpha
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_all_models_with_geometry() {
        for id in [
            ModelId::PlayerWide,
            ModelId::PlayerSlim,
            ModelId::Humanoid,
            ModelId::BabyZombie,
            ModelId::Skeleton,
            ModelId::Creeper,
            ModelId::Spider,
            ModelId::Cow,
            ModelId::BabyCow,
            ModelId::Pig,
            ModelId::BabyPig,
            ModelId::Sheep,
            ModelId::SheepFur,
            ModelId::BabySheep,
            ModelId::Chicken,
            ModelId::BabyChicken,
        ] {
            let model = compiled_model(id);
            assert!(!model.parts.is_empty(), "{id:?}");
            assert!(model.parts.iter().any(|p| !p.boxes.is_empty()), "{id:?}");
            for part in &model.parts {
                for b in &part.boxes {
                    assert_eq!(b.vertices.len() % 6, 0);
                }
            }
        }
    }

    #[test]
    fn player_model_transforms_to_feet_and_head_bounds() {
        let model = compiled_model(ModelId::PlayerWide);
        let rots = initial_rotations(model);
        let root = Mat4::from_translation(Vec3::new(10.0, 64.0, 20.0));
        let mut out = Vec::new();
        append_model(&mut out, model, &rots, root, [1.0, 1.0, 1.0]);
        assert!(!out.is_empty());
        let min_y = out.iter().map(|v| v.position[1]).fold(f32::INFINITY, f32::min);
        let max_y = out.iter().map(|v| v.position[1]).fold(f32::NEG_INFINITY, f32::max);
        // Leg overlays grow 0.25 px below the feet; the hat grows 0.5 px
        // above the 2-block base height (8 px head + 24 px ground offset).
        assert!((min_y - (64.0 - 0.015625)).abs() < 0.001);
        assert!((max_y - (64.0 + 2.03125)).abs() < 0.001);
        assert!(out.iter().all(|v| (0.0..=1.0).contains(&v.uv[0])));
        assert!(out.iter().all(|v| (0.0..=1.0).contains(&v.uv[1])));
    }

    #[test]
    fn head_top_face_uses_the_real_skin_cell() {
        let model = compiled_model(ModelId::PlayerWide);
        let head = model.parts.iter().find(|p| p.name == "head").unwrap();
        let base = &head.boxes[0];
        let top = &base.vertices[..6];
        assert!(top.iter().all(|v| (v.position[1] - 0.5).abs() < 1e-5));
        // Standard 64×64 layout: top of head is x 8..16, y 0..8 (UV 0.125..0.25, 0..0.125).
        assert!(top.iter().all(|v| v.uv[0] >= 0.125 - 1e-4 && v.uv[0] <= 0.25 + 1e-4));
        assert!(top.iter().all(|v| v.uv[1] <= 0.125 + 1e-4));
    }

    #[test]
    fn euler_zero_is_identity_and_yaw_matches_three() {
        let id = euler_zyx_matrix(0.0, 0.0, 0.0);
        let p = id.transform_point3(Vec3::new(1.0, 2.0, 3.0));
        assert!((p - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5);
        // Order 'ZYX': rotation.y maps +Z to (sin(y), 0, cos(y)).
        let rot = euler_zyx_matrix(0.0, std::f32::consts::FRAC_PI_2, 0.0);
        let z = rot.transform_point3(Vec3::new(0.0, 0.0, 1.0));
        assert!((z - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn resolves_mob_kinds_and_babies() {
        assert!(resolve_mob("zombie", false, false).is_some());
        assert_eq!(
            resolve_mob("zombie", true, false).unwrap().model,
            ModelId::BabyZombie
        );
        assert_eq!(
            resolve_mob("cave_spider", false, false).unwrap().scale,
            0.7
        );
        let sheep = resolve_mob("sheep", false, true).unwrap();
        assert!(sheep.overlay.is_some());
        assert!(resolve_mob("sheep", false, false).unwrap().overlay.is_none());
        assert!(resolve_mob("enderman", false, false).is_none());
    }

    #[test]
    fn animation_changes_leg_rotation() {
        let model = compiled_model(ModelId::Cow);
        let mut rots = initial_rotations(model);
        let state = AnimState {
            walk_position: 1.0,
            walk_speed: 1.0,
            head_yaw_deg: 0.0,
            pitch_deg: 0.0,
        };
        animate(model, &mut rots, &state, 0.0);
        let index = model.parts.iter().position(|p| p.name == "right_hind_leg").unwrap();
        assert!(rots[index].x.abs() > 0.01);
    }
}
