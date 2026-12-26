use crate::geo::{decode_polyline, haversine_distance_meters, Bounds, LatLon};
use crate::providers::{LiveLabel, PlaceResult, ProviderStatus, RouteResult};
use crate::user_config::UserConfig;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const CACHE_TTL: Duration = Duration::from_secs(300);

pub struct GoogleMapsProvider {
    client: reqwest::Client,
    api_key: String,
    cache: Mutex<HashMap<String, (Instant, Vec<LiveLabel>)>>,
}

impl GoogleMapsProvider {
    pub fn new(cfg: &UserConfig) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("mapscii-live/2.0")
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_default();
        Self {
            client,
            api_key: cfg.google.api_key.clone(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn update_config(&mut self, cfg: &UserConfig) {
        self.api_key = cfg.google.api_key.clone();
        if let Ok(mut c) = self.cache.try_lock() {
            c.clear();
        }
    }

    pub fn status(&self) -> ProviderStatus {
        if !self.api_key.is_empty() {
            ProviderStatus {
                ready: true,
                mode: "Google Maps API".to_string(),
                detail: "Places & Routes Live".to_string(),
            }
        } else {
            ProviderStatus {
                ready: false,
                mode: "API Key Required".to_string(),
                detail: "Press K to add your Google Maps API key".to_string(),
            }
        }
    }

    pub async fn fetch_viewport_labels(&self, bounds: Bounds, zoom: f64) -> Vec<LiveLabel> {
        if self.api_key.is_empty() || zoom < 4.5 {
            return Vec::new();
        }

        let key = cache_key(bounds, zoom);
        {
            let guard = self.cache.lock().await;
            if let Some((ts, items)) = guard.get(&key) {
                if ts.elapsed() < CACHE_TTL {
                    return items.clone();
                }
            }
        }

        let center = LatLon {
            lat: (bounds.north + bounds.south) / 2.0,
            lon: (bounds.east + bounds.west) / 2.0,
        };
        let diag = haversine_distance_meters(
            LatLon {
                lat: bounds.south,
                lon: bounds.west,
            },
            LatLon {
                lat: bounds.north,
                lon: bounds.east,
            },
        );
        let radius = (diag * 0.45).clamp(400.0, 50000.0);

        let items = if zoom >= 10.5 {
            match self.fetch_nearby_places_new(center, radius, zoom).await {
                Some(v) => v,
                None => self.fetch_nearby_places_legacy(center, radius).await,
            }
        } else {
            self.fetch_regional_names(center).await
        };

        let mut guard = self.cache.lock().await;
        if guard.len() > 120 {
            guard.clear();
        }
        guard.insert(key, (Instant::now(), items.clone()));
        items
    }

    async fn fetch_nearby_places_new(
        &self,
        center: LatLon,
        radius: f64,
        zoom: f64,
    ) -> Option<Vec<LiveLabel>> {
        let mut body = json!({
            "maxResultCount": 20,
            "rankPreference": "POPULARITY",
            "locationRestriction": {
                "circle": {
                    "center": { "latitude": center.lat, "longitude": center.lon },
                    "radius": radius
                }
            }
        });
        if zoom < 14.0 {
            body["includedTypes"] = json!([
                "airport",
                "train_station",
                "subway_station",
                "park",
                "national_park",
                "museum",
                "stadium",
                "university",
                "tourist_attraction",
                "historical_landmark",
                "hospital",
                "zoo"
            ]);
        }

        let resp = self
            .client
            .post("https://places.googleapis.com/v1/places:searchNearby")
            .header("X-Goog-Api-Key", &self.api_key)
            .header(
                "X-Goog-FieldMask",
                "places.displayName,places.location,places.primaryType,places.types",
            )
            .json(&body)
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }
        let data: Value = resp.json().await.ok()?;
        let places = data.get("places")?.as_array()?;
        let mut out = Vec::new();
        for (idx, p) in places.iter().enumerate() {
            let Some(name) = p.pointer("/displayName/text").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(lat) = p.pointer("/location/latitude").and_then(|v| v.as_f64()) else {
                continue;
            };
            let Some(lon) = p.pointer("/location/longitude").and_then(|v| v.as_f64()) else {
                continue;
            };
            let primary = p.get("primaryType").and_then(|v| v.as_str()).unwrap_or("");
            let types = extract_string_list(p.get("types"));
            let (category, rank) = classify_types(&types, primary);
            out.push(LiveLabel {
                name: name.to_string(),
                coord: LatLon { lat, lon },
                category: category.to_string(),
                rank: rank + idx as f64 * 0.1,
            });
        }
        Some(out)
    }

    async fn fetch_nearby_places_legacy(&self, center: LatLon, radius: f64) -> Vec<LiveLabel> {
        let url = format!(
            "https://maps.googleapis.com/maps/api/place/nearbysearch/json?location={},{}&radius={}&key={}",
            center.lat,
            center.lon,
            radius.round() as u64,
            urlencoding::encode(&self.api_key)
        );
        let Ok(resp) = self.client.get(&url).send().await else {
            return Vec::new();
        };
        let Ok(data) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let Some(results) = data.get("results").and_then(|v| v.as_array()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (idx, p) in results.iter().enumerate() {
            let Some(name) = p.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(lat) = p.pointer("/geometry/location/lat").and_then(|v| v.as_f64()) else {
                continue;
            };
            let Some(lon) = p.pointer("/geometry/location/lng").and_then(|v| v.as_f64()) else {
                continue;
            };
            let types = extract_string_list(p.get("types"));
            let (category, rank) = classify_types(&types, "");
            out.push(LiveLabel {
                name: name.to_string(),
                coord: LatLon { lat, lon },
                category: category.to_string(),
                rank: rank + idx as f64 * 0.1,
            });
        }
        out
    }

    async fn fetch_regional_names(&self, center: LatLon) -> Vec<LiveLabel> {
        let url = format!(
            "https://maps.googleapis.com/maps/api/geocode/json?latlng={},{}&result_type=locality|administrative_area_level_1|sublocality&key={}",
            center.lat,
            center.lon,
            urlencoding::encode(&self.api_key)
        );
        let Ok(resp) = self.client.get(&url).send().await else {
            return Vec::new();
        };
        let Ok(data) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let Some(results) = data.get("results").and_then(|v| v.as_array()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for r in results.iter().take(6) {
            let Some(name) = r
                .pointer("/address_components/0/long_name")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let Some(lat) = r.pointer("/geometry/location/lat").and_then(|v| v.as_f64()) else {
                continue;
            };
            let Some(lon) = r.pointer("/geometry/location/lng").and_then(|v| v.as_f64()) else {
                continue;
            };
            let types = extract_string_list(r.get("types"));
            let (category, rank) = classify_types(&types, "");
            out.push(LiveLabel {
                name: name.to_string(),
                coord: LatLon { lat, lon },
                category: category.to_string(),
                rank,
            });
        }
        out
    }

    pub async fn search(&self, query: &str, center: LatLon) -> Result<Vec<PlaceResult>> {
        if self.api_key.is_empty() {
            return Err(anyhow!(
                "Google Maps API key not configured. Press K to set your key."
            ));
        }

        // 1. Try Places API (New) Text Search
        let body = json!({
            "textQuery": query,
            "maxResultCount": 6,
            "locationBias": {
                "circle": {
                    "center": { "latitude": center.lat, "longitude": center.lon },
                    "radius": 50000.0
                }
            }
        });

        if let Ok(resp) = self
            .client
            .post("https://places.googleapis.com/v1/places:searchText")
            .header("X-Goog-Api-Key", &self.api_key)
            .header(
                "X-Goog-FieldMask",
                "places.displayName,places.formattedAddress,places.location,places.primaryType,places.types",
            )
            .json(&body)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(data) = resp.json::<Value>().await {
                    if let Some(places) = data.get("places").and_then(|v| v.as_array()) {
                        let results: Vec<PlaceResult> = places
                            .iter()
                            .filter_map(|p| {
                                let name = p
                                    .pointer("/displayName/text")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(query);
                                let addr = p
                                    .get("formattedAddress")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let lat = p.pointer("/location/latitude")?.as_f64()?;
                                let lon = p.pointer("/location/longitude")?.as_f64()?;
                                let primary = p.get("primaryType").and_then(|v| v.as_str()).unwrap_or("");
                                let types = extract_string_list(p.get("types"));
                                let (category, _) = classify_types(&types, primary);
                                Some(PlaceResult {
                                    name: name.to_string(),
                                    address: addr.to_string(),
                                    coord: LatLon { lat, lon },
                                    category: category.to_string(),
                                })
                            })
                            .collect();
                        if !results.is_empty() {
                            return Ok(results);
                        }
                    }
                }
            }
        }

        // 2. Fallback to Geocoding API
        let url = format!(
            "https://maps.googleapis.com/maps/api/geocode/json?address={}&key={}",
            urlencoding::encode(query),
            urlencoding::encode(&self.api_key)
        );
        let resp = self.client.get(&url).send().await?;
        let data: Value = resp.json().await?;
        if data.get("status").and_then(|v| v.as_str()) == Some("REQUEST_DENIED") {
            let msg = data
                .get("error_message")
                .and_then(|v| v.as_str())
                .unwrap_or("Google Maps API key denied — check enabled APIs");
            return Err(anyhow!("{}", msg));
        }

        let results = data
            .get("results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .take(6)
                    .filter_map(|r| {
                        let lat = r.pointer("/geometry/location/lat")?.as_f64()?;
                        let lon = r.pointer("/geometry/location/lng")?.as_f64()?;
                        let addr = r
                            .get("formatted_address")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let name = r
                            .pointer("/address_components/0/long_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or(addr);
                        let types = extract_string_list(r.get("types"));
                        let (category, _) = classify_types(&types, "");
                        Some(PlaceResult {
                            name: name.to_string(),
                            address: addr.to_string(),
                            coord: LatLon { lat, lon },
                            category: category.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(results)
    }

    pub async fn reverse_geocode(&self, coord: LatLon) -> Option<String> {
        if self.api_key.is_empty() {
            return None;
        }
        let url = format!(
            "https://maps.googleapis.com/maps/api/geocode/json?latlng={},{}&key={}",
            coord.lat,
            coord.lon,
            urlencoding::encode(&self.api_key)
        );
        let resp = self.client.get(&url).send().await.ok()?;
        let data: Value = resp.json().await.ok()?;
        data.pointer("/results/0/formatted_address")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    pub async fn get_directions(
        &self,
        origin: LatLon,
        destination: LatLon,
        mode: &str,
    ) -> Result<RouteResult> {
        if self.api_key.is_empty() {
            return Err(anyhow!(
                "Google Maps API key not configured. Press K to set your key."
            ));
        }

        let straight = haversine_distance_meters(origin, destination);
        let travel_mode = match mode {
            "walking" => "WALK",
            "transit" => "TRANSIT",
            "cycling" => "BICYCLE",
            _ => "DRIVE",
        };

        // 1. Modern Google Routes API v2
        let mut payload = json!({
            "origin": { "location": { "latLng": { "latitude": origin.lat, "longitude": origin.lon } } },
            "destination": { "location": { "latLng": { "latitude": destination.lat, "longitude": destination.lon } } },
            "travelMode": travel_mode
        });
        if travel_mode == "DRIVE" {
            payload["routingPreference"] = json!("TRAFFIC_AWARE");
        }

        if let Ok(resp) = self
            .client
            .post("https://routes.googleapis.com/directions/v2:computeRoutes")
            .header("X-Goog-Api-Key", &self.api_key)
            .header(
                "X-Goog-FieldMask",
                "routes.duration,routes.distanceMeters,routes.polyline.encodedPolyline,routes.description",
            )
            .json(&payload)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(data) = resp.json::<Value>().await {
                    if let Some(route) = data.pointer("/routes/0") {
                        let dist = route
                            .get("distanceMeters")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(straight);
                        let dur = route
                            .get("duration")
                            .and_then(|v| v.as_str())
                            .and_then(|s| s.trim_end_matches('s').parse::<f64>().ok());
                        let geom = route
                            .pointer("/polyline/encodedPolyline")
                            .and_then(|v| v.as_str())
                            .map(|enc| decode_polyline(enc, 5))
                            .filter(|v| v.len() >= 2)
                            .unwrap_or_else(|| vec![origin, destination]);
                        let summary = route
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();

                        return Ok(RouteResult {
                            provider: "Google Maps".to_string(),
                            mode: mode.to_string(),
                            distance_meters: dist,
                            duration_seconds: dur,
                            straight_line_meters: straight,
                            summary,
                            geometry: geom,
                            is_straight_line_fallback: false,
                        });
                    }
                }
            }
        }

        // 2. Legacy Directions API fallback
        let legacy_mode = if mode == "cycling" { "bicycling" } else { mode };
        let url = format!(
            "https://maps.googleapis.com/maps/api/directions/json?origin={},{}&destination={},{}&mode={}&key={}",
            origin.lat,
            origin.lon,
            destination.lat,
            destination.lon,
            urlencoding::encode(legacy_mode),
            urlencoding::encode(&self.api_key)
        );
        if let Ok(resp) = self.client.get(&url).send().await {
            if let Ok(data) = resp.json::<Value>().await {
                if let (Some(route), Some(leg)) =
                    (data.pointer("/routes/0"), data.pointer("/routes/0/legs/0"))
                {
                    let dist = leg
                        .pointer("/distance/value")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(straight);
                    let dur = leg.pointer("/duration/value").and_then(|v| v.as_f64());
                    let geom = route
                        .pointer("/overview_polyline/points")
                        .and_then(|v| v.as_str())
                        .map(|enc| decode_polyline(enc, 5))
                        .filter(|v| v.len() >= 2)
                        .unwrap_or_else(|| vec![origin, destination]);
                    let summary = route
                        .get("summary")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();

                    return Ok(RouteResult {
                        provider: "Google Maps".to_string(),
                        mode: mode.to_string(),
                        distance_meters: dist,
                        duration_seconds: dur,
                        straight_line_meters: straight,
                        summary,
                        geometry: geom,
                        is_straight_line_fallback: false,
                    });
                }
            }
        }

        // 3. Direct great-circle fallback
        Ok(RouteResult {
            provider: "Google Maps".to_string(),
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

fn cache_key(bounds: Bounds, zoom: f64) -> String {
    let zb = zoom.floor() as i32;
    let step = if zb >= 14 {
        0.01
    } else if zb >= 11 {
        0.05
    } else if zb >= 7 {
        0.5
    } else {
        3.0
    };
    let lat = (((bounds.north + bounds.south) / 2.0) / step).round() * step;
    let lon = (((bounds.east + bounds.west) / 2.0) / step).round() * step;
    format!("{}:{:.3}:{:.3}", zb, lat, lon)
}

fn extract_string_list(val: Option<&Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn classify_types(types: &[String], primary: &str) -> (&'static str, f64) {
    let has = |needle: &str| primary == needle || types.iter().any(|t| t == needle);
    if has("country") {
        return ("country", 1.0);
    }
    if has("administrative_area_level_1") {
        return ("state", 2.0);
    }
    if has("locality") {
        return ("city", 3.0);
    }
    if has("sublocality") || has("neighborhood") || has("sublocality_level_1") {
        return ("neighborhood", 5.0);
    }
    if primary.contains("airport") || types.iter().any(|t| t.contains("airport")) {
        return ("airport", 6.0);
    }
    if has("transit_station")
        || has("subway_station")
        || has("train_station")
        || has("light_rail_station")
    {
        return ("transit", 8.0);
    }
    if has("park") || has("national_park") || has("natural_feature") {
        return ("park", 10.0);
    }
    if has("tourist_attraction")
        || has("museum")
        || has("stadium")
        || has("university")
        || has("historical_landmark")
    {
        return ("landmark", 12.0);
    }
    ("poi", 20.0)
}
