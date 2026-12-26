use crate::user_config::{config_path, load_raw_config, mask_secret, save_user_config, UserConfig};
use anyhow::Result;
use std::io::{self, Write};
use std::path::Path;

const RESET: &str = "\x1B[0m";
const BOLD: &str = "\x1B[1m";
const DIM: &str = "\x1B[2m";
const CYAN: &str = "\x1B[36m";
const GREEN: &str = "\x1B[32m";
const YELLOW: &str = "\x1B[33m";
const WHITE: &str = "\x1B[37m";

fn prompt(label: &str) -> Result<String> {
    print!("{}", label);
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn expand_home(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().into_owned();
        }
    }
    p.to_string()
}

pub fn run_setup_wizard(is_first_run: bool) -> Result<UserConfig> {
    let mut current = load_raw_config();

    print!("\x1B[2J\x1B[H");
    println!(
        "{}{}╔══════════════════════════════════════════════════════════════╗{}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}{}║               MapSCII Live — API & Provider Setup            ║{}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}{}╚══════════════════════════════════════════════════════════════╝{}",
        BOLD, CYAN, RESET
    );
    println!();

    if is_first_run {
        println!(
            "{}Welcome to MapSCII Live!{} Bring your own Google Maps and/or Apple Maps",
            WHITE, RESET
        );
        println!("API keys for live place names, search, and route distances.");
    } else {
        println!(
            "{}Update your local MapSCII Live API keys and preferences.{}",
            WHITE, RESET
        );
    }
    println!(
        "{}Keys are saved privately to {} (chmod 600).{}",
        DIM,
        config_path().display(),
        RESET
    );
    println!(
        "{}Press Enter at any step to keep the current value or skip.{}\n",
        DIM, RESET
    );

    // 1. Google Maps
    println!(
        "{}{}1. Google Maps (Live Places, Geocoding & Route Distances){}",
        BOLD, YELLOW, RESET
    );
    println!(
        "{}   Recommended Google Cloud APIs: Places API (New), Geocoding API, Routes API{}",
        DIM, RESET
    );
    println!(
        "{}   Current key: {}{}",
        DIM,
        mask_secret(&current.google.api_key),
        RESET
    );
    let g_key = prompt(&format!(
        "   Google Maps API Key {}(paste key, Enter to keep/skip, 'clear' to remove){}: ",
        DIM, RESET
    ))?;
    if g_key.eq_ignore_ascii_case("clear") {
        current.google.api_key.clear();
    } else if !g_key.is_empty() {
        current.google.api_key = g_key;
    }
    println!();

    // 2. Apple Maps
    println!(
        "{}{}2. Apple Maps (Live Search, POIs & Directions){}",
        BOLD, YELLOW, RESET
    );
    let is_mac = cfg!(target_os = "macos");
    if is_mac {
        println!(
            "   {}[1]{} Native macOS MapKit {}(zero-key — works out of the box on macOS){}",
            GREEN, RESET, DIM, RESET
        );
        println!(
            "   {}[2]{} Apple Maps Server API {}(Team ID + Key ID + .p8 private key, or JWT token){}",
            GREEN, RESET, DIM, RESET
        );
        println!(
            "   {}[3]{} Keep current {}(mode: {}){}",
            GREEN, RESET, DIM, current.apple.mode, RESET
        );
        let choice = prompt("   Choose Apple Maps mode [1/2/3] (default 3): ")?;
        if choice == "1" {
            current.apple.mode = "native-macos".to_string();
        } else if choice == "2" {
            current.apple.mode = "server".to_string();
            prompt_apple_server_creds(&mut current)?;
        }
    } else {
        println!(
            "{}   Apple Maps Server API requires an Apple Developer Maps key (.p8) or JWT token.{}",
            DIM, RESET
        );
        let want = prompt("   Configure Apple Maps Server API now? [y/N]: ")?;
        if want.eq_ignore_ascii_case("y") || want.eq_ignore_ascii_case("yes") {
            current.apple.mode = "server".to_string();
            prompt_apple_server_creds(&mut current)?;
        }
    }
    println!();

    // 3. Default Provider
    let suggested = if !current.google.api_key.is_empty() {
        "google"
    } else if is_mac || !current.apple.token.is_empty() || !current.apple.team_id.is_empty() {
        "apple"
    } else {
        "osm"
    };
    let default_num = match suggested {
        "google" => "1",
        "apple" => "2",
        _ => "3",
    };

    println!(
        "{}{}3. Default Live Provider{} {}(switch anytime from the top-right dropdown){}",
        BOLD, YELLOW, RESET, DIM, RESET
    );
    println!(
        "   {}[1]{} Google Maps (Live){}",
        GREEN,
        RESET,
        if current.google.api_key.is_empty() {
            format!(" {}(no key set){}", DIM, RESET)
        } else {
            String::new()
        }
    );
    println!(
        "   {}[2]{} Apple Maps (Live){}",
        GREEN,
        RESET,
        if is_mac {
            format!(" {}(macOS MapKit ready){}", DIM, RESET)
        } else {
            String::new()
        }
    );
    println!(
        "   {}[3]{} OpenStreetMap (Live — zero-key OpenFreeMap + OSRM)",
        GREEN, RESET
    );
    let prov = prompt(&format!(
        "   Choose default [1/2/3] (default {}): ",
        default_num
    ))?;
    current.default_provider = match prov.as_str() {
        "1" => "google".to_string(),
        "2" => "apple".to_string(),
        "3" => "osm".to_string(),
        _ => suggested.to_string(),
    };
    println!();

    // 4. Distance Units
    println!("{}{}4. Distance Units{}", BOLD, YELLOW, RESET);
    println!(
        "   {}[1]{} Both mi & km (auto)   {}[2]{} Miles (mi)   {}[3]{} Kilometers (km)",
        GREEN, RESET, GREEN, RESET, GREEN, RESET
    );
    let unit_choice = prompt("   Choose units [1/2/3] (default 1): ")?;
    match unit_choice.as_str() {
        "2" => current.units = "mi".to_string(),
        "3" => current.units = "km".to_string(),
        "1" => current.units = "auto".to_string(),
        _ if current.units.is_empty() => current.units = "auto".to_string(),
        _ => {}
    }

    save_user_config(&current)?;
    println!();
    println!(
        "{}✓ Saved configuration to {}{}",
        GREEN,
        config_path().display(),
        RESET
    );
    println!("{}  Launching MapSCII Live...{}", DIM, RESET);

    Ok(current)
}

