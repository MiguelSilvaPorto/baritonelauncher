//! Decoder + variant matching for the real block models baked by
//! `crates/core/src/block_models.rs` (same binary format `block_models.ts`
//! decoded in the legacy frontend).

use std::collections::HashMap;

pub const MODELS_PAYLOAD_VERSION: u8 = 1;

#[derive(Debug, Clone, Copy)]
pub struct GeoRange {
    pub start: usize,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct BlockModelPart {
    pub when: Vec<u16>,
    pub geo: u16,
}

#[derive(Debug, Clone)]
pub struct BlockModelDef {
    pub multipart: bool,
    pub parts: Vec<BlockModelPart>,
}

pub struct QuadArrays {
    /// 12 i16 per quad: 4 vertices * 3 axes in 1/256 block.
    pub p: Vec<i16>,
    /// 8 u16 per quad: 4 vertices * 2 UVs in 1/256 texture.
    pub uv: Vec<u16>,
    /// texture table index per quad
    pub tex: Vec<u16>,
    /// FACES index that culls the quad, or -1
    pub cull: Vec<i8>,
    /// tint index (-1 = none)
    pub tint: Vec<i8>,
}

pub struct DecodedBlockModels {
    pub textures: Vec<String>,
    pub conditions: Vec<String>,
    pub geos: Vec<GeoRange>,
    pub quads: QuadArrays,
    pub blocks: HashMap<String, BlockModelDef>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "payload de modelos truncado".to_string())?;
        if end > self.bytes.len() {
            return Err("payload de modelos truncado".to_string());
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn i8(&mut self) -> Result<i8, String> {
        Ok(self.u8()? as i8)
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn utf8(&mut self) -> Result<String, String> {
        let length = self.u16()? as usize;
        let bytes = self.take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| "nome UTF-8 inválido no payload".to_string())
    }

    fn string_table(&mut self) -> Result<Vec<String>, String> {
        let count = self.u16()? as usize;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.utf8()?);
        }
        Ok(values)
    }
}

pub fn decode_payload(bytes: &[u8]) -> Result<DecodedBlockModels, String> {
    let mut r = Reader { bytes, pos: 0 };
    let version = r.u8()?;
    if version != MODELS_PAYLOAD_VERSION {
        return Err(format!("versão de modelos desconhecida: {version}"));
    }
    let textures = r.string_table()?;
    let conditions = r.string_table()?;

    let geo_count = r.u16()? as usize;
    let mut counts = Vec::with_capacity(geo_count);
    let mut total_quads = 0usize;
    for _ in 0..geo_count {
        let count = r.u16()? as usize;
        counts.push(count);
        total_quads += count;
    }
    let mut geos = Vec::with_capacity(geo_count);
    let mut start = 0usize;
    for count in counts {
        geos.push(GeoRange { start, count });
        start += count;
    }

    let mut quads = QuadArrays {
        p: Vec::with_capacity(total_quads * 12),
        uv: Vec::with_capacity(total_quads * 8),
        tex: Vec::with_capacity(total_quads),
        cull: Vec::with_capacity(total_quads),
        tint: Vec::with_capacity(total_quads),
    };
    for _ in 0..total_quads {
        for _ in 0..12 {
            quads.p.push(r.i16()?);
        }
        for _ in 0..8 {
            quads.uv.push(r.u16()?);
        }
        quads.tex.push(r.u16()?);
        quads.cull.push(r.i8()?);
        quads.tint.push(r.i8()?);
    }

    let block_count = r.u32()? as usize;
    let mut blocks = HashMap::with_capacity(block_count);
    for _ in 0..block_count {
        let name = r.utf8()?;
        let multipart = r.u8()? == 1;
        let part_count = r.u16()? as usize;
        let mut parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            let when_count = r.u8()? as usize;
            let mut when = Vec::with_capacity(when_count);
            for _ in 0..when_count {
                when.push(r.u16()?);
            }
            let geo = r.u16()?;
            parts.push(BlockModelPart { when, geo });
        }
        blocks.insert(name, BlockModelDef { multipart, parts });
    }

    Ok(DecodedBlockModels {
        textures,
        conditions,
        geos,
        quads,
        blocks,
    })
}

