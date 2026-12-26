use crate::canvas::{Canvas, Point};
use crate::geo::{base_zoom, ll2tile, rgb_to_x256, tilesize_at_zoom, LatLon};
use crate::label_buffer::LabelBuffer;
use crate::providers::{LiveLabel, ProviderId, RouteResult};
use crate::styler::{LayerType, Styler};
use crate::tile::{StyledFeature, StyledTile};
use crate::tile_source::TileSource;
use std::collections::HashSet;
use std::sync::Arc;

const POI_MARKER: &str = "◉";
const TILE_PADDING: i32 = 64;

#[derive(Debug, Clone)]
pub struct SearchPin {
    pub name: String,
    pub coord: LatLon,
}

#[derive(Debug, Clone)]
pub struct ActiveRoute {
    pub origin: LatLon,
    pub destination: LatLon,
    pub origin_name: String,
    pub destination_name: String,
    pub result: RouteResult,
}

struct VisibleTile {
    pos_x: f64,
    pos_y: f64,
    zoom: f64,
    data: Arc<StyledTile>,
}

pub struct Renderer {
    pub width: usize,
    pub height: usize,
    canvas: Canvas,
    label_buffer: LabelBuffer,
    styler: Arc<Styler>,
    pub use_braille: bool,
    pub last_draw: bool,
    pub live_labels: Vec<LiveLabel>,
    pub live_provider: ProviderId,
    pub route: Option<ActiveRoute>,
    pub search_pin: Option<SearchPin>,
}

impl Renderer {
    pub fn new(width: usize, height: usize, styler: Arc<Styler>, use_braille: bool) -> Self {
        let canvas = Canvas::new(width, height);
        Self {
            width: canvas.width,
            height: canvas.height,
            canvas,
            label_buffer: LabelBuffer::new(),
            styler,
            use_braille,
            last_draw: false,
            live_labels: Vec::new(),
            live_provider: ProviderId::Osm,
            route: None,
            search_pin: None,
        }
    }

    pub fn set_size(&mut self, width: usize, height: usize) {
        self.canvas = Canvas::new(width, height);
        self.width = self.canvas.width;
        self.height = self.canvas.height;
    }

    pub fn set_styler(&mut self, styler: Arc<Styler>) {
        self.styler = styler;
    }

    pub fn project_lat_lon(&self, pt: LatLon, center: LatLon, zoom: f64, max_tile_zoom: u8) -> Point {
        let z = base_zoom(zoom, max_tile_zoom);
        let tile_size = tilesize_at_zoom(zoom, max_tile_zoom);
        let center_tile = ll2tile(center.lon, center.lat, z);
        let pt_tile = ll2tile(pt.lon, pt.lat, z);

        let grid_size = 2.0_f64.powi(z as i32);
        let mut dx_tiles = pt_tile.x - center_tile.x;
        if dx_tiles > grid_size / 2.0 {
            dx_tiles -= grid_size;
        }
        if dx_tiles < -grid_size / 2.0 {
            dx_tiles += grid_size;
        }

        Point {
            x: (self.width as f64 / 2.0 + dx_tiles * tile_size).floor() as i32,
            y: (self.height as f64 / 2.0 + (pt_tile.y - center_tile.y) * tile_size).floor() as i32,
        }
    }

    pub async fn draw_concurrent(
        &mut self,
        tile_source: &Arc<TileSource>,
        center: LatLon,
        zoom: f64,
        delimiter: &str,
    ) -> String {
        self.label_buffer.clear();
        self.canvas.set_background(self.styler.background_color);
        self.canvas.clear();

        let max_tz = tile_source.max_tile_zoom;
        let specs = self.visible_tile_specs(center, zoom, max_tz);

        let mut join_handles = Vec::with_capacity(specs.len());
        for (z, x, y, pos_x, pos_y) in specs {
            let ts = tile_source.clone();
            join_handles.push(tokio::spawn(async move {
                let data = ts.get_tile(z, x, y).await;
                VisibleTile {
                    pos_x,
                    pos_y,
                    zoom,
                    data,
                }
            }));
        }

        let mut tiles = Vec::with_capacity(join_handles.len());
        for h in join_handles {
            if let Ok(t) = h.await {
                tiles.push(t);
            }
        }

        self.render_scene(&tiles, center, zoom, max_tz, delimiter)
    }

