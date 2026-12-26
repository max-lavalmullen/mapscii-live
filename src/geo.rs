use std::f64::consts::PI;

pub const EARTH_RADIUS_M: f64 = 6_371_008.8;
pub const PROJECT_SIZE: f64 = 256.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileCoord {
    pub x: f64,
    pub y: f64,
    pub z: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub north: f64,
    pub south: f64,
    pub east: f64,
    pub west: f64,
}

pub fn clamp(num: f64, min: f64, max: f64) -> f64 {
    num.max(min).min(max)
}

pub fn base_zoom(zoom: f64, max_tile_zoom: u8) -> u8 {
    let z = zoom.floor().max(0.0) as u8;
    z.min(max_tile_zoom)
}

pub fn tilesize_at_zoom(zoom: f64, max_tile_zoom: u8) -> f64 {
    let bz = base_zoom(zoom, max_tile_zoom) as f64;
    PROJECT_SIZE * 2.0_f64.powf(zoom - bz)
}

pub fn normalize(mut ll: LatLon) -> LatLon {
    while ll.lon < -180.0 {
        ll.lon += 360.0;
    }
    while ll.lon > 180.0 {
        ll.lon -= 360.0;
    }
    ll.lat = clamp(ll.lat, -85.0511, 85.0511);
    ll
}

pub fn ll2tile(lon: f64, lat: f64, zoom: u8) -> TileCoord {
    let clamped_lat = clamp(lat, -85.0511, 85.0511);
    let n = 2.0_f64.powi(zoom as i32);
    let lat_rad = clamped_lat.to_radians();
    let x = ((lon + 180.0) / 360.0) * n;
    let y = ((1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) / 2.0) * n;
    TileCoord { x, y, z: zoom }
}

pub fn tile2ll(x: f64, y: f64, zoom: u8) -> LatLon {
    let n = 2.0_f64.powi(zoom as i32);
    let lon = (x / n) * 360.0 - 180.0;
    let merc = PI - (2.0 * PI * y) / n;
    let lat = (180.0 / PI) * (0.5 * (merc.exp() - (-merc).exp())).atan();
    LatLon { lat, lon }
}

/// Great-circle (Haversine) distance in meters.
pub fn haversine_distance_meters(a: LatLon, b: LatLon) -> f64 {
    let d_lat = (b.lat - a.lat).to_radians();
    let d_lon = (b.lon - a.lon).to_radians();
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let sin_dlat = (d_lat / 2.0).sin();
    let sin_dlon = (d_lon / 2.0).sin();
    let h = sin_dlat * sin_dlat + lat1.cos() * lat2.cos() * sin_dlon * sin_dlon;
    let c = 2.0 * h.sqrt().atan2((1.0 - h).max(0.0).sqrt());
    EARTH_RADIUS_M * c
}

fn format_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn format_distance(meters: f64, units: &str) -> String {
    if !meters.is_finite() || meters < 0.0 {
        return "—".to_string();
    }
    let km = meters / 1000.0;
    let mi = meters / 1609.344;

    let fmt_km = if km < 1.0 {
        format!("{} m", meters.round() as u64)
    } else if km < 10.0 {
        format!("{:.1} km", km)
    } else {
        format!("{} km", format_commas(km.round() as u64))
    };

    let fmt_mi = if mi < 0.2 {
        format!("{} ft", (meters * 3.28084).round() as u64)
    } else if mi < 10.0 {
        format!("{:.1} mi", mi)
    } else {
        format!("{} mi", format_commas(mi.round() as u64))
    };

    match units {
        "km" => fmt_km,
        "mi" => fmt_mi,
        _ => format!("{} ({})", fmt_mi, fmt_km),
    }
}

pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return String::new();
    }
    let total_min = (seconds / 60.0).round() as u64;
    if total_min < 1 {
        return "<1 min".to_string();
    }
    if total_min < 60 {
        return format!("{} min", total_min);
    }
    let hours = total_min / 60;
    let mins = total_min % 60;
    if hours >= 24 {
        let days = hours / 24;
        let rem_h = hours % 24;
        return if rem_h > 0 {
            format!("{}d {}h", days, rem_h)
        } else {
            format!("{}d", days)
        };
    }
    if mins > 0 {
        format!("{} hr {} min", hours, mins)
    } else {
        format!("{} hr", hours)
    }
}

/// Decode a Google/OSRM Encoded Polyline string into LatLon points.
pub fn decode_polyline(encoded: &str, precision: u32) -> Vec<LatLon> {
    if encoded.is_empty() {
        return Vec::new();
    }
    let factor = 10.0_f64.powi(precision as i32);
    let bytes = encoded.as_bytes();
    let mut index = 0usize;
    let mut lat: i64 = 0;
    let mut lon: i64 = 0;
    let mut points = Vec::new();

    while index < bytes.len() {
        let mut result: i64 = 0;
        let mut shift = 0u32;
        loop {
            if index >= bytes.len() {
                return points;
            }
            let b = (bytes[index] as i64) - 63;
            index += 1;
            result |= (b & 0x1f) << shift;
            shift += 5;
            if b < 0x20 {
                break;
            }
        }
        let d_lat = if (result & 1) != 0 { !(result >> 1) } else { result >> 1 };
        lat += d_lat;

        result = 0;
        shift = 0;
        loop {
            if index >= bytes.len() {
                return points;
            }
            let b = (bytes[index] as i64) - 63;
            index += 1;
            result |= (b & 0x1f) << shift;
            shift += 5;
            if b < 0x20 {
                break;
            }
        }
        let d_lon = if (result & 1) != 0 { !(result >> 1) } else { result >> 1 };
        lon += d_lon;

        points.push(LatLon {
            lat: lat as f64 / factor,
            lon: lon as f64 / factor,
        });
    }
    points
}

/// Compute center and zoom that neatly frames all given LatLon points inside a subpixel canvas.
pub fn fit_bounds_view(
    points: &[LatLon],
    canvas_width: usize,
    canvas_height: usize,
    min_zoom: f64,
    max_zoom: f64,
    max_tile_zoom: u8,
) -> Option<(LatLon, f64)> {
    if points.is_empty() {
        return None;
    }
    let mut min_lat = 90.0_f64;
    let mut max_lat = -90.0_f64;
    let mut min_lon = 180.0_f64;
    let mut max_lon = -180.0_f64;
    for p in points {
        min_lat = min_lat.min(p.lat);
        max_lat = max_lat.max(p.lat);
        min_lon = min_lon.min(p.lon);
        max_lon = max_lon.max(p.lon);
    }

    let center = LatLon {
        lat: (min_lat + max_lat) / 2.0,
        lon: (min_lon + max_lon) / 2.0,
    };

    let pad_x = canvas_width as f64 * 0.72;
    let pad_y = canvas_height as f64 * 0.65;
    let mut best_zoom = min_zoom;

    let mut z = max_zoom;
    while z >= min_zoom {
        let bz = base_zoom(z, max_tile_zoom);
        let tile_size = tilesize_at_zoom(z, max_tile_zoom);
        let tl = ll2tile(min_lon, max_lat, bz);
        let br = ll2tile(max_lon, min_lat, bz);
        let span_x = (br.x - tl.x).abs() * tile_size;
        let span_y = (br.y - tl.y).abs() * tile_size;
        if span_x <= pad_x && span_y <= pad_y {
            best_zoom = z;
            break;
        }
        z -= 0.25;
    }

    Some((center, clamp(best_zoom, min_zoom, max_zoom)))
}

pub fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.strip_prefix('#')?;
    if s.len() == 3 {
        let r = u8::from_str_radix(&s[0..1], 16).ok()?;
        let g = u8::from_str_radix(&s[1..2], 16).ok()?;
        let b = u8::from_str_radix(&s[2..3], 16).ok()?;
        Some((r * 17, g * 17, b * 17))
    } else if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else {
        None
    }
}

