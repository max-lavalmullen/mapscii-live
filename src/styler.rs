use crate::geo::hex_to_x256;
use crate::mvt::MvtValue;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;

pub const DARK_STYLE_JSON: &str = include_str!("../styles/dark.json");
pub const BRIGHT_STYLE_JSON: &str = include_str!("../styles/bright.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerType {
    Background,
    Fill,
    Line,
    Symbol,
}

#[derive(Debug, Clone)]
pub enum Filter {
    Always,
    All(Vec<Filter>),
    Any(Vec<Filter>),
    None(Vec<Filter>),
    Eq(String, FilterVal),
    Ne(String, FilterVal),
    In(String, Vec<FilterVal>),
    NotIn(String, Vec<FilterVal>),
    Has(String),
    NotHas(String),
    Gt(String, f64),
    Ge(String, f64),
    Lt(String, f64),
    Le(String, f64),
}

#[derive(Debug, Clone)]
pub enum FilterVal {
    Str(String),
    Num(f64),
    Bool(bool),
}

impl Filter {
    pub fn matches(&self, props: &HashMap<String, MvtValue>) -> bool {
        match self {
            Filter::Always => true,
            Filter::All(sub) => sub.iter().all(|f| f.matches(props)),
            Filter::Any(sub) => sub.iter().any(|f| f.matches(props)),
            Filter::None(sub) => sub.iter().all(|f| !f.matches(props)),
            Filter::Eq(k, v) => props.get(k).map(|pv| val_eq(pv, v)).unwrap_or(false),
            Filter::Ne(k, v) => props.get(k).map(|pv| !val_eq(pv, v)).unwrap_or(true),
            Filter::In(k, vals) => props
                .get(k)
                .map(|pv| vals.iter().any(|v| val_eq(pv, v)))
                .unwrap_or(false),
            Filter::NotIn(k, vals) => props
                .get(k)
                .map(|pv| vals.iter().all(|v| !val_eq(pv, v)))
                .unwrap_or(true),
            Filter::Has(k) => props.contains_key(k),
            Filter::NotHas(k) => !props.contains_key(k),
            Filter::Gt(k, n) => props
                .get(k)
                .and_then(|v| v.as_f64())
                .map(|v| v > *n)
                .unwrap_or(false),
            Filter::Ge(k, n) => props
                .get(k)
                .and_then(|v| v.as_f64())
                .map(|v| v >= *n)
                .unwrap_or(false),
            Filter::Lt(k, n) => props
                .get(k)
                .and_then(|v| v.as_f64())
                .map(|v| v < *n)
                .unwrap_or(false),
            Filter::Le(k, n) => props
                .get(k)
                .and_then(|v| v.as_f64())
                .map(|v| v <= *n)
                .unwrap_or(false),
        }
    }
}

fn val_eq(pv: &MvtValue, fv: &FilterVal) -> bool {
    match (pv, fv) {
        (MvtValue::String(a), FilterVal::Str(b)) => a == b,
        (MvtValue::Bool(a), FilterVal::Bool(b)) => a == b,
        (p, FilterVal::Num(b)) => p.as_f64().map(|a| (a - b).abs() < 1e-9).unwrap_or(false),
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct CompiledLayer {
    #[allow(dead_code)]
    pub id: String,
    pub layer_type: LayerType,
    pub color: u8,
    pub line_width: f64,
    pub minzoom: Option<f64>,
    pub maxzoom: Option<f64>,
    pub filter: Filter,
}

#[derive(Debug, Clone)]
pub struct Styler {
    pub name: String,
    pub background_color: u8,
    pub by_source_layer: HashMap<String, Vec<CompiledLayer>>,
}

impl Styler {
    pub fn from_json_str(json_str: &str) -> Result<Self> {
        let mut root: Value = serde_json::from_str(json_str)?;
        let name = root
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("dark")
            .to_string();

        let constants: HashMap<String, Value> = root
            .get("constants")
            .and_then(|v| v.as_object())
            .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();

        if !constants.is_empty() {
            if let Some(layers) = root.get_mut("layers") {
                replace_constants(&constants, layers);
            }
        }

        let mut background_color = hex_to_x256("#000");
        let mut by_source_layer: HashMap<String, Vec<CompiledLayer>> = HashMap::new();

        if let Some(layers) = root.get("layers").and_then(|v| v.as_array()) {
            for layer in layers {
                let id = layer
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let ltype = match layer.get("type").and_then(|v| v.as_str()) {
                    Some("background") => LayerType::Background,
                    Some("fill") => LayerType::Fill,
                    Some("line") => LayerType::Line,
                    Some("symbol") => LayerType::Symbol,
                    _ => continue,
                };

                let paint = layer.get("paint");
                if ltype == LayerType::Background {
                    if let Some(c) = paint
                        .and_then(|p| p.get("background-color"))
                        .and_then(extract_color)
                    {
                        background_color = hex_to_x256(c);
                    }
                    continue;
                }

                let color_str = paint.and_then(|p| {
                    p.get("line-color")
                        .or_else(|| p.get("fill-color"))
                        .or_else(|| p.get("text-color"))
                        .and_then(extract_color)
                });
                let Some(color_hex) = color_str else {
                    continue;
                };

                let line_width = paint
                    .and_then(|p| p.get("line-width"))
                    .and_then(extract_number)
                    .unwrap_or(1.0);

                let source_layer = match layer.get("source-layer").and_then(|v| v.as_str()) {
                    Some(sl) => sl.to_string(),
                    None => continue,
                };

                let filter = layer
                    .get("filter")
                    .map(compile_filter)
                    .unwrap_or(Filter::Always);

                let compiled = CompiledLayer {
                    id,
                    layer_type: ltype,
                    color: hex_to_x256(color_hex),
                    line_width,
                    minzoom: layer.get("minzoom").and_then(|v| v.as_f64()),
                    maxzoom: layer.get("maxzoom").and_then(|v| v.as_f64()),
                    filter,
                };

                by_source_layer
                    .entry(source_layer)
                    .or_default()
                    .push(compiled);
            }
        }

        Ok(Self {
            name,
            background_color,
            by_source_layer,
        })
    }

    pub fn dark() -> Self {
        Self::from_json_str(DARK_STYLE_JSON).expect("embedded dark style must be valid JSON")
    }

    pub fn bright() -> Self {
        Self::from_json_str(BRIGHT_STYLE_JSON).expect("embedded bright style must be valid JSON")
    }

    pub fn get_style_for(
        &self,
        source_layer: &str,
        props: &HashMap<String, MvtValue>,
    ) -> Option<&CompiledLayer> {
        let candidates = self.by_source_layer.get(source_layer)?;
        candidates.iter().find(|l| l.filter.matches(props))
    }
}

fn replace_constants(constants: &HashMap<String, Value>, val: &mut Value) {
    match val {
        Value::String(s) if s.starts_with('@') => {
            if let Some(rep) = constants.get(s.as_str()) {
                *val = rep.clone();
            }
        }
        Value::Array(arr) => {
            for item in arr {
                replace_constants(constants, item);
            }
        }
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                replace_constants(constants, v);
            }
        }
        _ => {}
    }
}