    fn render_scene(
        &mut self,
        tiles: &[VisibleTile],
        center: LatLon,
        zoom: f64,
        max_tz: u8,
        delimiter: &str,
    ) -> String {
        let mut seen: HashSet<String> = HashSet::new();

        self.render_geometry(tiles, zoom, max_tz);
        self.render_route(center, zoom, max_tz);
        self.render_pins(center, zoom, max_tz);
        self.render_live_labels(center, zoom, max_tz, &mut seen);
        self.render_tile_labels(tiles, zoom, max_tz, &mut seen);

        let mut out = String::new();
        if !self.last_draw {
            out.push_str("\x1B[2J");
            self.last_draw = true;
        }
        out.push_str("\x1B[H");
        out.push_str(&self.canvas.frame(self.use_braille, delimiter));
        out
    }

    fn visible_tile_specs(
        &self,
        center: LatLon,
        zoom: f64,
        max_tile_zoom: u8,
    ) -> Vec<(u8, u32, u32, f64, f64)> {
        let z = base_zoom(zoom, max_tile_zoom);
        let center_tile = ll2tile(center.lon, center.lat, z);
        let tile_size = tilesize_at_zoom(zoom, max_tile_zoom);
        let grid_size = 1i64 << z;

        let span_x = ((self.width as f64) / (2.0 * tile_size)).ceil() as i64 + 1;
        let span_y = ((self.height as f64) / (2.0 * tile_size)).ceil() as i64 + 1;

        let cy = center_tile.y.floor() as i64;
        let cx = center_tile.x.floor() as i64;

        let mut specs = Vec::new();
        for y in (cy - span_y)..=(cy + span_y) {
            if y < 0 || y >= grid_size {
                continue;
            }
            for x in (cx - span_x)..=(cx + span_x) {
                let pos_x = self.width as f64 / 2.0 - (center_tile.x - x as f64) * tile_size;
                let pos_y = self.height as f64 / 2.0 - (center_tile.y - y as f64) * tile_size;

                if pos_x + tile_size < 0.0
                    || pos_y + tile_size < 0.0
                    || pos_x > self.width as f64
                    || pos_y > self.height as f64
                {
                    continue;
                }

                let mut tx = x % grid_size;
                if tx < 0 {
                    tx = if z == 0 { 0 } else { tx + grid_size };
                }
                specs.push((z, tx as u32, y as u32, pos_x, pos_y));
            }
        }
        specs
    }

    fn render_geometry(&mut self, tiles: &[VisibleTile], zoom: f64, max_tz: u8) {
        if tiles.is_empty() {
            return;
        }
        let tile_size = tilesize_at_zoom(zoom, max_tz);
        for &layer_id in draw_order(zoom) {
            if is_label_layer(layer_id) {
                continue;
            }
            for tile in tiles {
                let Some(layer) = tile.data.layers.get(layer_id) else {
                    continue;
                };
                let scale = layer.extent / tile_size;
                let min_x = (-tile.pos_x * scale) as i32;
                let min_y = (-tile.pos_y * scale) as i32;
                let max_x = ((self.width as f64 - tile.pos_x) * scale) as i32;
                let max_y = ((self.height as f64 - tile.pos_y) * scale) as i32;

                for feat in &layer.features {
                    if feat.max_x < min_x
                        || feat.min_x > max_x
                        || feat.max_y < min_y
                        || feat.min_y > max_y
                    {
                        continue;
                    }
                    self.draw_geom_feature(tile, feat, scale);
                }
            }
        }
    }