pub fn parse_props(props: &str) -> HashMap<&str, &str> {
    let mut map = HashMap::new();
    for pair in props.split(',') {
        if let Some((key, value)) = pair.split_once('=') {
            if !key.is_empty() {
                map.insert(key, value);
            }
        }
    }
    map
}

fn matches_condition(condition: &str, props: &HashMap<&str, &str>) -> bool {
    for pair in condition.split(',') {
        if pair.is_empty() {
            continue;
        }
        let Some((key, raw_values)) = pair.split_once('=') else {
            continue;
        };
        let Some(actual) = props.get(key) else {
            return false;
        };
        let mut matched = false;
        for term in raw_values.split('|') {
            let negated = term.starts_with('!');
            let expected = if negated { &term[1..] } else { term };
            if (*actual == expected) != negated {
                matched = true;
                break;
            }
        }
        if !matched {
            return false;
        }
    }
    true
}

/// Geometry indices to draw for `(block, blockstate props)`: variants pick the
/// first matching part; multipart applies every matching part. `None` = no
/// baked model (the viewer uses the plain cube path).
pub fn resolve_model_geometries(
    models: &DecodedBlockModels,
    block: &str,
    props: &HashMap<&str, &str>,
) -> Option<Vec<usize>> {
    let def = models.blocks.get(block)?;
    let matches = |part: &BlockModelPart| -> bool {
        part.when.is_empty()
            || part.when.iter().any(|&index| {
                models
                    .conditions
                    .get(index as usize)
                    .map(|condition| matches_condition(condition, props))
                    .unwrap_or(false)
            })
    };
    if !def.multipart {
        return def
            .parts
            .iter()
            .find(|part| matches(part))
            .map(|part| vec![part.geo as usize]);
    }
    let geos: Vec<usize> = def
        .parts
        .iter()
        .filter(|part| matches(part))
        .map(|part| part.geo as usize)
        .collect();
    if geos.is_empty() {
        None
    } else {
        Some(geos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncated_and_unknown_version() {
        assert!(decode_payload(&[]).is_err());
        assert!(decode_payload(&[99]).is_err());
    }

    #[test]
    fn resolves_variants_and_multipart() {
        let conditions = vec![
            "facing=east|west".to_string(),
            "half=!top".to_string(),
        ];
        let mut blocks = HashMap::new();
        blocks.insert(
            "stairs".to_string(),
            BlockModelDef {
                multipart: false,
                parts: vec![
                    BlockModelPart {
                        when: vec![0],
                        geo: 0,
                    },
                    BlockModelPart {
                        when: vec![1],
                        geo: 1,
                    },
                ],
            },
        );
        blocks.insert(
            "wall".to_string(),
            BlockModelDef {
                multipart: true,
                parts: vec![
                    BlockModelPart {
                        when: vec![],
                        geo: 2,
                    },
                    BlockModelPart {
                        when: vec![0],
                        geo: 3,
                    },
                ],
            },
        );
        let models = DecodedBlockModels {
            textures: vec![],
            conditions,
            geos: vec![],
            quads: QuadArrays {
                p: vec![],
                uv: vec![],
                tex: vec![],
                cull: vec![],
                tint: vec![],
            },
            blocks,
        };
        let east = parse_props("facing=east,half=bottom");
        assert_eq!(
            resolve_model_geometries(&models, "stairs", &east),
            Some(vec![0])
        );
        let north = parse_props("facing=north,half=bottom");
        assert_eq!(
            resolve_model_geometries(&models, "stairs", &north),
            Some(vec![1])
        );
        assert_eq!(
            resolve_model_geometries(&models, "wall", &east),
            Some(vec![2, 3])
        );
        assert_eq!(resolve_model_geometries(&models, "unknown", &east), None);
    }
}
