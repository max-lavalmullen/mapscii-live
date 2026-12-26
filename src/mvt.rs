use anyhow::{anyhow, Result};
use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::io::Read;

/// Pure-Rust Mapbox Vector Tile v2 (.pbf) decoder (no external protoc needed).

#[derive(Debug, Clone, PartialEq)]
pub enum MvtValue {
    String(String),
    Float(f32),
    Double(f64),
    Int(i64),
    Uint(u64),
    Bool(bool),
}

impl MvtValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            MvtValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            MvtValue::Float(v) => Some(*v as f64),
            MvtValue::Double(v) => Some(*v),
            MvtValue::Int(v) => Some(*v as f64),
            MvtValue::Uint(v) => Some(*v as f64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeomType {
    Unknown,
    Point,
    LineString,
    Polygon,
}

impl GeomType {
    pub fn as_str(&self) -> &'static str {
        match self {
            GeomType::Point => "Point",
            GeomType::LineString => "LineString",
            GeomType::Polygon => "Polygon",
            GeomType::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MvtFeature {
    #[allow(dead_code)]
    pub geom_type: GeomType,
    pub properties: HashMap<String, MvtValue>,
    pub geometry: Vec<Vec<(i32, i32)>>,
}

#[derive(Debug, Clone)]
pub struct MvtLayer {
    pub name: String,
    pub extent: u32,
    pub features: Vec<MvtFeature>,
}

#[derive(Debug, Clone, Default)]
pub struct MvtTile {
    pub layers: HashMap<String, MvtLayer>,
}

pub fn decode_tile(raw: &[u8]) -> Result<MvtTile> {
    if raw.is_empty() {
        return Ok(MvtTile::default());
    }

    let decompressed;
    let data = if raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b {
        let mut decoder = GzDecoder::new(raw);
        let mut buf = Vec::new();
        decoder.read_to_end(&mut buf)?;
        decompressed = buf;
        decompressed.as_slice()
    } else {
        raw
    };

    let mut tile = MvtTile::default();
    let mut r = PbReader::new(data);
    while !r.eof() {
        let (field, wire) = r.read_tag()?;
        if field == 3 && wire == 2 {
            let layer_bytes = r.read_bytes()?;
            let layer = decode_layer(layer_bytes)?;
            tile.layers.insert(layer.name.clone(), layer);
        } else {
            r.skip(wire)?;
        }
    }
    Ok(tile)
}

fn decode_layer(data: &[u8]) -> Result<MvtLayer> {
    let mut name = String::new();
    let mut extent: u32 = 4096;
    let mut keys: Vec<String> = Vec::new();
    let mut values: Vec<MvtValue> = Vec::new();
    let mut raw_features: Vec<&[u8]> = Vec::new();

    let mut r = PbReader::new(data);
    while !r.eof() {
        let (field, wire) = r.read_tag()?;
        match (field, wire) {
            (1, 2) => name = String::from_utf8_lossy(r.read_bytes()?).into_owned(),
            (2, 2) => raw_features.push(r.read_bytes()?),
            (3, 2) => keys.push(String::from_utf8_lossy(r.read_bytes()?).into_owned()),
            (4, 2) => {
                let vb = r.read_bytes()?;
                values.push(decode_value(vb)?);
            }
            (5, 0) => extent = r.read_varint()? as u32,
            _ => r.skip(wire)?,
        }
    }

    let mut features = Vec::with_capacity(raw_features.len());
    for fb in raw_features {
        if let Ok(feat) = decode_feature(fb, &keys, &values) {
            features.push(feat);
        }
    }

    Ok(MvtLayer {
        name,
        extent,
        features,
    })
}

fn decode_value(data: &[u8]) -> Result<MvtValue> {
    let mut r = PbReader::new(data);
    let mut val = MvtValue::String(String::new());
    while !r.eof() {
        let (field, wire) = r.read_tag()?;
        match (field, wire) {
            (1, 2) => val = MvtValue::String(String::from_utf8_lossy(r.read_bytes()?).into_owned()),
            (2, 5) => val = MvtValue::Float(f32::from_le_bytes(r.read_fixed32()?)),
            (3, 1) => val = MvtValue::Double(f64::from_le_bytes(r.read_fixed64()?)),
            (4, 0) => val = MvtValue::Int(r.read_varint()? as i64),
            (5, 0) => val = MvtValue::Uint(r.read_varint()?),
            (6, 0) => val = MvtValue::Int(zigzag64(r.read_varint()?)),
            (7, 0) => val = MvtValue::Bool(r.read_varint()? != 0),
            _ => r.skip(wire)?,
        }
    }
    Ok(val)
}

fn decode_feature(data: &[u8], keys: &[String], values: &[MvtValue]) -> Result<MvtFeature> {
    let mut tags: Vec<u32> = Vec::new();
    let mut geom_type = GeomType::Unknown;
    let mut geom_cmds: Vec<u32> = Vec::new();

    let mut r = PbReader::new(data);
    while !r.eof() {
        let (field, wire) = r.read_tag()?;
        match (field, wire) {
            (2, 2) => {
                let mut pr = PbReader::new(r.read_bytes()?);
                while !pr.eof() {
                    tags.push(pr.read_varint()? as u32);
                }
            }
            (2, 0) => tags.push(r.read_varint()? as u32),
            (3, 0) => {
                geom_type = match r.read_varint()? {
                    1 => GeomType::Point,
                    2 => GeomType::LineString,
                    3 => GeomType::Polygon,
                    _ => GeomType::Unknown,
                };
            }
            (4, 2) => {
                let mut pr = PbReader::new(r.read_bytes()?);
                while !pr.eof() {
                    geom_cmds.push(pr.read_varint()? as u32);
                }
            }
            (4, 0) => geom_cmds.push(r.read_varint()? as u32),
            _ => r.skip(wire)?,
        }
    }

    let mut properties = HashMap::with_capacity(tags.len() / 2 + 1);
    for pair in tags.chunks_exact(2) {
        if let (Some(k), Some(v)) = (keys.get(pair[0] as usize), values.get(pair[1] as usize)) {
            properties.insert(k.clone(), v.clone());
        }
    }
    properties.insert(
        "$type".to_string(),
        MvtValue::String(geom_type.as_str().to_string()),
    );

    let geometry = decode_geometry(&geom_cmds);
    Ok(MvtFeature {
        geom_type,
        properties,
        geometry,
    })
}

fn decode_geometry(cmds: &[u32]) -> Vec<Vec<(i32, i32)>> {
    let mut rings: Vec<Vec<(i32, i32)>> = Vec::new();
    let mut current: Vec<(i32, i32)> = Vec::new();
    let mut cx: i32 = 0;
    let mut cy: i32 = 0;
    let mut i = 0;

    while i < cmds.len() {
        let cmd_int = cmds[i];
        i += 1;
        let cmd_id = cmd_int & 0x7;
        let count = (cmd_int >> 3) as usize;

        match cmd_id {
            1 => {
                // MoveTo
                for _ in 0..count {
                    if i + 1 >= cmds.len() {
                        break;
                    }
                    if !current.is_empty() {
                        rings.push(std::mem::take(&mut current));
                    }
                    cx += zigzag32(cmds[i]);
                    cy += zigzag32(cmds[i + 1]);
                    i += 2;
                    current.push((cx, cy));
                }
            }
            2 => {
                // LineTo
                for _ in 0..count {
                    if i + 1 >= cmds.len() {
                        break;
                    }
                    cx += zigzag32(cmds[i]);
                    cy += zigzag32(cmds[i + 1]);
                    i += 2;
                    current.push((cx, cy));
                }
            }
            7 => {
                // ClosePath
                if let Some(&first) = current.first() {
                    if current.last() != Some(&first) {
                        current.push(first);
                    }
                }
                if !current.is_empty() {
                    rings.push(std::mem::take(&mut current));
                }
            }
            _ => break,
        }
    }

    if !current.is_empty() {
        rings.push(current);
    }
    rings
}

#[inline]
fn zigzag32(n: u32) -> i32 {
    ((n >> 1) as i32) ^ (-((n & 1) as i32))
}

#[inline]
fn zigzag64(n: u64) -> i64 {
    ((n >> 1) as i64) ^ (-((n & 1) as i64))
}

struct PbReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> PbReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn eof(&self) -> bool {
        self.pos >= self.buf.len()
    }

    fn read_varint(&mut self) -> Result<u64> {
        let mut res: u64 = 0;
        let mut shift = 0u32;
        while self.pos < self.buf.len() {
            let b = self.buf[self.pos];
            self.pos += 1;
            res |= ((b & 0x7f) as u64) << shift;
            if (b & 0x80) == 0 {
                return Ok(res);
            }
            shift += 7;
            if shift >= 64 {
                return Err(anyhow!("varint overflow"));
            }
        }
        Err(anyhow!("unexpected EOF reading varint"))
    }

    fn read_tag(&mut self) -> Result<(u32, u8)> {
        let v = self.read_varint()?;
        Ok(((v >> 3) as u32, (v & 0x7) as u8))
    }

    fn read_bytes(&mut self) -> Result<&'a [u8]> {
        let len = self.read_varint()? as usize;
        if self.pos + len > self.buf.len() {
            return Err(anyhow!("unexpected EOF reading bytes"));
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    fn read_fixed32(&mut self) -> Result<[u8; 4]> {
        if self.pos + 4 > self.buf.len() {
            return Err(anyhow!("unexpected EOF reading fixed32"));
        }
        let mut out = [0u8; 4];
        out.copy_from_slice(&self.buf[self.pos..self.pos + 4]);
        self.pos += 4;
        Ok(out)
    }

    fn read_fixed64(&mut self) -> Result<[u8; 8]> {
        if self.pos + 8 > self.buf.len() {
            return Err(anyhow!("unexpected EOF reading fixed64"));
        }
        let mut out = [0u8; 8];
        out.copy_from_slice(&self.buf[self.pos..self.pos + 8]);
        self.pos += 8;
        Ok(out)
    }

    fn skip(&mut self, wire: u8) -> Result<()> {
        match wire {
            0 => {
                self.read_varint()?;
            }
            1 => {
                self.read_fixed64()?;
            }
            2 => {
                self.read_bytes()?;
            }
            5 => {
                self.read_fixed32()?;
            }
            _ => return Err(anyhow!("unsupported protobuf wire type {}", wire)),
        }
        Ok(())
    }
}
