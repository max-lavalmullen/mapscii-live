use crate::geo::{decode_polyline, haversine_distance_meters, LatLon};
use crate::providers::{PlaceResult, ProviderStatus, RouteResult};
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::time::Duration;

pub struct OsmProvider {
    client: reqwest::Client,
}

impl OsmProvider {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent("mapscii-live/2.0 (https://github.com/max-lavalmullen/mapscii-live)")
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    pub fn status(&self) -> ProviderStatus {
        ProviderStatus {
            ready: true,
            mode: "OpenFreeMap + OSRM".to_string(),
            detail: "Zero-Key Live Open Data".to_string(),
        }
    }

    pub async fn search(&self, query: &str, center: LatLon) -> Result<Vec<PlaceResult>> {
        let d = 1.0;
        let url = format!(
            "https://nominatim.openstreetmap.org/search?format=json&limit=6&q={}&viewbox={},{},{},{}",
            urlencoding::encode(query),
            center.lon - d,
            center.lat + d,
            center.lon + d,
            center.lat - d
        );
        let resp = self.client.get(&url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "OpenStreetMap search failed (HTTP {})",
                resp.status()
            ));
        }
        let data: Value = resp.json().await?;
        let out = data
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let lat: f64 = item.get("lat")?.as_str()?.parse().ok()?;
                        let lon: f64 = item.get("lon")?.as_str()?.parse().ok()?;
                        let disp = item
                            .get("display_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| disp.split(',').next().unwrap_or(query));
                        let cat = if item.get("type").and_then(|v| v.as_str()) == Some("city") {
                            "city"
                        } else {
                            "poi"
                        };
                        Some(PlaceResult {
                            name: name.to_string(),
                            address: disp.to_string(),
                            coord: LatLon { lat, lon },
                            category: cat.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(out)
    }

    pub async fn reverse_geocode(&self, coord: LatLon) -> Option<String> {
        let url = format!(
            "https://nominatim.openstreetmap.org/reverse?format=json&lat={}&lon={}",
            coord.lat, coord.lon
        );
        let resp = self.client.get(&url).send().await.ok()?;
        let data: Value = resp.json().await.ok()?;
        if let Some(name) = data
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(name.to_string());
        }
        data.get("display_name").and_then(|v| v.as_str()).map(|s| {
            s.split(',')
                .take(2)
                .map(|p| p.trim())
                .collect::<Vec<_>>()
                .join(", ")
        })
    }

    pub async fn get_directions(
        &self,
        origin: LatLon,
        destination: LatLon,
        mode: &str,
    ) -> Result<RouteResult> {
        let straight = haversine_distance_meters(origin, destination);
        let profile = match mode {
            "walking" => "foot",
            "cycling" => "bike",
            _ => "driving",
        };
        let url = format!(
            "https://router.project-osrm.org/route/v1/{}/{},{};{},{}?overview=full&geometries=polyline",
            profile, origin.lon, origin.lat, destination.lon, destination.lat
        );

        if let Ok(resp) = self.client.get(&url).send().await {
            if resp.status().is_success() {
                if let Ok(data) = resp.json::<Value>().await {
                    if let Some(route) = data.pointer("/routes/0") {
                        let dist = route
                            .get("distance")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(straight);
                        let dur = route.get("duration").and_then(|v| v.as_f64());
                        let geom = route
                            .get("geometry")
                            .and_then(|v| v.as_str())
                            .map(|enc| decode_polyline(enc, 5))
                            .filter(|v| v.len() >= 2)
                            .unwrap_or_else(|| vec![origin, destination]);
                        return Ok(RouteResult {
                            provider: "OpenStreetMap".to_string(),
                            mode: mode.to_string(),
                            distance_meters: dist,
                            duration_seconds: dur,
                            straight_line_meters: straight,
                            summary: String::new(),
                            geometry: geom,
                            is_straight_line_fallback: false,
                        });
                    }
                }
            }
        }

        Ok(RouteResult {
            provider: "OpenStreetMap".to_string(),
            mode: mode.to_string(),
            distance_meters: straight,
            duration_seconds: None,
            straight_line_meters: straight,
            summary: "Direct distance (no road route available)".to_string(),
            geometry: vec![origin, destination],
            is_straight_line_fallback: true,
        })
    }
}