    fn draw_geom_feature(&mut self, tile: &VisibleTile, feat: &StyledFeature, scale: f64) {
        if let Some(minz) = feat.minzoom {
            if tile.zoom < minz {
                return;
            }
        }
        if let Some(maxz) = feat.maxzoom {
            if tile.zoom > maxz {
                return;
            }
        }

        match feat.layer_type {
            LayerType::Line => {
                if let Some(ring) = feat.rings.first() {
                    let pts = self.scale_and_reduce(tile, ring, scale, true);
                    if pts.len() >= 2 {
                        self.canvas.polyline(&pts, feat.color, feat.line_width);
                    }
                }
            }
            LayerType::Fill => {
                let rings: Vec<Vec<Point>> = feat
                    .rings
                    .iter()
                    .map(|r| self.scale_and_reduce(tile, r, scale, false))
                    .collect();
                self.canvas.polygon(&rings, feat.color);
            }
            _ => {}
        }
    }

    fn render_route(&mut self, center: LatLon, zoom: f64, max_tz: u8) {
        let Some(route) = &self.route else {
            return;
        };
        if route.result.geometry.len() < 2 {
            return;
        }
        let mut pts = Vec::with_capacity(route.result.geometry.len());
        let mut last: Option<Point> = None;
        for &ll in &route.result.geometry {
            let p = self.project_lat_lon(ll, center, zoom, max_tz);
            if last == Some(p) {
                continue;
            }
            last = Some(p);
            pts.push(p);
        }
        if pts.len() >= 2 {
            let color = if route.result.is_straight_line_fallback {
                rgb_to_x256(255, 175, 0)
            } else {
                rgb_to_x256(0, 195, 255)
            };
            self.canvas.polyline(&pts, color, 2.0);
        }
    }

    fn render_pins(&mut self, center: LatLon, zoom: f64, max_tz: u8) {
        let pin_origin_color = rgb_to_x256(0, 255, 135);
        let pin_dest_color = rgb_to_x256(255, 85, 85);
        let pin_search_color = rgb_to_x256(255, 255, 0);

        if let Some(route) = self.route.clone() {
            let po = self.project_lat_lon(route.origin, center, zoom, max_tz);
            if self.in_bounds(po) {
                let text = format!("◉ A: {}", truncate_chars(&route.origin_name, 22));
                let x = (po.x - text.chars().count() as i32)
                    .clamp(0, (self.width as i32 - text.chars().count() as i32 * 2).max(0));
                self.label_buffer.write_if_possible(&text, x, po.y, Some(2.0));
                self.canvas.text(&text, x, po.y, pin_origin_color, false);
            }

            let pd = self.project_lat_lon(route.destination, center, zoom, max_tz);
            if self.in_bounds(pd) {
                let text = format!("◉ B: {}", truncate_chars(&route.destination_name, 22));
                let x = (pd.x - text.chars().count() as i32)
                    .clamp(0, (self.width as i32 - text.chars().count() as i32 * 2).max(0));
                self.label_buffer.write_if_possible(&text, x, pd.y, Some(2.0));
                self.canvas.text(&text, x, pd.y, pin_dest_color, false);
            }
        } else if let Some(pin) = self.search_pin.clone() {
            let p = self.project_lat_lon(pin.coord, center, zoom, max_tz);
            if self.in_bounds(p) {
                let text = format!("◉ {}", truncate_chars(&pin.name, 28));
                let x = (p.x - text.chars().count() as i32)
                    .clamp(0, (self.width as i32 - text.chars().count() as i32 * 2).max(0));
                self.label_buffer.write_if_possible(&text, x, p.y, Some(2.0));
                self.canvas.text(&text, x, p.y, pin_search_color, false);
            }
        }
    }