fn prompt_apple_server_creds(current: &mut UserConfig) -> Result<()> {
    println!(
        "{}   Option A: Paste an Apple Maps Server API JWT token directly{}",
        DIM, RESET
    );
    println!(
        "{}   Option B: Leave token blank and provide Team ID + Key ID + .p8 key path{}",
        DIM, RESET
    );

    let tok = prompt(&format!(
        "   Apple Maps JWT Token {}(current: {}, Enter to skip, 'clear' to remove){}: ",
        DIM,
        mask_secret(&current.apple.token),
        RESET
    ))?;
    if tok.eq_ignore_ascii_case("clear") {
        current.apple.token.clear();
    } else if !tok.is_empty() {
        current.apple.token = tok;
        return Ok(());
    }

    let team = prompt(&format!(
        "   Apple Developer Team ID {}(current: {}){}: ",
        DIM,
        if current.apple.team_id.is_empty() {
            "none"
        } else {
            &current.apple.team_id
        },
        RESET
    ))?;
    if !team.is_empty() {
        current.apple.team_id = team;
    }

    let key_id = prompt(&format!(
        "   Apple Maps Key ID {}(current: {}){}: ",
        DIM,
        if current.apple.key_id.is_empty() {
            "none"
        } else {
            &current.apple.key_id
        },
        RESET
    ))?;
    if !key_id.is_empty() {
        current.apple.key_id = key_id;
    }

    let key_path = prompt(&format!(
        "   Path to .p8 Private Key {}(current: {}){}: ",
        DIM,
        if current.apple.private_key_path.is_empty() {
            "none"
        } else {
            &current.apple.private_key_path
        },
        RESET
    ))?;
    if !key_path.is_empty() {
        let expanded = expand_home(&key_path);
        if !Path::new(&expanded).exists() {
            println!(
                "   {}⚠ Note: File not found at {} (saved path anyway){}",
                YELLOW, expanded, RESET
            );
        }
        current.apple.private_key_path = expanded;
    }
    Ok(())
}
