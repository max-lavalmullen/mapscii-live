use crate::geo::{
    base_zoom, clamp, fit_bounds_view, format_distance, ll2tile, normalize, tile2ll,
    tilesize_at_zoom, Bounds, LatLon, TileCoord,
};
use crate::overlay::{HitAction, ModalState, Overlay, OverlayState};
use crate::providers::{LiveLabel, PlaceResult, ProviderId, ProviderManager, RouteResult};
use crate::renderer::{ActiveRoute, Renderer, SearchPin};
use crate::setup_wizard::run_setup_wizard;
use crate::styler::Styler;
use crate::tile_source::TileSource;
use crate::user_config::{load_user_config, save_user_config, UserConfig};
use anyhow::Result;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyModifiers,
    MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{self, disable_raw_mode, enable_raw_mode};
use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, RwLock};

const MAX_ZOOM: f64 = 18.0;
const ZOOM_STEP: f64 = 0.25;
const TRAVEL_MODES: [&str; 4] = ["driving", "walking", "transit", "cycling"];
const UNIT_MODES: [&str; 3] = ["auto", "mi", "km"];

pub struct AppOptions {
    pub initial_lat: f64,
    pub initial_lon: f64,
    pub initial_zoom: Option<f64>,
    pub fixed_width: Option<u16>,
    pub fixed_height: Option<u16>,
    pub use_braille: bool,
    pub tile_source: String,
    pub custom_style_path: Option<String>,
    pub provider_override: Option<ProviderId>,
    pub theme_override: Option<String>,
    pub units_override: Option<String>,
}

enum BgEvent {
    LiveLabels {
        req_id: u64,
        provider: ProviderId,
        labels: Vec<LiveLabel>,
    },
    SearchResults(Result<Vec<PlaceResult>, String>),
    DirectionsReady(Result<ActiveRoute, String>),
    RouteModeUpdated(Result<RouteResult, String>),
}

struct DragState {
    start_col: u16,
    start_row: u16,
    center_tile: TileCoord,
}

pub struct App {
    cols: u16,
    rows: u16,
    fixed_width: Option<u16>,
    fixed_height: Option<u16>,
    center: LatLon,
    zoom: f64,
    min_zoom: f64,
    mouse_ll: Option<LatLon>,
    drag: Option<DragState>,

    user_config: UserConfig,
    theme_name: String,
    units: String,
    tile_source: Arc<TileSource>,
    renderer: Renderer,
    providers: Arc<RwLock<ProviderManager>>,
    overlay: Overlay,

    dropdown_open: bool,
    dropdown_index: usize,
    modal: Option<ModalState>,
    live_loading: bool,
    live_req_id: u64,
    pending_live_fetch_at: Option<Instant>,

    status_msg: Option<(String, Instant)>,
    bg_tx: mpsc::UnboundedSender<BgEvent>,
    bg_rx: mpsc::UnboundedReceiver<BgEvent>,
    should_quit: bool,
    needs_redraw: bool,
}

impl App {
    pub async fn new(opts: AppOptions) -> Result<Self> {
        let mut user_config = load_user_config();
        if let Some(p) = opts.provider_override {
            user_config.default_provider = p.as_str().to_string();
        }
        if let Some(u) = opts.units_override {
            user_config.units = u;
        }
        if let Some(t) = opts.theme_override {
            user_config.theme = t;
        }

        let (theme_name, styler) = if let Some(path) = &opts.custom_style_path {
            let text = std::fs::read_to_string(path)?;
            let s = Styler::from_json_str(&text)?;
            (s.name.clone(), Arc::new(s))
        } else if user_config.theme == "bright" {
            ("bright".to_string(), Arc::new(Styler::bright()))
        } else {
            ("dark".to_string(), Arc::new(Styler::dark()))
        };

        let tile_source = Arc::new(TileSource::new(&opts.tile_source, styler.clone(), true).await?);
        let (term_c, term_r) = terminal::size().unwrap_or((100, 30));
        let cols = opts.fixed_width.unwrap_or(term_c).max(20);
        let rows = opts.fixed_height.unwrap_or(term_r).max(8);

        let (width, height, min_zoom) = compute_canvas_dims(cols, rows, opts.fixed_width, opts.fixed_height);
        let zoom = opts.initial_zoom.unwrap_or(min_zoom).clamp(min_zoom, MAX_ZOOM);

        let renderer = Renderer::new(width, height, styler, opts.use_braille);
        let providers = Arc::new(RwLock::new(ProviderManager::new(&user_config)));
        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        Ok(Self {
            cols,
            rows,
            fixed_width: opts.fixed_width,
            fixed_height: opts.fixed_height,
            center: normalize(LatLon {
                lat: opts.initial_lat,
                lon: opts.initial_lon,
            }),
            zoom,
            min_zoom,
            mouse_ll: None,
            drag: None,
            units: user_config.units.clone(),
            user_config,
            theme_name,
            tile_source,
            renderer,
            providers,
            overlay: Overlay::new(),
            dropdown_open: false,
            dropdown_index: 0,
            modal: None,
            live_loading: false,
            live_req_id: 0,
            pending_live_fetch_at: None,
            status_msg: None,
            bg_tx,
            bg_rx,
            should_quit: false,
            needs_redraw: true,
        })
    }