    fn render_live_labels(
        &mut self,
        center: LatLon,
        zoom: f64,
        max_tz: u8,
        seen: &mut HashSet<String>,
    ) {
        if self.live_provider == ProviderId::Osm || self.live_labels.is_empty() {
            return;
        }
        let mut sorted = self.live_labels.clone();
        sorted.sort_by(|a, b| a.rank.partial_cmp(&b.rank).unwrap_or(std::cmp::Ordering::Equal));

        for item in sorted {
            if item.name.is_empty() {
                continue;
            }
            let key = item.name.to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            let pt = self.project_lat_lon(item.coord, center, zoom, max_tz);
            if !self.in_bounds(pt) {
                continue;
            }
            let label = truncate_chars(&item.name, 26);
            let x = pt.x - label.chars().count() as i32;
            let color = live_category_color(&item.category);
            let margin = if item.category == "city" || item.category == "country" {
                6.0
            } else {
                4.0
            };

            if self.label_buffer.write_if_possible(&label, x, pt.y, Some(margin)) {
                self.canvas.text(&label, x, pt.y, color, false);
                seen.insert(key);
            }
        }
    }

    fn render_tile_labels(
        &mut self,
        tiles: &[VisibleTile],
        zoom: f64,
        max_tz: u8,
        seen: &mut HashSet<String>,
    ) {
        if tiles.is_empty() {
            return;
        }
        let tile_size = tilesize_at_zoom(zoom, max_tz);
        let mut items: Vec<(usize, &StyledFeature, f64)> = Vec::new();

        for &layer_id in draw_order(zoom) {
            if !is_label_layer(layer_id) {
                continue;
            }
            for (t_idx, tile) in tiles.iter().enumerate() {
                let Some(layer) = tile.data.layers.get(layer_id) else {
                    continue;
                };
                let scale = layer.extent / tile_size;
                let min_x = (-tile.pos_x * scale) as i32;
                let min_y = (-tile.pos_y * scale) as i32;
                let max_x = ((self.width as f64 - tile.pos_x) * scale) as i32;
                let max_y = ((self.height as f64 - tile.pos_y) * scale) as i32;

                for feat in &layer.features {
                    if feat.max_x < min_x
                        || feat.min_x > max_x
                        || feat.max_y < min_y
                        || feat.min_y > max_y
                    {
                        continue;
                    }
                    items.push((t_idx, feat, scale));
                }
            }
        }

        items.sort_by(|a, b| a.1.sort.partial_cmp(&b.1.sort).unwrap_or(std::cmp::Ordering::Equal));

        for (t_idx, feat, scale) in items {
            let tile = &tiles[t_idx];
            if let Some(minz) = feat.minzoom {
                if tile.zoom < minz {
                    continue;
                }
            }
            if let Some(maxz) = feat.maxzoom {
                if tile.zoom > maxz {
                    continue;
                }
            }
            let Some(text) = &feat.label else {
                continue;
            };
            let seen_key = text.to_lowercase();
            if seen.contains(&seen_key) {
                continue;
            }

            let Some(ring) = feat.rings.first() else {
                continue;
            };
            let pts = self.scale_and_reduce(tile, ring, scale, true);
            let (margin, cluster) = layer_label_opts(&feat.layer);

            let mut placed = false;
            for pt in pts {
                if pt.y < 4 || pt.y >= self.height as i32 - 4 {
                    continue;
                }
                let x = pt.x - text.chars().count() as i32;
                if self.label_buffer.write_if_possible(text, x, pt.y, Some(margin)) {
                    self.canvas.text(text, x, pt.y, feat.color, false);
                    placed = true;
                    break;
                } else if cluster
                    && self
                        .label_buffer
                        .write_if_possible(POI_MARKER, pt.x, pt.y, Some(3.0))
                {
                    self.canvas.text(POI_MARKER, pt.x, pt.y, feat.color, false);
                    placed = true;
                    break;
                }
            }
            if placed {
                seen.insert(seen_key);
            }
        }
    }

