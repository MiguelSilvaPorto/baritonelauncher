//! Atlas decoding, block icon extraction and the palette block list. The
//! palette is derived from the real atlas texture names while there is no
//! `minecraft-data` block registry — the same honest approximation the old
//! frontend used.

use baritone_orchestrator_core::texture_atlas::{TextureAtlas, UvRect, WHITE_TILE_NAME};
use base64::Engine;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::{BTreeSet, HashMap};

const WHITE_TILE: &str = WHITE_TILE_NAME;

pub struct LoadedAtlas {
    pub rgba: image::RgbaImage,
    pub textures: HashMap<String, UvRect>,
    #[allow(dead_code)]
    pub image_handle: TextureHandle,
    #[allow(dead_code)]
    pub cloud_handle: Option<TextureHandle>,
}

pub fn decode_data_url_png(data_url: &str) -> Result<image::RgbaImage, String> {
    let encoded = data_url
        .split_once(',')
        .map(|(_, rest)| rest)
        .unwrap_or(data_url);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|err| format!("base64 inválido: {err}"))?;
    let img = image::load_from_memory(&bytes).map_err(|err| format!("PNG inválido: {err}"))?;
    Ok(img.to_rgba8())
}

pub fn color_image_from_rgba(img: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    )
}

impl LoadedAtlas {
    pub fn load(ctx: &egui::Context, atlas: TextureAtlas) -> Result<Self, String> {
        let rgba = decode_data_url_png(&atlas.image_data_url)?;
        let image_handle = ctx.load_texture(
            "texture_atlas",
            color_image_from_rgba(&rgba),
            TextureOptions::NEAREST,
        );
        let cloud_handle = atlas.cloud_data_url.as_deref().and_then(|url| {
            decode_data_url_png(url).ok().map(|clouds| {
                ctx.load_texture(
                    "cloud_texture",
                    color_image_from_rgba(&clouds),
                    TextureOptions::NEAREST,
                )
            })
        });
        Ok(Self {
            rgba,
            textures: atlas.textures,
            image_handle,
            cloud_handle,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(dead_code)]
pub enum BlockFace {
    Top,
    Side,
    Bottom,
}

const BOTTOM_TEX_OVERRIDE: [(&str, &str); 3] = [
    ("grass_block", "dirt"),
    ("mycelium", "dirt"),
    ("podzol", "dirt"),
];

const TEXTURE_ALIASES: [(&str, &str); 4] = [
    ("water", "water_still"),
    ("lava", "lava_still"),
    ("fire", "fire_0"),
    ("soul_fire", "soul_fire_0"),
];

fn lookup<'a>(textures: &'a HashMap<String, UvRect>, name: &str) -> Option<&'a UvRect> {
    if let Some(rect) = textures.get(name) {
        return Some(rect);
    }
    TEXTURE_ALIASES
        .iter()
        .find(|(key, _)| *key == name)
        .and_then(|(_, alias)| textures.get(*alias))
}

fn strip_variant_suffix(base: &str) -> Option<&str> {
    for suffix in [
        "_stairs",
        "_slab",
        "_wall",
        "_fence_gate",
        "_fence",
        "_door",
        "_trapdoor",
        "_button",
        "_pressure_plate",
        "_pane",
        "_bars",
        "_carpet",
        "_bed",
        "_candle",
        "_sign",
        "_hanging_sign",
        "_chain",
    ] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            return Some(stripped);
        }
    }
    None
}

/// Resolves the atlas rect for a block face the same way the game-ish
/// heuristic in the viewer does: `{block}_top`/`_side`/`_bottom`, then the bare
/// name, then the base material of stairs/slabs/fences, then the white tile.
/// Returns `(rect, known)`: `known == false` means the block has no real
/// texture and the viewer should render it neutral gray instead of faking one.
pub fn face_rect(
    textures: &HashMap<String, UvRect>,
    block: &str,
    face: BlockFace,
) -> Option<(UvRect, bool)> {
    if textures.is_empty() {
        return None;
    }
    let base = if face == BlockFace::Bottom {
        BOTTOM_TEX_OVERRIDE
            .iter()
            .find(|(name, _)| *name == block)
            .map(|(_, replacement)| *replacement)
            .unwrap_or(block)
    } else {
        block
    };

    let mut candidates: Vec<String> = Vec::new();
    let mut add = |name: String| {
        if !name.is_empty() && !candidates.contains(&name) {
            candidates.push(name);
        }
    };
    match face {
        BlockFace::Top => add(format!("{base}_top")),
        BlockFace::Side => add(format!("{base}_side")),
        BlockFace::Bottom => add(format!("{base}_bottom")),
    }
    add(base.to_string());
    if let Some(stripped) = strip_variant_suffix(base) {
        add(format!("{stripped}_planks"));
        add(stripped.to_string());
        add(format!("{stripped}_block"));
    }

    for candidate in &candidates {
        if let Some(rect) = lookup(textures, candidate) {
            return Some((*rect, true));
        }
    }

    let fallback = textures
        .get(WHITE_TILE)
        .or_else(|| textures.get("dirt"))
        .or_else(|| textures.values().next())?;
    Some((*fallback, false))
}

