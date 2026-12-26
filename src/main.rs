mod app;
mod braille;
mod canvas;
mod geo;
mod label_buffer;
mod mvt;
mod overlay;
mod providers;
mod renderer;
mod setup_wizard;
mod styler;
mod tile;
mod tile_source;
mod user_config;

use anyhow::Result;
use app::{App, AppOptions};
use clap::Parser;
use providers::ProviderId;
use std::io::IsTerminal;
use tile_source::DEFAULT_TILE_SOURCE;
use user_config::config_exists;

#[derive(Parser, Debug)]
#[command(
    name = "mapscii-live",
    version,
    about = "Classic Braille & ASCII terminal world map powered by live Google Maps, Apple Maps & OpenStreetMap data"
)]
struct Cli {
    /// Latitude of initial center
    #[arg(long = "latitude", alias = "lat", default_value_t = 52.51298, allow_hyphen_values = true)]
    latitude: f64,

    /// Longitude of initial center
    #[arg(long = "longitude", alias = "lon", default_value_t = 13.42012, allow_hyphen_values = true)]
    longitude: f64,

    /// Initial zoom level
    #[arg(short = 'z', long = "zoom")]
    zoom: Option<f64>,

    /// Fixed rendering width in columns
    #[arg(short = 'w', long = "width")]
    width: Option<u16>,

    /// Fixed rendering height in rows
    #[arg(short = 'r', long = "height")]
    height: Option<u16>,

    /// Disable Braille rendering and use ASCII block characters
    #[arg(long = "ascii", default_value_t = false)]
    ascii: bool,

    /// Render a single frame without interactive keyboard/mouse
    #[arg(short = 'H', long = "headless", default_value_t = false)]
    headless: bool,

    /// Live map data provider (google, apple, osm)
    #[arg(short = 'p', long = "provider")]
    provider: Option<String>,

    /// Color theme (dark, bright)
    #[arg(short = 't', long = "theme")]
    theme: Option<String>,

    /// Distance units (auto, mi, km)
    #[arg(short = 'u', long = "units")]
    units: Option<String>,

    /// TileJSON URL, {z}/{x}/{y}.pbf template, or prefix URL
    #[arg(long = "tile-source", alias = "tileSource", default_value = DEFAULT_TILE_SOURCE)]
    tile_source: String,

    /// Path to a custom Mapbox style JSON file
    #[arg(long = "style")]
    style: Option<String>,

    /// Run the interactive API keys & preferences setup wizard
    #[arg(long = "setup", default_value_t = false)]
    setup: bool,

    /// Skip the first-run setup wizard
    #[arg(long = "no-setup", default_value_t = false)]
    no_setup: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if cli.setup || (!config_exists() && !cli.no_setup && !cli.headless && is_tty) {
        setup_wizard::run_setup_wizard(!config_exists())?;
    }

    let provider_override = cli
        .provider
        .as_deref()
        .and_then(ProviderId::from_str_opt);

    let opts = AppOptions {
        initial_lat: cli.latitude,
        initial_lon: cli.longitude,
        initial_zoom: cli.zoom,
        fixed_width: cli.width,
        fixed_height: cli.height,
        use_braille: !cli.ascii,
        tile_source: cli.tile_source,
        custom_style_path: cli.style,
        provider_override,
        theme_override: cli.theme,
        units_override: cli.units,
    };

    let mut app = App::new(opts).await?;
    if cli.headless {
        app.run_headless().await
    } else {
        app.run_interactive().await
    }
}