    fn scale_and_reduce(
        &self,
        tile: &VisibleTile,
        points: &[(i32, i32)],
        scale: f64,
        filter: bool,
    ) -> Vec<Point> {
        let mut out = Vec::with_capacity(points.len());
        let mut last: Option<Point> = None;
        let mut outside = false;

        let min_x = -TILE_PADDING;
        let min_y = -TILE_PADDING;
        let max_x = self.width as i32 + TILE_PADDING;
        let max_y = self.height as i32 + TILE_PADDING;

        for &(px, py) in points {
            let p = Point {
                x: (tile.pos_x + px as f64 / scale).floor() as i32,
                y: (tile.pos_y + py as f64 / scale).floor() as i32,
            };
            if last == Some(p) {
                continue;
            }
            last = Some(p);

            if filter {
                if p.x < min_x || p.x > max_x || p.y < min_y || p.y > max_y {
                    if outside {
                        continue;
                    }
                    outside = true;
                } else if outside {
                    outside = false;
                    out.push(p);
                }
            }
            out.push(p);
        }

        out
    }

    fn in_bounds(&self, pt: Point) -> bool {
        pt.x >= 0 && pt.x < self.width as i32 && pt.y >= 4 && pt.y < self.height as i32 - 4
    }
}

fn live_category_color(cat: &str) -> u8 {
    match cat {
        "country" => rgb_to_x256(255, 255, 0),
        "state" => rgb_to_x256(221, 221, 136),
        "city" => rgb_to_x256(255, 0, 0),
        "town" => rgb_to_x256(221, 51, 51),
        "neighborhood" => rgb_to_x256(204, 68, 68),
        "transit" => rgb_to_x256(153, 204, 255),
        "airport" => rgb_to_x256(187, 187, 187),
        "park" => rgb_to_x256(136, 221, 102),
        "water" => rgb_to_x256(116, 174, 233),
        "poi" => rgb_to_x256(255, 255, 0),
        _ => rgb_to_x256(255, 238, 0),
    }
}

fn layer_label_opts(layer: &str) -> (f64, bool) {
    match layer {
        "housenumber" | "housenum_label" | "aerodrome_label" => (4.0, false),
        "poi" | "poi_label" => (5.0, true),
        "place" | "place_label" | "state_label" => (5.0, true),
        "transportation_name" => (6.0, false),
        _ => (5.0, false),
    }
}

fn is_label_layer(layer: &str) -> bool {
    matches!(
        layer,
        "place"
            | "water_name"
            | "aerodrome_label"
            | "poi"
            | "transportation_name"
            | "mountain_peak"
            | "housenumber"
            | "country_label"
            | "state_label"
            | "marine_label"
            | "water_label"
            | "place_label"
            | "rail_station_label"
            | "poi_label"
            | "road_label"
            | "housenum_label"
            | "airport_label"
    )
}

fn draw_order(zoom: f64) -> &'static [&'static str] {
    if zoom < 2.5 {
        &[
            "water",
            "boundary",
            "admin",
            "place",
            "water_name",
            "country_label",
            "marine_label",
        ]
    } else {
        &[
            "park",
            "landcover",
            "landuse",
            "water",
            "waterway",
            "aeroway",
            "building",
            "transportation",
            "road",
            "boundary",
            "admin",
            "place",
            "water_name",
            "aerodrome_label",
            "poi",
            "transportation_name",
            "country_label",
            "state_label",
            "marine_label",
            "water_label",
            "place_label",
            "rail_station_label",
            "poi_label",
            "road_label",
            "housenum_label",
        ]
    }
}

fn truncate_chars(s: &str, max_len: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_len {
        s.to_string()
    } else {
        let mut out: String = chars[..max_len.saturating_sub(1)].iter().collect();
        out.push('…');
        out
    }
}