fn extract_color(v: &Value) -> Option<&str> {
    if let Some(s) = v.as_str() {
        return Some(s);
    }
    v.get("stops")
        .and_then(|s| s.as_array())
        .and_then(|arr| arr.first())
        .and_then(|pair| pair.as_array())
        .and_then(|pair| pair.get(1))
        .and_then(|c| c.as_str())
}

fn extract_number(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    v.get("stops")
        .and_then(|s| s.as_array())
        .and_then(|arr| arr.first())
        .and_then(|pair| pair.as_array())
        .and_then(|pair| pair.get(1))
        .and_then(|n| n.as_f64())
}

fn to_filter_val(v: &Value) -> Option<FilterVal> {
    if let Some(s) = v.as_str() {
        Some(FilterVal::Str(s.to_string()))
    } else if let Some(n) = v.as_f64() {
        Some(FilterVal::Num(n))
    } else {
        v.as_bool().map(FilterVal::Bool)
    }
}

fn compile_filter(v: &Value) -> Filter {
    let Some(arr) = v.as_array() else {
        return Filter::Always;
    };
    let Some(op) = arr.first().and_then(|o| o.as_str()) else {
        return Filter::Always;
    };

    match op {
        "all" => Filter::All(arr[1..].iter().map(compile_filter).collect()),
        "any" => Filter::Any(arr[1..].iter().map(compile_filter).collect()),
        "none" => Filter::None(arr[1..].iter().map(compile_filter).collect()),
        "==" if arr.len() >= 3 => {
            if let (Some(k), Some(fv)) = (arr[1].as_str(), to_filter_val(&arr[2])) {
                Filter::Eq(k.to_string(), fv)
            } else {
                Filter::Always
            }
        }
        "!=" if arr.len() >= 3 => {
            if let (Some(k), Some(fv)) = (arr[1].as_str(), to_filter_val(&arr[2])) {
                Filter::Ne(k.to_string(), fv)
            } else {
                Filter::Always
            }
        }
        "in" if arr.len() >= 3 => {
            if let Some(k) = arr[1].as_str() {
                let vals = arr[2..].iter().filter_map(to_filter_val).collect();
                Filter::In(k.to_string(), vals)
            } else {
                Filter::Always
            }
        }
        "!in" if arr.len() >= 3 => {
            if let Some(k) = arr[1].as_str() {
                let vals = arr[2..].iter().filter_map(to_filter_val).collect();
                Filter::NotIn(k.to_string(), vals)
            } else {
                Filter::Always
            }
        }
        "has" if arr.len() >= 2 => arr[1]
            .as_str()
            .map(|k| Filter::Has(k.to_string()))
            .unwrap_or(Filter::Always),
        "!has" if arr.len() >= 2 => arr[1]
            .as_str()
            .map(|k| Filter::NotHas(k.to_string()))
            .unwrap_or(Filter::Always),
        ">" if arr.len() >= 3 => match (arr[1].as_str(), arr[2].as_f64()) {
            (Some(k), Some(n)) => Filter::Gt(k.to_string(), n),
            _ => Filter::Always,
        },
        ">=" if arr.len() >= 3 => match (arr[1].as_str(), arr[2].as_f64()) {
            (Some(k), Some(n)) => Filter::Ge(k.to_string(), n),
            _ => Filter::Always,
        },
        "<" if arr.len() >= 3 => match (arr[1].as_str(), arr[2].as_f64()) {
            (Some(k), Some(n)) => Filter::Lt(k.to_string(), n),
            _ => Filter::Always,
        },
        "<=" if arr.len() >= 3 => match (arr[1].as_str(), arr[2].as_f64()) {
            (Some(k), Some(n)) => Filter::Le(k.to_string(), n),
            _ => Filter::Always,
        },
        _ => Filter::Always,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dark_style_filters() {
        let styler = Styler::dark();
        let mut props = HashMap::new();
        props.insert("admin_level".into(), MvtValue::Int(2));
        props.insert("maritime".into(), MvtValue::Int(0));
        assert_eq!(
            styler.get_style_for("boundary", &props).unwrap().id,
            "boundary_country"
        );

        props.insert("maritime".into(), MvtValue::Int(1));
        assert_eq!(
            styler.get_style_for("boundary", &props).unwrap().id,
            "boundary_country_maritime"
        );
    }
}