/// Blocks offered by the palette: base names derived from the real atlas
/// texture names (frames and face suffixes stripped), sorted.
pub fn editable_blocks(textures: &HashMap<String, UvRect>) -> Vec<String> {
    let mut blocks: BTreeSet<String> = BTreeSet::new();
    for name in textures.keys() {
        if is_animation_frame(name) {
            continue;
        }
        if name.starts_with("destroy_stage") || name.starts_with("debug") {
            continue;
        }
        let mut base = name.as_str();
        loop {
            let mut stripped = None;
            for suffix in ["_top", "_side", "_bottom", "_overlay", "_still", "_flow"] {
                if let Some(next) = base.strip_suffix(suffix) {
                    stripped = Some(next);
                    break;
                }
            }
            match stripped {
                Some(next) if next != base => base = next,
                _ => break,
            }
        }
        blocks.insert(base.to_string());
    }
    for skip in ["air", "water", "lava", "fire", "soul_fire"] {
        blocks.remove(skip);
    }
    blocks.into_iter().collect()
}

fn is_animation_frame(name: &str) -> bool {
    let Some(pos) = name.rfind("_f") else {
        return false;
    };
    let suffix = &name[pos + 2..];
    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
}

pub struct PaletteCategory {
    pub id: &'static str,
    pub label: &'static str,
}

pub const PALETTE_CATEGORIES: &[PaletteCategory] = &[
    PaletteCategory { id: "all", label: "Todas" },
    PaletteCategory { id: "terrain", label: "Terreno" },
    PaletteCategory { id: "stone", label: "Pedra" },
    PaletteCategory { id: "wood", label: "Madeira" },
    PaletteCategory { id: "plants", label: "Plantas" },
    PaletteCategory { id: "glass", label: "Vidro" },
    PaletteCategory { id: "wool", label: "Lã" },
    PaletteCategory { id: "metal", label: "Metal" },
    PaletteCategory { id: "other", label: "Outros" },
];

pub fn palette_category_of(block: &str) -> &'static str {
    let rules: &[(&str, &[&str])] = &[
        (
            "terrain",
            &[
                "dirt", "grass", "sand", "gravel", "clay", "mud", "snow", "podzol", "mycelium",
                "moss", "farmland", "path",
            ],
        ),
        (
            "stone",
            &[
                "stone", "cobble", "deepslate", "andesite", "diorite", "granite", "tuff", "basalt",
                "obsidian", "brick", "terracotta", "calcite", "dripstone", "quartz", "prismarine",
                "blackstone",
            ],
        ),
        (
            "wood",
            &["planks", "log", "wood", "stem", "hyphae", "bamboo"],
        ),
        (
            "plants",
            &[
                "leaves", "sapling", "flower", "grass", "fern", "vine", "cactus", "mushroom",
                "wheat", "kelp", "seagrass", "lily", "berry", "azalea", "torchflower", "pitcher",
            ],
        ),
        ("glass", &["glass", "pane"]),
        ("wool", &["wool", "carpet"]),
        (
            "metal",
            &[
                "iron", "gold", "copper", "netherite", "anvil", "chain", "rail", "lantern",
            ],
        ),
    ];
    for (id, needles) in rules {
        if needles.iter().any(|needle| block.contains(needle)) {
            return id;
        }
    }
    "other"
}

/// Renders a 32×32 nearest-neighbor icon (as a `ColorImage`) from the real
/// atlas rect of the block's top face. `None` = no real texture (the palette
/// shows the name without an icon instead of faking one).
#[allow(dead_code)]
pub fn block_icon(atlas: &LoadedAtlas, block: &str) -> Option<ColorImage> {
    let (rect, known) = face_rect(&atlas.textures, block, BlockFace::Top)?;
    if !known {
        return None;
    }
    let width = atlas.rgba.width() as f32;
    let height = atlas.rgba.height() as f32;
    let x0 = (rect.u0 * width).floor() as u32;
    let y0 = (rect.v0 * height).floor() as u32;
    let x1 = (rect.u1 * width).ceil() as u32;
    let y1 = (rect.v1 * height).ceil() as u32;
    let sw = x1.saturating_sub(x0).max(1);
    let sh = y1.saturating_sub(y0).max(1);
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32u32 {
        let sy = y0 + (y * sh / 32).min(sh - 1);
        for x in 0..32u32 {
            let sx = x0 + (x * sw / 32).min(sw - 1);
            let p = atlas.rgba.get_pixel(sx.min(atlas.rgba.width() - 1), sy.min(atlas.rgba.height() - 1));
            pixels.extend_from_slice(&p.0);
        }
    }
    Some(ColorImage::from_rgba_unmultiplied([32, 32], &pixels))
}
