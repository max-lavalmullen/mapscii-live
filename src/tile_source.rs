use crate::styler::Styler;
use crate::tile::StyledTile;
use anyhow::Result;
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

pub const DEFAULT_TILE_SOURCE: &str = "https://tiles.openfreemap.org/planet";

#[derive(Deserialize)]
struct TileJson {
    tiles: Option<Vec<String>>,
    maxzoom: Option<u8>,
}

struct CacheState {
    map: HashMap<(u8, u32, u32), Arc<StyledTile>>,
    order: VecDeque<(u8, u32, u32)>,
    max_entries: usize,
}

impl CacheState {
    fn new(max_entries: usize) -> Self {
        Self {
            map: HashMap::with_capacity(max_entries + 4),
            order: VecDeque::with_capacity(max_entries + 4),
            max_entries,
        }
    }

    fn get(&mut self, key: &(u8, u32, u32)) -> Option<Arc<StyledTile>> {
        if let Some(val) = self.map.get(key).cloned() {
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
            }
            self.order.push_back(*key);
            Some(val)
        } else {
            None
        }
    }

    fn insert(&mut self, key: (u8, u32, u32), val: Arc<StyledTile>) {
        if self.map.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        }
        self.map.insert(key, val);
        self.order.push_back(key);
        while self.order.len() > self.max_entries {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

pub struct TileSource {
    client: reqwest::Client,
    tile_template: String,
    pub max_tile_zoom: u8,
    cache_dir: Option<PathBuf>,
    mem_cache: Mutex<CacheState>,
    styler: Mutex<Arc<Styler>>,
    lang: String,
}

impl TileSource {
    pub async fn new(source: &str, styler: Arc<Styler>, persist: bool) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent("mapscii-live/2.0")
            .timeout(Duration::from_secs(10))
            .build()?;

        let (tile_template, max_tile_zoom) = resolve_template(&client, source).await;
        let snapshot_hash = simple_hash(&tile_template);

        let cache_dir = if persist {
            dirs::cache_dir().map(|base| {
                let dir = base.join("mapscii-live").join("tiles").join(&snapshot_hash);
                let _ = fs::create_dir_all(&dir);
                dir
            })
        } else {
            None
        };

        Ok(Self {
            client,
            tile_template,
            max_tile_zoom,
            cache_dir,
            mem_cache: Mutex::new(CacheState::new(64)),
            styler: Mutex::new(styler),
            lang: "en".to_string(),
        })
    }

    pub async fn set_styler(&self, styler: Arc<Styler>) {
        *self.styler.lock().await = styler;
        self.mem_cache.lock().await.clear();
    }

    pub async fn get_tile(&self, z: u8, x: u32, y: u32) -> Arc<StyledTile> {
        let key = (z, x, y);
        if let Some(hit) = self.mem_cache.lock().await.get(&key) {
            return hit;
        }

        let raw = self.fetch_raw(z, x, y).await;
        let styler = self.styler.lock().await.clone();
        let lang = self.lang.clone();

        let styled = tokio::task::spawn_blocking(move || {
            StyledTile::from_pbf(&raw, &styler, &lang).unwrap_or_default()
        })
        .await
        .unwrap_or_default();

        let arc = Arc::new(styled);
        self.mem_cache.lock().await.insert(key, arc.clone());
        arc
    }

    async fn fetch_raw(&self, z: u8, x: u32, y: u32) -> Vec<u8> {
        if let Some(dir) = &self.cache_dir {
            let file_path = dir.join(z.to_string()).join(format!("{}-{}.pbf", x, y));
            if let Ok(bytes) = fs::read(&file_path) {
                return bytes;
            }
        }

        let url = self
            .tile_template
            .replace("{z}", &z.to_string())
            .replace("{x}", &x.to_string())
            .replace("{y}", &y.to_string());

        let bytes = match self.client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                resp.bytes().await.map(|b| b.to_vec()).unwrap_or_default()
            }
            _ => Vec::new(),
        };

        if !bytes.is_empty() {
            if let Some(dir) = &self.cache_dir {
                let z_dir = dir.join(z.to_string());
                let _ = fs::create_dir_all(&z_dir);
                let file_path = z_dir.join(format!("{}-{}.pbf", x, y));
                let _ = fs::write(file_path, &bytes);
            }
        }

        bytes
    }
}

async fn resolve_template(client: &reqwest::Client, source: &str) -> (String, u8) {
    if source.contains("{z}") && source.contains("{x}") && source.contains("{y}") {
        return (source.to_string(), 14);
    }
    if source.ends_with('/') {
        return (format!("{}{{z}}/{{x}}/{{y}}.pbf", source), 14);
    }

    if let Ok(resp) = client
        .get(source)
        .header("Accept", "application/json")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(tj) = resp.json::<TileJson>().await {
                if let Some(first) = tj.tiles.and_then(|mut t| {
                    if t.is_empty() {
                        None
                    } else {
                        Some(t.remove(0))
                    }
                }) {
                    return (first, tj.maxzoom.unwrap_or(14));
                }
            }
        }
    }

    (
        format!("{}/{{z}}/{{x}}/{{y}}.pbf", source.trim_end_matches('/')),
        14,
    )
}

fn simple_hash(s: &str) -> String {
    // FNV-1a 64-bit hash for clean snapshot cache directory names
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}
