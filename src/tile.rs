use crate::mvt::{decode_tile, MvtValue};
use crate::styler::{LayerType, Styler};
use anyhow::Result;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct StyledFeature {
    pub layer: String,
    pub layer_type: LayerType,
    pub color: u8,
    pub line_width: f64,
    pub minzoom: Option<f64>,
    pub maxzoom: Option<f64>,
    pub label: Option<String>,
    pub sort: f64,
    pub rings: Vec<Vec<(i32, i32)>>,
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

#[derive(Debug, Clone)]
pub struct StyledLayer {
    pub extent: f64,
    pub features: Vec<StyledFeature>,
}

#[derive(Debug, Clone, Default)]
pub struct StyledTile {
    pub layers: HashMap<String, StyledLayer>,
}

impl StyledTile {
    pub fn from_pbf(raw: &[u8], styler: &Styler, lang: &str) -> Result<Self> {
        if raw.is_empty() {
            return Ok(Self::default());
        }
        let mvt = decode_tile(raw)?;
        let mut layers = HashMap::with_capacity(mvt.layers.len());

        for (name, layer) in mvt.layers {
            let mut features = Vec::new();
            for feat in layer.features {
                let Some(style) = styler.get_style_for(&name, &feat.properties) else {
                    continue;
                };

                let sort = feat
                    .properties
                    .get("rank")
                    .or_else(|| feat.properties.get("localrank"))
                    .or_else(|| feat.properties.get("scalerank"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(100.0);

                let label = if style.layer_type == LayerType::Symbol {
                    extract_label(&feat.properties, lang)
                } else {
                    None
                };

                if style.layer_type == LayerType::Fill {
                    if feat.geometry.is_empty() {
                        continue;
                    }
                    let (min_x, max_x, min_y, max_y) = bbox_of_ring(&feat.geometry[0]);
                    features.push(StyledFeature {
                        layer: name.clone(),
                        layer_type: style.layer_type,
                        color: style.color,
                        line_width: style.line_width,
                        minzoom: style.minzoom,
                        maxzoom: style.maxzoom,
                        label,
                        sort,
                        rings: feat.geometry,
                        min_x,
                        max_x,
                        min_y,
                        max_y,
                    });
                } else {
                    for ring in feat.geometry {
                        if ring.is_empty() {
                            continue;
                        }
                        let (min_x, max_x, min_y, max_y) = bbox_of_ring(&ring);
                        features.push(StyledFeature {
                            layer: name.clone(),
                            layer_type: style.layer_type,
                            color: style.color,
                            line_width: style.line_width,
                            minzoom: style.minzoom,
                            maxzoom: style.maxzoom,
                            label: label.clone(),
                            sort,
                            rings: vec![ring],
                            min_x,
                            max_x,
                            min_y,
                            max_y,
                        });
                    }
                }
            }

            layers.insert(
                name,
                StyledLayer {
                    extent: layer.extent.max(1) as f64,
                    features,
                },
            );
        }

        Ok(Self { layers })
    }
}

fn extract_label(props: &HashMap<String, MvtValue>, lang: &str) -> Option<String> {
    let k_colon = format!("name:{}", lang);
    let k_under = format!("name_{}", lang);
    let keys = [
        k_colon.as_str(),
        k_under.as_str(),
        "name:en",
        "name_en",
        "name:latin",
        "name",
        "housenumber",
        "house_num",
    ];
    for k in keys {
        if let Some(s) = props.get(k).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn bbox_of_ring(pts: &[(i32, i32)]) -> (i32, i32, i32, i32) {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for &(x, y) in pts {
        if x < min_x {
            min_x = x;
        }
        if x > max_x {
            max_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if y > max_y {
            max_y = y;
        }
    }
    (min_x, max_x, min_y, max_y)
}
