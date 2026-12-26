pub mod apple;
pub mod google;
pub mod osm;

use crate::geo::{Bounds, LatLon};
use crate::user_config::UserConfig;
use anyhow::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderId {
    Google,
    Apple,
    Osm,
}

impl ProviderId {
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "google" => Some(Self::Google),
            "apple" => Some(Self::Apple),
            "osm" => Some(Self::Osm),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Apple => "apple",
            Self::Osm => "osm",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Google => "Google Maps",
            Self::Apple => "Apple Maps",
            Self::Osm => "OpenStreetMap",
        }
    }

    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::Google => "G Google Maps",
            Self::Apple => " Apple Maps",
            Self::Osm => "◎ OSM Live",
        }
    }

    pub fn all() -> [ProviderId; 3] {
        [Self::Google, Self::Apple, Self::Osm]
    }
}

#[derive(Debug, Clone)]
pub struct ProviderStatus {
    pub ready: bool,
    pub mode: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ProviderSummary {
    pub id: ProviderId,
    pub name: &'static str,
    pub short_badge: &'static str,
    pub active: bool,
    pub status: ProviderStatus,
}

#[derive(Debug, Clone)]
pub struct LiveLabel {
    pub name: String,
    pub coord: LatLon,
    pub category: String,
    pub rank: f64,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PlaceResult {
    pub name: String,
    pub address: String,
    pub coord: LatLon,
    pub category: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RouteResult {
    pub provider: String,
    pub mode: String,
    pub distance_meters: f64,
    pub duration_seconds: Option<f64>,
    pub straight_line_meters: f64,
    pub summary: String,
    pub geometry: Vec<LatLon>,
    pub is_straight_line_fallback: bool,
}

pub struct ProviderManager {
    pub active_id: ProviderId,
    pub google: google::GoogleMapsProvider,
    pub apple: apple::AppleMapsProvider,
    pub osm: osm::OsmProvider,
}

impl ProviderManager {
    pub fn new(cfg: &UserConfig) -> Self {
        let active_id = ProviderId::from_str_opt(&cfg.default_provider).unwrap_or(ProviderId::Osm);
        Self {
            active_id,
            google: google::GoogleMapsProvider::new(cfg),
            apple: apple::AppleMapsProvider::new(cfg),
            osm: osm::OsmProvider::new(),
        }
    }

    pub fn update_config(&mut self, cfg: &UserConfig) {
        self.google.update_config(cfg);
        self.apple.update_config(cfg);
    }

    pub fn status_of(&self, id: ProviderId) -> ProviderStatus {
        match id {
            ProviderId::Google => self.google.status(),
            ProviderId::Apple => self.apple.status(),
            ProviderId::Osm => self.osm.status(),
        }
    }

    pub fn active_status(&self) -> ProviderStatus {
        self.status_of(self.active_id)
    }

    pub fn list(&self) -> Vec<ProviderSummary> {
        ProviderId::all()
            .into_iter()
            .map(|id| ProviderSummary {
                id,
                name: id.display_name(),
                short_badge: id.short_badge(),
                active: id == self.active_id,
                status: self.status_of(id),
            })
            .collect()
    }

    pub async fn fetch_viewport_labels(
        &self,
        id: ProviderId,
        bounds: Bounds,
        zoom: f64,
    ) -> Vec<LiveLabel> {
        match id {
            ProviderId::Google => self.google.fetch_viewport_labels(bounds, zoom).await,
            ProviderId::Apple => self.apple.fetch_viewport_labels(bounds, zoom).await,
            ProviderId::Osm => Vec::new(),
        }
    }

    pub async fn search(
        &self,
        id: ProviderId,
        query: &str,
        center: LatLon,
    ) -> Result<Vec<PlaceResult>> {
        match id {
            ProviderId::Google => self.google.search(query, center).await,
            ProviderId::Apple => self.apple.search(query, center).await,
            ProviderId::Osm => self.osm.search(query, center).await,
        }
    }

    pub async fn reverse_geocode(&self, id: ProviderId, coord: LatLon) -> Option<String> {
        match id {
            ProviderId::Google => self.google.reverse_geocode(coord).await,
            ProviderId::Apple => self.apple.reverse_geocode(coord).await,
            ProviderId::Osm => self.osm.reverse_geocode(coord).await,
        }
    }

    pub async fn get_directions(
        &self,
        id: ProviderId,
        origin: LatLon,
        destination: LatLon,
        mode: &str,
    ) -> Result<RouteResult> {
        match id {
            ProviderId::Google => self.google.get_directions(origin, destination, mode).await,
            ProviderId::Apple => self.apple.get_directions(origin, destination, mode).await,
            ProviderId::Osm => self.osm.get_directions(origin, destination, mode).await,
        }
    }
}