/// Nearest xterm-256 palette index (16..=255) for an RGB color (matches classic MapSCII `x256`).
pub fn rgb_to_x256(r: u8, g: u8, b: u8) -> u8 {
    // 6x6x6 color cube (indices 16..=231)
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

    let nearest_level = |v: u8| -> usize {
        let mut best_idx = 0;
        let mut best_dist = i32::MAX;
        for (i, &lv) in LEVELS.iter().enumerate() {
            let d = (v as i32 - lv as i32).abs();
            if d < best_dist {
                best_dist = d;
                best_idx = i;
            }
        }
        best_idx
    };

    let ri = nearest_level(r);
    let gi = nearest_level(g);
    let bi = nearest_level(b);
    let cr = LEVELS[ri];
    let cg = LEVELS[gi];
    let cb = LEVELS[bi];
    let cube_idx = (16 + 36 * ri + 6 * gi + bi) as u8;
    let cube_dist = sq_dist(r, g, b, cr, cg, cb);

    // Grayscale ramp (indices 232..=255: 8, 18, ..., 238)
    let gray_avg = ((r as u32 + g as u32 + b as u32) / 3) as i32;
    let gray_step = ((gray_avg - 8) / 10).clamp(0, 23);
    let gv = (8 + gray_step * 10) as u8;
    let gray_idx = (232 + gray_step) as u8;
    let gray_dist = sq_dist(r, g, b, gv, gv, gv);

    if gray_dist < cube_dist {
        gray_idx
    } else {
        cube_idx
    }
}

fn sq_dist(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> i32 {
    let dr = r1 as i32 - r2 as i32;
    let dg = g1 as i32 - g2 as i32;
    let db = b1 as i32 - b2 as i32;
    dr * dr + dg * dg + db * db
}

pub fn hex_to_x256(hex: &str) -> u8 {
    hex_to_rgb(hex)
        .map(|(r, g, b)| rgb_to_x256(r, g, b))
        .unwrap_or(196)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_haversine_nyc_london() {
        let nyc = LatLon { lat: 40.7128, lon: -74.006 };
        let lon = LatLon { lat: 51.5074, lon: -0.1278 };
        let km = haversine_distance_meters(nyc, lon) / 1000.0;
        assert!(km > 5550.0 && km < 5600.0, "got {}", km);
    }

    #[test]
    fn test_format_distance_and_duration() {
        assert_eq!(format_distance(1609.344, "mi"), "1.0 mi");
        assert_eq!(format_distance(2500.0, "km"), "2.5 km");
        assert!(format_distance(10000.0, "auto").contains("mi"));
        assert!(format_distance(10000.0, "auto").contains("km"));
        assert_eq!(format_distance(450.0, "km"), "450 m");
        assert_eq!(format_duration(45.0), "1 min");
        assert_eq!(format_duration(2460.0), "41 min");
        assert_eq!(format_duration(5400.0), "1 hr 30 min");
    }

    #[test]
    fn test_decode_polyline() {
        let pts = decode_polyline("_p~iF~ps|U_ulLnnqC_mqNvxq`@", 5);
        assert_eq!(pts.len(), 3);
        assert!((pts[0].lat - 38.5).abs() < 0.001);
        assert!((pts[0].lon - -120.2).abs() < 0.001);
        assert!((pts[2].lat - 43.252).abs() < 0.001);
        assert!((pts[2].lon - -126.453).abs() < 0.001);
    }

    #[test]
    fn test_ll_tile_roundtrip() {
        let t = ll2tile(-73.9857, 40.7484, 12);
        let ll = tile2ll(t.x, t.y, 12);
        assert!((ll.lat - 40.7484).abs() < 0.0001);
        assert!((ll.lon - -73.9857).abs() < 0.0001);
    }
}