    pub async fn run_headless(&mut self) -> Result<()> {
        let frame = self
            .renderer
            .draw_concurrent(&self.tile_source, self.center, self.zoom, "\n")
            .await;
        let mut stdout = io::stdout();
        stdout.write_all(frame.as_bytes())?;
        stdout.flush()?;
        Ok(())
    }

    pub async fn run_interactive(&mut self) -> Result<()> {
        enter_tui()?;

        // Initial welcome or key reminder
        let (init_name, init_status) = {
            let pm = self.providers.read().await;
            (pm.active_id.display_name(), pm.active_status())
        };
        if !init_status.ready {
            self.flash_status(format!("{}: {}", init_name, init_status.detail), 6);
        } else {
            self.flash_status(
                format!(
                    "MapSCII Live ({}) • Arrows/drag pan • a/z zoom • p provider • / search • d distance • ? help",
                    init_name
                ),
                5,
            );
        }

        self.schedule_live_labels(Duration::from_millis(120));
        self.redraw().await?;

        let result = self.event_loop().await;
        let _ = leave_tui();
        result
    }

    async fn event_loop(&mut self) -> Result<()> {
        loop {
            if self.should_quit {
                break;
            }

            // Drain completed background results
            while let Ok(msg) = self.bg_rx.try_recv() {
                self.handle_bg_event(msg).await;
            }

            // Expire temporary status banner
            if let Some((_, until)) = &self.status_msg {
                if Instant::now() >= *until {
                    self.status_msg = None;
                    self.write_footer().await?;
                }
            }

            // Fire debounced live-labels request
            if let Some(when) = self.pending_live_fetch_at {
                if Instant::now() >= when {
                    self.pending_live_fetch_at = None;
                    self.spawn_live_label_fetch().await;
                }
            }

            if self.needs_redraw {
                self.needs_redraw = false;
                self.redraw().await?;
            }

            if event::poll(Duration::from_millis(30))? {
                match event::read()? {
                    Event::Key(key) => self.handle_key(key).await?,
                    Event::Mouse(mouse) => self.handle_mouse(mouse).await?,
                    Event::Resize(c, r) => {
                        if self.fixed_width.is_none() {
                            self.cols = c.max(20);
                        }
                        if self.fixed_height.is_none() {
                            self.rows = r.max(8);
                        }
                        let (w, h, min_z) = compute_canvas_dims(
                            self.cols,
                            self.rows,
                            self.fixed_width,
                            self.fixed_height,
                        );
                        self.min_zoom = min_z;
                        self.zoom = clamp(self.zoom, self.min_zoom, MAX_ZOOM);
                        self.renderer.set_size(w, h);
                        self.renderer.last_draw = false;
                        self.needs_redraw = true;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    async fn handle_bg_event(&mut self, msg: BgEvent) {
        match msg {
            BgEvent::LiveLabels {
                req_id,
                provider,
                labels,
            } => {
                let active_id = self.providers.read().await.active_id;
                if req_id == self.live_req_id && provider == active_id {
                    self.live_loading = false;
                    self.renderer.live_labels = labels;
                    self.renderer.live_provider = provider;
                    self.needs_redraw = true;
                }
            }
            BgEvent::SearchResults(res) => {
                if let Some(ModalState::Search {
                    query,
                    results,
                    selected_index,
                    message,
                }) = &mut self.modal
                {
                    match res {
                        Ok(list) if list.is_empty() => {
                            *message = format!("No results found for \"{}\"", query);
                            results.clear();
                            self.needs_redraw = true;
                        }
                        Ok(list) if list.len() == 1 => {
                            let place = list.into_iter().next().unwrap();
                            self.jump_to_place(place);
                        }
                        Ok(list) => {
                            *results = list.into_iter().take(5).collect();
                            *selected_index = 0;
                            message.clear();
                            self.needs_redraw = true;
                        }
                        Err(e) => {
                            *message = e;
                            self.needs_redraw = true;
                        }
                    }
                }
            }
            BgEvent::DirectionsReady(res) => match res {
                Ok(active_route) => {
                    let dist_txt =
                        format_distance(active_route.result.distance_meters, &self.units);
                    let summary = format!(
                        "{} → {}: {}",
                        active_route.origin_name, active_route.destination_name, dist_txt
                    );
                    let fit_pts = if active_route.result.geometry.len() >= 2 {
                        active_route.result.geometry.clone()
                    } else {
                        vec![active_route.origin, active_route.destination]
                    };

                    if let Some((c, z)) = fit_bounds_view(
                        &fit_pts,
                        self.renderer.width,
                        self.renderer.height,
                        self.min_zoom,
                        MAX_ZOOM.min(15.5),
                        self.tile_source.max_tile_zoom,
                    ) {
                        self.center = normalize(c);
                        self.zoom = z;
                    }

                    self.modal = None;
                    self.renderer.search_pin = None;
                    self.renderer.route = Some(active_route);
                    self.flash_status(summary, 5);
                    self.needs_redraw = true;
                    self.schedule_live_labels(Duration::from_millis(150));
                }
                Err(e) => {
                    if let Some(ModalState::Directions { message, .. }) = &mut self.modal {
                        *message = e;
                    } else {
                        self.flash_status(e, 4);
                    }
                    self.needs_redraw = true;
                }
            },
            BgEvent::RouteModeUpdated(res) => match res {
                Ok(new_res) => {
                    let mode = new_res.mode.clone();
                    let prov = new_res.provider.clone();
                    let dist = format_distance(new_res.distance_meters, &self.units);
                    if let Some(route) = &mut self.renderer.route {
                        route.result = new_res;
                    }
                    self.flash_status(format!("{} via {}: {}", mode, prov, dist), 4);
                    self.needs_redraw = true;
                }
                Err(e) => {
                    self.flash_status(e, 4);
                    self.needs_redraw = true;
                }
            },
        }
    }

    async fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return Ok(());
        }

        if self.modal.is_some() {
            self.handle_modal_key(key).await;
            return Ok(());
        }

        if self.dropdown_open {
            self.handle_dropdown_key(key).await?;
            return Ok(());
        }

        let mut moved = false;
        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('a') | KeyCode::Char('+') | KeyCode::Char('=') => {
                self.zoom = clamp(self.zoom + ZOOM_STEP, self.min_zoom, MAX_ZOOM);
                moved = true;
            }
            KeyCode::Char('z') | KeyCode::Char('y') | KeyCode::Char('-') => {
                self.zoom = clamp(self.zoom - ZOOM_STEP, self.min_zoom, MAX_ZOOM);
                moved = true;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.move_by(0.0, -8.0 / 2.0_f64.powf(self.zoom));
                moved = true;
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.move_by(0.0, 8.0 / 2.0_f64.powf(self.zoom));
                moved = true;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_by(6.0 / 2.0_f64.powf(self.zoom), 0.0);
                moved = true;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_by(-6.0 / 2.0_f64.powf(self.zoom), 0.0);
                moved = true;
            }
            KeyCode::Char('c') => {
                self.renderer.use_braille = !self.renderer.use_braille;
                self.flash_status(
                    format!(
                        "Render mode: {}",
                        if self.renderer.use_braille {
                            "Braille"
                        } else {
                            "ASCII blocks"
                        }
                    ),
                    3,
                );
                self.needs_redraw = true;
            }
            KeyCode::Char('t') => {
                self.toggle_theme().await;
            }
            KeyCode::Char('p') | KeyCode::Tab => {
                self.dropdown_open = true;
                let list = self.providers.read().await.list();
                self.dropdown_index = list.iter().position(|p| p.active).unwrap_or(0);
                self.needs_redraw = true;
            }
            KeyCode::Char('/') => {
                self.modal = Some(ModalState::Search {
                    query: String::new(),
                    results: Vec::new(),
                    selected_index: 0,
                    message: String::new(),
                });
                self.needs_redraw = true;
            }
            KeyCode::Char('d') => {
                let current_mode = self
                    .renderer
                    .route
                    .as_ref()
                    .map(|r| r.result.mode.clone())
                    .unwrap_or_else(|| "driving".to_string());
                self.modal = Some(ModalState::Directions {
                    field: 1,
                    origin_text: String::new(),
                    dest_text: String::new(),
                    mode: current_mode,
                    message: String::new(),
                });
                self.needs_redraw = true;
            }
            KeyCode::Char('m') => {
                if self.renderer.route.is_some() {
                    self.cycle_route_mode().await;
                }
            }
            KeyCode::Char('u') => {
                let idx = UNIT_MODES
                    .iter()
                    .position(|&u| u == self.units)
                    .unwrap_or(0);
                self.units = UNIT_MODES[(idx + 1) % UNIT_MODES.len()].to_string();
                self.flash_status(format!("Distance units: {}", self.units), 3);
                self.needs_redraw = true;
            }
            KeyCode::Char('x') | KeyCode::Esc => {
                if self.renderer.route.is_some() || self.renderer.search_pin.is_some() {
                    self.renderer.route = None;
                    self.renderer.search_pin = None;
                    self.flash_status("Cleared route and pin".to_string(), 3);
                    self.needs_redraw = true;
                }
            }
            KeyCode::Char('K') => {
                self.open_setup_in_app().await?;
            }
            KeyCode::Char('?') => {
                self.modal = Some(ModalState::Help);
                self.needs_redraw = true;
            }
            _ => {}
        }

        if moved {
            self.needs_redraw = true;
            self.schedule_live_labels(Duration::from_millis(350));
        }
        Ok(())
    }

    async fn handle_dropdown_key(&mut self, key: KeyEvent) -> Result<()> {
        let list = self.providers.read().await.list();
        let total = list.len() + 1;

        match key.code {
            KeyCode::Esc | KeyCode::Char('p') | KeyCode::Tab => {
                self.dropdown_open = false;
                self.needs_redraw = true;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.dropdown_index = (self.dropdown_index + total - 1) % total;
                self.needs_redraw = true;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.dropdown_index = (self.dropdown_index + 1) % total;
                self.needs_redraw = true;
            }
            KeyCode::Char('1') => {
                self.dropdown_open = false;
                self.switch_provider(ProviderId::Google).await;
            }
            KeyCode::Char('2') => {
                self.dropdown_open = false;
                self.switch_provider(ProviderId::Apple).await;
            }
            KeyCode::Char('3') => {
                self.dropdown_open = false;
                self.switch_provider(ProviderId::Osm).await;
            }
            KeyCode::Char('K') => {
                self.dropdown_open = false;
                self.open_setup_in_app().await?;
            }
            KeyCode::Enter => {
                self.dropdown_open = false;
                if let Some(item) = list.get(self.dropdown_index) {
                    self.switch_provider(item.id).await;
                } else {
                    self.open_setup_in_app().await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn handle_modal_key(&mut self, key: KeyEvent) {
        if matches!(self.modal, Some(ModalState::Help)) {
            self.modal = None;
            self.needs_redraw = true;
            return;
        }

        if key.code == KeyCode::Esc {
            self.modal = None;
            self.needs_redraw = true;
            return;
        }

        let mut trigger_search: Option<String> = None;
        let mut jump_place: Option<PlaceResult> = None;
        let mut trigger_directions: Option<(String, String, String)> = None;

        match &mut self.modal {
            Some(ModalState::Search {
                query,
                results,
                selected_index,
                message,
            }) => match key.code {
                KeyCode::Enter => {
                    if !results.is_empty() && *selected_index < results.len() {
                        jump_place = Some(results[*selected_index].clone());
                    } else if !query.trim().is_empty() {
                        trigger_search = Some(query.trim().to_string());
                        *message = "Searching...".to_string();
                        self.needs_redraw = true;
                    }
                }
                KeyCode::Up if !results.is_empty() => {
                    *selected_index = (*selected_index + results.len() - 1) % results.len();
                    self.needs_redraw = true;
                }
                KeyCode::Down if !results.is_empty() => {
                    *selected_index = (*selected_index + 1) % results.len();
                    self.needs_redraw = true;
                }
                KeyCode::Backspace => {
                    query.pop();
                    results.clear();
                    message.clear();
                    self.needs_redraw = true;
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    query.push(c);
                    results.clear();
                    message.clear();
                    self.needs_redraw = true;
                }
                _ => {}
            },
            Some(ModalState::Directions {
                field,
                origin_text,
                dest_text,
                mode,
                message,
            }) => match key.code {
                KeyCode::Up | KeyCode::Down => {
                    *field = if *field == 0 { 1 } else { 0 };
                    self.needs_redraw = true;
                }
                KeyCode::Tab => {
                    let idx = TRAVEL_MODES.iter().position(|&m| m == mode).unwrap_or(0);
                    *mode = TRAVEL_MODES[(idx + 1) % TRAVEL_MODES.len()].to_string();
                    self.needs_redraw = true;
                }
                KeyCode::Enter => {
                    if *field == 0 {
                        *field = 1;
                        self.needs_redraw = true;
                    } else if dest_text.trim().is_empty() {
                        *message = "Enter a destination (e.g. \"JFK Airport\" or \"Paris\")"
                            .to_string();
                        self.needs_redraw = true;
                    } else {
                        trigger_directions = Some((
                            origin_text.trim().to_string(),
                            dest_text.trim().to_string(),
                            mode.clone(),
                        ));
                        *message = format!("Calculating {} route...", mode);
                        self.needs_redraw = true;
                    }
                }
                KeyCode::Backspace => {
                    if *field == 0 {
                        origin_text.pop();
                    } else {
                        dest_text.pop();
                    }
                    message.clear();
                    self.needs_redraw = true;
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    if *field == 0 {
                        origin_text.push(c);
                    } else {
                        dest_text.push(c);
                    }
                    message.clear();
                    self.needs_redraw = true;
                }
                _ => {}
            },
            _ => {}
        }

        if let Some(p) = jump_place {
            self.jump_to_place(p);
        } else if let Some(q) = trigger_search {
            self.spawn_search(q).await;
        } else if let Some((orig, dest, mode)) = trigger_directions {
            self.spawn_directions(orig, dest, mode).await;
        }
    }

    async fn handle_mouse(&mut self, ev: MouseEvent) -> Result<()> {
        // Crossterm coordinates are 0-based; our Overlay hit targets are 1-based
        let col1 = ev.column.saturating_add(1);
        let row1 = ev.row.saturating_add(1);

        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(action) = self.overlay.hit_test(col1, row1) {
                    self.handle_hit_action(action).await?;
                    return Ok(());
                }
                if self.dropdown_open {
                    self.dropdown_open = false;
                    self.needs_redraw = true;
                    return Ok(());
                }
                if self.modal.is_some() {
                    return Ok(());
                }
                let bz = base_zoom(self.zoom, self.tile_source.max_tile_zoom);
                self.drag = Some(DragState {
                    start_col: col1,
                    start_row: row1,
                    center_tile: ll2tile(self.center.lon, self.center.lat, bz),
                });
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.modal.is_some() || self.dropdown_open {
                    return Ok(());
                }
                if let Some(drag) = &self.drag {
                    let dx = (drag.start_col as f64 - col1 as f64) * 2.0;
                    let dy = (drag.start_row as f64 - row1 as f64) * 4.0;
                    let size = tilesize_at_zoom(self.zoom, self.tile_source.max_tile_zoom);
                    let bz = base_zoom(self.zoom, self.tile_source.max_tile_zoom);
                    let new_c = tile2ll(
                        drag.center_tile.x + dx / size,
                        drag.center_tile.y + dy / size,
                        bz,
                    );
                    self.center = normalize(new_c);
                    self.mouse_ll = Some(self.colrow2ll(col1, row1));
                    self.needs_redraw = true;
                    self.schedule_live_labels(Duration::from_millis(350));
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(drag) = self.drag.take() {
                    let moved = drag.start_col != col1 || drag.start_row != row1;
                    if !moved && self.modal.is_none() && !self.dropdown_open {
                        let ll = self.colrow2ll(col1, row1);
                        self.center = ll;
                        self.mouse_ll = Some(ll);
                        self.needs_redraw = true;
                        self.schedule_live_labels(Duration::from_millis(350));
                    }
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if self.modal.is_some() || self.dropdown_open {
                    return Ok(());
                }
                let dir = if matches!(ev.kind, MouseEventKind::ScrollUp) {
                    1.0
                } else {
                    -1.0
                };
                let target_ll = self.colrow2ll(col1, row1);
                self.zoom = clamp(self.zoom + ZOOM_STEP * dir, self.min_zoom, MAX_ZOOM);
                let after_ll = self.colrow2ll(col1, row1);
                let bz = base_zoom(self.zoom, self.tile_source.max_tile_zoom);
                let t_before = ll2tile(target_ll.lon, target_ll.lat, bz);
                let t_after = ll2tile(after_ll.lon, after_ll.lat, bz);
                let t_center = ll2tile(self.center.lon, self.center.lat, bz);
                self.center = normalize(tile2ll(
                    t_center.x - (t_after.x - t_before.x),
                    t_center.y - (t_after.y - t_before.y),
                    bz,
                ));
                self.mouse_ll = Some(self.colrow2ll(col1, row1));
                self.needs_redraw = true;
                self.schedule_live_labels(Duration::from_millis(350));
            }
            MouseEventKind::Moved => {
                if self.modal.is_none() && !self.dropdown_open {
                    self.mouse_ll = Some(self.colrow2ll(col1, row1));
                    self.write_footer().await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn handle_hit_action(&mut self, action: HitAction) -> Result<()> {
        match action {
            HitAction::ToggleDropdown => {
                self.modal = None;
                self.dropdown_open = !self.dropdown_open;
                if self.dropdown_open {
                    let list = self.providers.read().await.list();
                    self.dropdown_index = list.iter().position(|p| p.active).unwrap_or(0);
                }
                self.needs_redraw = true;
            }
            HitAction::SelectProvider(id) => {
                self.dropdown_open = false;
                self.switch_provider(id).await;
            }
            HitAction::OpenSetup => {
                self.dropdown_open = false;
                self.open_setup_in_app().await?;
            }
            HitAction::PickSearchResult(idx) => {
                if let Some(ModalState::Search { results, .. }) = &self.modal {
                    if let Some(p) = results.get(idx).cloned() {
                        self.jump_to_place(p);
                    }
                }
            }
        }
        Ok(())
    }

    async fn switch_provider(&mut self, id: ProviderId) {
        let status = {
            let mut pm = self.providers.write().await;
            pm.active_id = id;
            pm.status_of(id)
        };
        self.user_config.default_provider = id.as_str().to_string();
        let _ = save_user_config(&self.user_config);

        self.renderer.live_labels.clear();
        self.renderer.live_provider = id;

        if !status.ready {
            self.flash_status(format!("{}: {}", id.display_name(), status.detail), 6);
        } else {
            self.flash_status(
                format!("Switched to {} ({})", id.display_name(), status.mode),
                4,
            );
        }

        self.needs_redraw = true;
        self.schedule_live_labels(Duration::from_millis(60));

        if let Some(route) = &self.renderer.route {
            if status.ready {
                let mode = route.result.mode.clone();
                self.recompute_route_mode(mode).await;
            }
        }
    }

    async fn open_setup_in_app(&mut self) -> Result<()> {
        let _ = leave_tui();
        let wizard_res = run_setup_wizard(false);
        enter_tui()?;

        if wizard_res.is_ok() {
            self.user_config = load_user_config();
            self.units = self.user_config.units.clone();
            let mut pm = self.providers.write().await;
            pm.update_config(&self.user_config);
            if let Some(p) = ProviderId::from_str_opt(&self.user_config.default_provider) {
                pm.active_id = p;
            }
        }
        self.renderer.last_draw = false;
        self.needs_redraw = true;
        self.schedule_live_labels(Duration::from_millis(100));
        Ok(())
    }

    async fn toggle_theme(&mut self) {
        self.theme_name = if self.theme_name == "dark" {
            "bright".to_string()
        } else {
            "dark".to_string()
        };
        let styler = if self.theme_name == "bright" {
            Arc::new(Styler::bright())
        } else {
            Arc::new(Styler::dark())
        };
        self.tile_source.set_styler(styler.clone()).await;
        self.renderer.set_styler(styler);
        self.flash_status(format!("Theme: {}", self.theme_name), 3);
        self.needs_redraw = true;
    }

    fn jump_to_place(&mut self, place: PlaceResult) {
        self.modal = None;
        self.center = normalize(place.coord);
        self.zoom = clamp(self.zoom.max(12.5), self.min_zoom, MAX_ZOOM);
        self.renderer.search_pin = Some(SearchPin {
            name: place.name.clone(),
            coord: place.coord,
        });
        self.flash_status(format!("Jumped to {}", place.name), 4);
        self.needs_redraw = true;
        self.schedule_live_labels(Duration::from_millis(80));
    }

    async fn spawn_search(&self, query: String) {
        let providers = self.providers.clone();
        let center = self.center;
        let tx = self.bg_tx.clone();
        tokio::spawn(async move {
            let pm = providers.read().await;
            let id = pm.active_id;
            let res = pm
                .search(id, &query, center)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::SearchResults(res));
        });
    }

    async fn spawn_directions(&self, origin_q: String, dest_q: String, mode: String) {
        let providers = self.providers.clone();
        let center = self.center;
        let tx = self.bg_tx.clone();
        tokio::spawn(async move {
            let pm = providers.read().await;
            let id = pm.active_id;

            let (origin, origin_name) = if !origin_q.is_empty() {
                match pm.search(id, &origin_q, center).await {
                    Ok(list) if !list.is_empty() => (list[0].coord, list[0].name.clone()),
                    Ok(_) => {
                        let _ = tx.send(BgEvent::DirectionsReady(Err(format!(
                            "Origin not found: \"{}\"",
                            origin_q
                        ))));
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::DirectionsReady(Err(e.to_string())));
                        return;
                    }
                }
            } else {
                let rev = pm
                    .reverse_geocode(id, center)
                    .await
                    .unwrap_or_else(|| "Center".to_string());
                (center, rev)
            };

            let (dest, dest_name) = match pm.search(id, &dest_q, origin).await {
                Ok(list) if !list.is_empty() => (list[0].coord, list[0].name.clone()),
                Ok(_) => {
                    let _ = tx.send(BgEvent::DirectionsReady(Err(format!(
                        "Destination not found: \"{}\"",
                        dest_q
                    ))));
                    return;
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::DirectionsReady(Err(e.to_string())));
                    return;
                }
            };

            let route_res = pm
                .get_directions(id, origin, dest, &mode)
                .await
                .map(|result| ActiveRoute {
                    origin,
                    destination: dest,
                    origin_name,
                    destination_name: dest_name,
                    result,
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::DirectionsReady(route_res));
        });
    }

    async fn cycle_route_mode(&mut self) {
        let Some(route) = &self.renderer.route else {
            return;
        };
        let idx = TRAVEL_MODES
            .iter()
            .position(|&m| m == route.result.mode)
            .unwrap_or(0);
        let next_mode = TRAVEL_MODES[(idx + 1) % TRAVEL_MODES.len()].to_string();
        self.flash_status(format!("Recalculating {} route...", next_mode), 3);
        self.recompute_route_mode(next_mode).await;
    }

    async fn recompute_route_mode(&self, mode: String) {
        let Some(route) = &self.renderer.route else {
            return;
        };
        let origin = route.origin;
        let dest = route.destination;
        let providers = self.providers.clone();
        let tx = self.bg_tx.clone();
        tokio::spawn(async move {
            let pm = providers.read().await;
            let id = pm.active_id;
            let res = pm
                .get_directions(id, origin, dest, &mode)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::RouteModeUpdated(res));
        });
    }

    fn schedule_live_labels(&mut self, delay: Duration) {
        self.pending_live_fetch_at = Some(Instant::now() + delay);
    }

    async fn spawn_live_label_fetch(&mut self) {
        let (active_id, ready) = {
            let pm = self.providers.read().await;
            (pm.active_id, pm.active_status().ready)
        };
        if active_id == ProviderId::Osm || !ready {
            self.live_loading = false;
            return;
        }

        self.live_req_id += 1;
        let req_id = self.live_req_id;
        self.live_loading = true;
        let _ = self.render_overlays_only().await;

        let bounds = self.viewport_bounds();
        let zoom = self.zoom;
        let providers = self.providers.clone();
        let tx = self.bg_tx.clone();

        tokio::spawn(async move {
            let pm = providers.read().await;
            let labels = pm.fetch_viewport_labels(active_id, bounds, zoom).await;
            let _ = tx.send(BgEvent::LiveLabels {
                req_id,
                provider: active_id,
                labels,
            });
        });
    }

    async fn redraw(&mut self) -> Result<()> {
        let frame = self
            .renderer
            .draw_concurrent(&self.tile_source, self.center, self.zoom, "\n\r")
            .await;
        let hud = self.build_overlay().await;
        let footer = self.build_footer().await;

        let mut stdout = io::stdout();
        stdout.write_all(frame.as_bytes())?;
        stdout.write_all(hud.as_bytes())?;
        write!(stdout, "\x1B[{};1H\x1B[0m\x1B[K{}", self.rows, footer)?;
        stdout.flush()?;
        Ok(())
    }

    async fn render_overlays_only(&mut self) -> Result<()> {
        let hud = self.build_overlay().await;
        let footer = self.build_footer().await;
        let mut stdout = io::stdout();
        stdout.write_all(hud.as_bytes())?;
        write!(stdout, "\x1B[{};1H\x1B[0m\x1B[K{}", self.rows, footer)?;
        stdout.flush()?;
        Ok(())
    }

    async fn write_footer(&self) -> Result<()> {
        let footer = self.build_footer().await;
        let mut stdout = io::stdout();
        write!(stdout, "\x1B[{};1H\x1B[0m\x1B[K{}", self.rows, footer)?;
        stdout.flush()?;
        Ok(())
    }

    async fn build_overlay(&mut self) -> String {
        let (active_id, active_status, providers) = {
            let pm = self.providers.read().await;
            (pm.active_id, pm.active_status(), pm.list())
        };
        self.overlay.render(&OverlayState {
            cols: self.cols,
            rows: self.rows,
            active_id,
            active_status: &active_status,
            providers: &providers,
            dropdown_open: self.dropdown_open,
            dropdown_index: self.dropdown_index,
            live_loading: self.live_loading,
            modal: self.modal.as_ref(),
            route: self.renderer.route.as_ref(),
            units: &self.units,
        })
    }

    async fn build_footer(&self) -> String {
        let max_cols = (self.cols as usize).saturating_sub(1);
        let text = if let Some((msg, _)) = &self.status_msg {
            msg.clone()
        } else {
            let prov_name = self.providers.read().await.active_id.display_name();
            let mut s = format!(
                "center: {:.3}, {:.3}  zoom: {:.2} ",
                self.center.lat, self.center.lon, self.zoom
            );
            if let Some(m) = self.mouse_ll {
                s.push_str(&format!(" mouse: {:.3}, {:.3} ", m.lat, m.lon));
            }
            s.push_str(&format!(
                "| {} | [/] search [d] distance [p] provider [?] help",
                prov_name
            ));
            s
        };
        if text.chars().count() > max_cols {
            text.chars().take(max_cols).collect()
        } else {
            text
        }
    }

    fn flash_status(&mut self, text: String, secs: u64) {
        self.status_msg = Some((text, Instant::now() + Duration::from_secs(secs)));
    }

    fn move_by(&mut self, d_lat: f64, d_lon: f64) {
        self.center = normalize(LatLon {
            lat: self.center.lat + d_lat,
            lon: self.center.lon + d_lon,
        });
    }

    fn colrow2ll(&self, col1: u16, row1: u16) -> LatLon {
        let proj_x = (col1 as f64 - 0.5) * 2.0;
        let proj_y = (row1 as f64 - 0.5) * 4.0;
        let size = tilesize_at_zoom(self.zoom, self.tile_source.max_tile_zoom);
        let dx = proj_x - self.renderer.width as f64 / 2.0;
        let dy = proj_y - self.renderer.height as f64 / 2.0;
        let bz = base_zoom(self.zoom, self.tile_source.max_tile_zoom);
        let c_tile = ll2tile(self.center.lon, self.center.lat, bz);
        normalize(tile2ll(c_tile.x + dx / size, c_tile.y + dy / size, bz))
    }

    fn viewport_bounds(&self) -> Bounds {
        let nw = self.colrow2ll(1, 1);
        let se = self.colrow2ll(
            (self.renderer.width / 2) as u16,
            (self.renderer.height / 4) as u16,
        );
        Bounds {
            north: nw.lat.max(se.lat),
            south: nw.lat.min(se.lat),
            west: nw.lon,
            east: se.lon,
        }
    }
}

fn compute_canvas_dims(
    cols: u16,
    rows: u16,
    fixed_w: Option<u16>,
    fixed_h: Option<u16>,
) -> (usize, usize, f64) {
    let w = if let Some(fw) = fixed_w {
        fw as usize * 2
    } else {
        ((cols as usize) >> 1) << 2
    }
    .max(4);

    let h = if let Some(fh) = fixed_h {
        fh as usize * 4
    } else {
        (rows as usize * 4).saturating_sub(4)
    }
    .max(8);

    let min_zoom = (4.0 - (4096.0 / w as f64).ln() / std::f64::consts::LN_2).max(0.5);
    (w, h, min_zoom)
}

fn enter_tui() -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, Hide, EnableMouseCapture)?;
    stdout.flush()?;
    Ok(())
}

fn leave_tui() -> Result<()> {
    let mut stdout = io::stdout();
    let _ = execute!(stdout, DisableMouseCapture, Show);
    let _ = stdout.write_all(b"\x1B[0m\n");
    let _ = stdout.flush();
    disable_raw_mode()?;
    Ok(())
}
