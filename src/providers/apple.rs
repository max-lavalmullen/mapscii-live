use crate::geo::{haversine_distance_meters, Bounds, LatLon};
use crate::providers::{LiveLabel, PlaceResult, ProviderStatus, RouteResult};
use crate::user_config::UserConfig;
use anyhow::{anyhow, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::process::Command;
use tokio::sync::Mutex;

const CACHE_TTL: Duration = Duration::from_secs(300);

#[cfg(target_os = "macos")]
const SWIFT_HELPER_SRC: &str = include_str!("../native/apple-mapkit-helper.swift");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppleBackend {
    Server,
    NativeMacOS,
    None,
}

#[derive(Deserialize)]
struct NativePlace {
    name: String,
    address: String,
    lat: f64,
    lon: f64,
    category: String,
    rank: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeDirections {
    distance_meters: f64,
    duration_seconds: f64,
    summary: String,
    geometry: Vec<NativeCoord>,
}

#[derive(Deserialize)]
struct NativeCoord {
    lat: f64,
    lon: f64,
}

struct TokenCache {
    token: String,
    expires_at: Instant,
}

pub struct AppleMapsProvider {
    client: reqwest::Client,
    mode_pref: String,
    team_id: String,
    key_id: String,
    private_key_path: String,
    static_token: String,
    token_cache: Mutex<Option<TokenCache>>,
    label_cache: Mutex<HashMap<String, (Instant, Vec<LiveLabel>)>>,
    helper_lock: Mutex<()>,
}

impl AppleMapsProvider {
    pub fn new(cfg: &UserConfig) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("mapscii-live/2.0")
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_default();
        Self {
            client,
            mode_pref: cfg.apple.mode.clone(),
            team_id: cfg.apple.team_id.clone(),
            key_id: cfg.apple.key_id.clone(),
            private_key_path: cfg.apple.private_key_path.clone(),
            static_token: cfg.apple.token.clone(),
            token_cache: Mutex::new(None),
            label_cache: Mutex::new(HashMap::new()),
            helper_lock: Mutex::new(()),
        }
    }

    pub fn update_config(&mut self, cfg: &UserConfig) {
        self.mode_pref = cfg.apple.mode.clone();
        self.team_id = cfg.apple.team_id.clone();
        self.key_id = cfg.apple.key_id.clone();
        self.private_key_path = cfg.apple.private_key_path.clone();
        self.static_token = cfg.apple.token.clone();
        if let Ok(mut tc) = self.token_cache.try_lock() {
            *tc = None;
        }
        if let Ok(mut lc) = self.label_cache.try_lock() {
            lc.clear();
        }
    }

    fn has_server_creds(&self) -> bool {
        if !self.static_token.is_empty() {
            return true;
        }
        !self.team_id.is_empty()
            && !self.key_id.is_empty()
            && !self.private_key_path.is_empty()
            && Path::new(&self.private_key_path).exists()
    }

    fn can_use_native_macos(&self) -> bool {
        cfg!(target_os = "macos") && Path::new("/usr/bin/swiftc").exists()
    }

    fn active_backend(&self) -> AppleBackend {
        match self.mode_pref.as_str() {
            "server" => {
                if self.has_server_creds() {
                    AppleBackend::Server
                } else {
                    AppleBackend::None
                }
            }
            "native-macos" => {
                if self.can_use_native_macos() {
                    AppleBackend::NativeMacOS
                } else {
                    AppleBackend::None
                }
            }
            _ => {
                if self.has_server_creds() {
                    AppleBackend::Server
                } else if self.can_use_native_macos() {
                    AppleBackend::NativeMacOS
                } else {
                    AppleBackend::None
                }
            }
        }
    }

    pub fn status(&self) -> ProviderStatus {
        match self.active_backend() {
            AppleBackend::Server => ProviderStatus {
                ready: true,
                mode: "Apple Maps Server API".to_string(),
                detail: "Search & Directions Live".to_string(),
            },
            AppleBackend::NativeMacOS => ProviderStatus {
                ready: true,
                mode: "macOS Native MapKit".to_string(),
                detail: "Zero-Key Apple Maps Live".to_string(),
            },
            AppleBackend::None => ProviderStatus {
                ready: false,
                mode: "Credentials Required".to_string(),
                detail: "Press K to add Apple Maps Server API credentials".to_string(),
            },
        }
    }

    fn create_signed_jwt(&self) -> Result<String> {
        if !self.static_token.is_empty() {
            return Ok(self.static_token.clone());
        }
        let pem = fs::read_to_string(&self.private_key_path)?;
        let signing_key = SigningKey::from_pkcs8_pem(&pem)
            .map_err(|e| anyhow!("Invalid Apple .p8 private key: {}", e))?;

        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let header = json!({ "alg": "ES256", "kid": self.key_id, "typ": "JWT" });
        let payload = json!({ "iss": self.team_id, "iat": now, "exp": now + 1800 });

        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string().as_bytes()),
            URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes())
        );

        let sig: Signature = signing_key.sign(signing_input.as_bytes());
        Ok(format!(
            "{}.{}",
            signing_input,
            URL_SAFE_NO_PAD.encode(sig.to_bytes())
        ))
    }

    async fn get_server_access_token(&self) -> Result<String> {
        {
            let guard = self.token_cache.lock().await;
            if let Some(tc) = guard.as_ref() {
                if Instant::now() + Duration::from_secs(60) < tc.expires_at {
                    return Ok(tc.token.clone());
                }
            }
        }

        let auth_jwt = self.create_signed_jwt()?;
        let resp = self
            .client
            .get("https://maps-api.apple.com/v1/token")
            .header("Authorization", format!("Bearer {}", auth_jwt))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "Apple Maps token exchange failed (HTTP {})",
                resp.status()
            ));
        }

        let data: Value = resp.json().await?;
        let token = data
            .get("accessToken")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing accessToken in Apple response"))?
            .to_string();
        let ttl = data
            .get("expiresInSeconds")
            .and_then(|v| v.as_u64())
            .unwrap_or(1800);

        *self.token_cache.lock().await = Some(TokenCache {
            token: token.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl),
        });
        Ok(token)
    }

    #[cfg(target_os = "macos")]
    async fn ensure_native_helper(&self) -> Result<PathBuf> {
        let _guard = self.helper_lock.lock().await;
        let cache_base = dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("mapscii-live");
        fs::create_dir_all(&cache_base)?;

        // Versioned name so updates to embedded Swift source recompile cleanly
        let bin_path = cache_base.join("apple-mapkit-helper-v2");
        if bin_path.exists() {
            return Ok(bin_path);
        }

        let src_path = cache_base.join("apple-mapkit-helper-v2.swift");
        fs::write(&src_path, SWIFT_HELPER_SRC)?;

        let status = Command::new("/usr/bin/swiftc")
            .args([
                "-O",
                "-framework",
                "MapKit",
                "-framework",
                "CoreLocation",
                src_path.to_str().unwrap_or(""),
                "-o",
                bin_path.to_str().unwrap_or(""),
            ])
            .status()
            .await?;

        let _ = fs::remove_file(&src_path);
        if !status.success() {
            return Err(anyhow!("Failed to compile native macOS MapKit helper"));
        }
        Ok(bin_path)
    }

    #[cfg(not(target_os = "macos"))]
    async fn ensure_native_helper(&self) -> Result<PathBuf> {
        Err(anyhow!("Native MapKit is only available on macOS"))
    }

    async fn run_native_helper(&self, args: &[String]) -> Result<String> {
        let bin = self.ensure_native_helper().await?;
        let output = tokio::time::timeout(
            Duration::from_secs(11),
            Command::new(bin).args(args).output(),
        )
        .await??;

        if !output.status.success() {
            return Err(anyhow!("macOS MapKit helper failed"));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    pub async fn fetch_viewport_labels(&self, bounds: Bounds, zoom: f64) -> Vec<LiveLabel> {
        let backend = self.active_backend();
        if backend == AppleBackend::None || zoom < 10.0 {
            return Vec::new();
        }

        let key = cache_key(bounds, zoom);
        {
            let guard = self.label_cache.lock().await;
            if let Some((ts, items)) = guard.get(&key) {
                if ts.elapsed() < CACHE_TTL {
                    return items.clone();
                }
            }
        }

        let items = match backend {
            AppleBackend::Server => self.fetch_server_viewport_labels(bounds).await,
            AppleBackend::NativeMacOS => {
                let lat = (bounds.north + bounds.south) / 2.0;
                let lon = (bounds.east + bounds.west) / 2.0;
                let lat_d = (bounds.north - bounds.south).abs();
                let lon_d = (bounds.east - bounds.west).abs();
                let args = vec![
                    "nearby".to_string(),
                    lat.to_string(),
                    lon.to_string(),
                    lat_d.to_string(),
                    lon_d.to_string(),
                    zoom.to_string(),
                ];
                match self.run_native_helper(&args).await {
                    Ok(stdout) => serde_json::from_str::<Vec<NativePlace>>(&stdout)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|p| LiveLabel {
                            name: p.name,
                            coord: LatLon {
                                lat: p.lat,
                                lon: p.lon,
                            },
                            category: p.category,
                            rank: p.rank,
                        })
                        .collect(),
                    Err(_) => Vec::new(),
                }
            }
            AppleBackend::None => Vec::new(),
        };

        let mut guard = self.label_cache.lock().await;
        if guard.len() > 120 {
            guard.clear();
        }
        guard.insert(key, (Instant::now(), items.clone()));
        items
    }

    async fn fetch_server_viewport_labels(&self, bounds: Bounds) -> Vec<LiveLabel> {
        let Ok(token) = self.get_server_access_token().await else {
            return Vec::new();
        };
        let region = format!(
            "{},{},{},{}",
            bounds.north, bounds.east, bounds.south, bounds.west
        );
        let url = format!(
            "https://maps-api.apple.com/v1/search?q=landmark&searchRegion={}&resultTypeFilter=Poi",
            urlencoding::encode(&region)
        );
        let Ok(resp) = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
        else {
            return Vec::new();
        };
        let Ok(data) = resp.json::<Value>().await else {
            return Vec::new();
        };
        data.get("results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .take(20)
                    .enumerate()
                    .filter_map(|(idx, r)| {
                        let name = r.get("name")?.as_str()?;
                        let lat = r.pointer("/coordinate/latitude")?.as_f64()?;
                        let lon = r.pointer("/coordinate/longitude")?.as_f64()?;
                        let cat = classify_apple_category(
                            r.get("poiCategory").and_then(|v| v.as_str()).unwrap_or(""),
                        );
                        Some(LiveLabel {
                            name: name.to_string(),
                            coord: LatLon { lat, lon },
                            category: cat.to_string(),
                            rank: (idx + 1) as f64,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub async fn search(&self, query: &str, center: LatLon) -> Result<Vec<PlaceResult>> {
        match self.active_backend() {
            AppleBackend::None => Err(anyhow!(
                "Apple Maps credentials not configured. Press K to set them up."
            )),
            AppleBackend::Server => {
                let token = self.get_server_access_token().await?;
                let url = format!(
                    "https://maps-api.apple.com/v1/search?q={}&searchLocation={},{}",
                    urlencoding::encode(query),
                    center.lat,
                    center.lon
                );
                let resp = self
                    .client
                    .get(&url)
                    .header("Authorization", format!("Bearer {}", token))
                    .send()
                    .await?;
                if !resp.status().is_success() {
                    return Err(anyhow!("Apple Maps search failed (HTTP {})", resp.status()));
                }
                let data: Value = resp.json().await?;
                let out = data
                    .get("results")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .take(6)
                            .filter_map(|r| {
                                let name = r.get("name").and_then(|v| v.as_str()).unwrap_or(query);
                                let lat = r.pointer("/coordinate/latitude")?.as_f64()?;
                                let lon = r.pointer("/coordinate/longitude")?.as_f64()?;
                                let address = r
                                    .get("formattedAddressLines")
                                    .and_then(|v| v.as_array())
                                    .map(|lines| {
                                        lines
                                            .iter()
                                            .filter_map(|l| l.as_str())
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    })
                                    .unwrap_or_default();
                                let cat = classify_apple_category(
                                    r.get("poiCategory").and_then(|v| v.as_str()).unwrap_or(""),
                                );
                                Some(PlaceResult {
                                    name: name.to_string(),
                                    address,
                                    coord: LatLon { lat, lon },
                                    category: cat.to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(out)
            }
            AppleBackend::NativeMacOS => {
                let args = vec![
                    "search".to_string(),
                    query.to_string(),
                    center.lat.to_string(),
                    center.lon.to_string(),
                ];
                let stdout = self.run_native_helper(&args).await?;
                let parsed: Vec<NativePlace> = serde_json::from_str(&stdout).unwrap_or_default();
                Ok(parsed
                    .into_iter()
                    .map(|p| PlaceResult {
                        name: p.name,
                        address: p.address,
                        coord: LatLon {
                            lat: p.lat,
                            lon: p.lon,
                        },
                        category: p.category,
                    })
                    .collect())
            }
        }
    }

    pub async fn reverse_geocode(&self, coord: LatLon) -> Option<String> {
        match self.active_backend() {
            AppleBackend::None => None,
            AppleBackend::Server => {
                let token = self.get_server_access_token().await.ok()?;
                let url = format!(
                    "https://maps-api.apple.com/v1/reverseGeocode?loc={},{}",
                    coord.lat, coord.lon
                );
                let resp = self
                    .client
                    .get(&url)
                    .header("Authorization", format!("Bearer {}", token))
                    .send()
                    .await
                    .ok()?;
                let data: Value = resp.json().await.ok()?;
                let first = data.pointer("/results/0")?;
                if let Some(name) = first.get("name").and_then(|v| v.as_str()) {
                    return Some(name.to_string());
                }
                first
                    .get("formattedAddressLines")
                    .and_then(|v| v.as_array())
                    .map(|lines| {
                        lines
                            .iter()
                            .filter_map(|l| l.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
            }
            AppleBackend::NativeMacOS => {
                let args = vec![
                    "reverse".to_string(),
                    coord.lat.to_string(),
                    coord.lon.to_string(),
                ];
                let stdout = self.run_native_helper(&args).await.ok()?;
                let parsed: Vec<NativePlace> = serde_json::from_str(&stdout).ok()?;
                parsed.into_iter().next().map(|p| p.name)
            }
        }
    }

    pub async fn get_directions(
        &self,
        origin: LatLon,
        destination: LatLon,
        mode: &str,
    ) -> Result<RouteResult> {
        let backend = self.active_backend();
        if backend == AppleBackend::None {
            return Err(anyhow!(
                "Apple Maps credentials not configured. Press K to set them up."
            ));
        }

        let straight = haversine_distance_meters(origin, destination);

        match backend {
            AppleBackend::Server => {
                if let Ok(token) = self.get_server_access_token().await {
                    let transport = match mode {
                        "walking" | "cycling" => "Walking",
                        "transit" => "Transit",
                        _ => "Automobile",
                    };
                    let url = format!(
                        "https://maps-api.apple.com/v1/directions?origin={},{}&destination={},{}&transportType={}",
                        origin.lat, origin.lon, destination.lat, destination.lon, transport
                    );
                    if let Ok(resp) = self
                        .client
                        .get(&url)
                        .header("Authorization", format!("Bearer {}", token))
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
                                    let dur =
                                        route.get("durationSeconds").and_then(|v| v.as_f64());
                                    let mut geom = Vec::new();
                                    if let Some(paths) =
                                        data.get("stepPaths").and_then(|v| v.as_array())
                                    {
                                        for step in paths {
                                            if let Some(pts) = step.as_array() {
                                                for pt in pts {
                                                    if let (Some(lat), Some(lon)) = (
                                                        pt.get("latitude").and_then(|v| v.as_f64()),
                                                        pt.get("longitude")
                                                            .and_then(|v| v.as_f64()),
                                                    ) {
                                                        geom.push(LatLon { lat, lon });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if geom.len() < 2 {
                                        geom = vec![origin, destination];
                                    }
                                    return Ok(RouteResult {
                                        provider: "Apple Maps".to_string(),
                                        mode: mode.to_string(),
                                        distance_meters: dist,
                                        duration_seconds: dur,
                                        straight_line_meters: straight,
                                        summary: route
                                            .get("name")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("")
                                            .to_string(),
                                        geometry: geom,
                                        is_straight_line_fallback: false,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            AppleBackend::NativeMacOS => {
                let args = vec![
                    "directions".to_string(),
                    origin.lat.to_string(),
                    origin.lon.to_string(),
                    destination.lat.to_string(),
                    destination.lon.to_string(),
                    mode.to_string(),
                ];
                if let Ok(stdout) = self.run_native_helper(&args).await {
                    if let Ok(raw) = serde_json::from_str::<NativeDirections>(&stdout) {
                        let geom: Vec<LatLon> = if raw.geometry.len() >= 2 {
                            raw.geometry
                                .into_iter()
                                .map(|c| LatLon {
                                    lat: c.lat,
                                    lon: c.lon,
                                })
                                .collect()
                        } else {
                            vec![origin, destination]
                        };
                        return Ok(RouteResult {
                            provider: "Apple Maps".to_string(),
                            mode: mode.to_string(),
                            distance_meters: raw.distance_meters,
                            duration_seconds: Some(raw.duration_seconds),
                            straight_line_meters: straight,
                            summary: raw.summary,
                            geometry: geom,
                            is_straight_line_fallback: false,
                        });
                    }
                }
            }
            AppleBackend::None => {}
        }

        Ok(RouteResult {
            provider: "Apple Maps".to_string(),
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
    } else {
        0.5
    };
    let lat = (((bounds.north + bounds.south) / 2.0) / step).round() * step;
    let lon = (((bounds.east + bounds.west) / 2.0) / step).round() * step;
    format!("{}:{:.3}:{:.3}", zb, lat, lon)
}

fn classify_apple_category(cat: &str) -> &'static str {
    let c = cat.to_lowercase();
    if c.contains("airport") {
        "airport"
    } else if c.contains("transit") || c.contains("transport") || c.contains("rail") {
        "transit"
    } else if c.contains("park") || c.contains("beach") {
        "park"
    } else if c.contains("museum")
        || c.contains("theater")
        || c.contains("university")
        || c.contains("stadium")
    {
        "landmark"
    } else {
        "poi"
    }
}
