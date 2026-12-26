# MapSCII Live

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](./LICENSE)
[![Written in Rust](https://img.shields.io/badge/Rust-native%20binary-orange.svg)](https://www.rust-lang.org/)
[![Homebrew Tap](https://img.shields.io/badge/Homebrew-max--lavalmullen%2Ftap-blue.svg)](https://github.com/max-lavalmullen/homebrew-tap)

> Blazing-fast **native Rust** Braille & ASCII terminal world map — hooked up to **live Google Maps, Apple Maps, and OpenStreetMap** data, with a clickable provider dropdown, live place search, and Google Maps-style route distances.

Inspired by the open-source MIT-licensed [MapSCII](https://github.com/rastapasta/mapscii) by Michael Straßburger, completely refactored in **Rust** as a single self-contained native binary with zero runtime dependencies, upgraded from static 2016 tiles to always-fresh live vector geometry plus live Google Maps and Apple Maps place names, search, and directions.

---

## Install

### Homebrew (macOS & Linux — Recommended)
```bash
brew install max-lavalmullen/tap/mapscii-live
mapscii-live
```
*(Or tap first: `brew tap max-lavalmullen/tap && brew install mapscii-live`)*

On Apple Silicon macOS, Homebrew installs the prebuilt native binary directly with zero build dependencies.

### Cargo (Any OS with Rust)
```bash
cargo install --git https://github.com/max-lavalmullen/mapscii-live
mapscii-live
```

### From Source
```bash
git clone https://github.com/max-lavalmullen/mapscii-live.git
cd mapscii-live
cargo build --release
./target/release/mapscii-live
```

On first launch, MapSCII Live opens a short CLI setup wizard where you can enter your own Google Maps / Apple Maps credentials (or press Enter to skip and use macOS Native MapKit / OpenStreetMap Live immediately).

---

## Features

- **Native Rust Performance** — Single self-contained binary with pure-Rust MVT protobuf decoding, `earcutr` polygon triangulation, async Tokio tile loading, and `crossterm` rendering.
- **Exact Classic MapSCII Look & Feel** — Crisp Unicode Braille & ASCII block rendering, dark & bright themes, mouse drag, scroll-to-cursor zoom, click-to-center, and arrow / Vim (`h j k l`) navigation.
- **Interactive Provider Dropdown (`p` / `Tab` / click top-right)** — Switch live data providers on the fly right from the top-right dropdown pill:
  - **Google Maps (Live)** — Live place names, neighborhoods, landmarks, search, and traffic-aware route distances via Google Places API (New), Geocoding API, and Routes API.
  - **Apple Maps (Live)** — Live POIs, search, and directions via **Apple Maps Server API** (cross-platform pure-Rust ES256 JWT signing from `.p8` key) or **Native macOS MapKit** (zero-key on macOS!).
  - **OpenStreetMap (Live)** — Always-fresh weekly [OpenFreeMap](https://openfreemap.org/) vector tiles + Nominatim search + OSRM routing with zero API keys.
- **Google Maps-Style Distance & Directions (`d`)** — Measure driving, walking, transit, or cycling distance & travel time (plus direct great-circle distance) between any origin and destination, with the live route polyline and `A` / `B` pins drawn directly on the Braille map.
- **Bring Your Own Keys (First-Run CLI Wizard)** — On first launch (or anytime with `--setup` or `Shift+K`), a simple CLI setup saves your personal API keys privately to `~/.config/mapscii-live/config.json` (`chmod 600`). No shared keys are ever bundled.

---

## API Key Setup (Bring Your Own Keys)

Run the setup wizard anytime with `mapscii-live --setup`, or press `K` (`Shift+K`) inside the map.

### Google Maps
1. Create an API key in [Google Cloud Console](https://console.cloud.google.com/google/maps-apis/credentials).
2. Enable:
   - **Places API (New)** (live place names & search)
   - **Geocoding API** (city/region names & fallback search)
   - **Routes API** (or legacy Directions API, for distance & ETA)
3. Paste your key in the setup wizard, or set the environment variable:
   ```bash
   export GOOGLE_MAPS_API_KEY="your-key-here"
   ```

### Apple Maps
- **On macOS**: Works **out of the box** via Apple's official native `MapKit.framework` (zero keys required!).
- **Cross-platform (Apple Maps Server API)**:
  1. In your Apple Developer account, create a Maps ID and private `.p8` key.
  2. Enter your Team ID, Key ID, and `.p8` file path (or direct JWT token) in the setup wizard, or set:
     ```bash
     export APPLE_MAPS_TEAM_ID="YOUR_TEAM_ID"
     export APPLE_MAPS_KEY_ID="YOUR_KEY_ID"
     export APPLE_MAPS_PRIVATE_KEY_PATH="/path/to/AuthKey_XXXX.p8"
     # Or provide a pre-signed JWT directly:
     export APPLE_MAPS_TOKEN="your-jwt-token"
     ```

---

## Controls & Shortcuts

| Input | Action |
|---|---|
| `Arrows` / `h j k l` / Mouse drag | Pan the map |
| `a` / `z` or `+` / `-` or Scroll wheel | Zoom in / out |
| Left click | Center map at cursor (or click top-right dropdown) |
| `p` / `Tab` | Open **Provider Dropdown** (Google Maps / Apple Maps / OSM) |
| `/` | **Search** places live & jump |
| `d` | **Distance & Directions** (`A → B` route line + ETA + straight-line distance) |
| `m` | Cycle travel mode (`Driving` → `Walking` → `Transit` → `Cycling`) |
| `u` | Toggle distance units (`mi + km`, `mi`, `km`) |
| `x` / `Esc` | Clear active route or search pin |
| `c` | Toggle Braille / ASCII block rendering |
| `t` | Toggle Dark / Bright theme |
| `K` (`Shift+K`) | Open API Keys & Preferences setup |
| `?` | Show controls overlay |
| `q` / `Ctrl+C` | Quit |

---

## CLI Options

```bash
mapscii-live [options]

  --lat, --latitude    Initial latitude (default: 52.51298)
  --lon, --longitude   Initial longitude (default: 13.42012)
  -z, --zoom           Initial zoom level
  -p, --provider       Live provider: google | apple | osm
  -t, --theme          Color theme: dark | bright
  -u, --units          Distance units: auto | mi | km
  --ascii              Use ASCII block characters instead of Braille
  -w, --width          Fixed width in columns
  -r, --height         Fixed height in rows
  -H, --headless       Render a single frame without interactive input
  --setup              Run the interactive API key setup wizard
  --no-setup           Skip first-run setup wizard
  --tile-source        Custom TileJSON URL or {z}/{x}/{y}.pbf template
  --style              Path to custom Mapbox style JSON file
  -V, --version        Print version
```

---

## Open Source License

MIT License — see [LICENSE](./LICENSE).

MapSCII Live is inspired by the original [MapSCII](https://github.com/rastapasta/mapscii) by Michael Straßburger and contributors, and uses [OpenFreeMap](https://openfreemap.org/) / OpenStreetMap vector tile geometry.
