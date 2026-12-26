/*
  MapSCII Live — Terminal Map Viewer
  Classic MapSCII experience powered by live Google Maps, Apple Maps, and OpenStreetMap data.
  Based on MapSCII by Michael Strassburger <codepoet@cpan.org>
*/
'use strict';
const fs = require('fs');
const path = require('path');
const keypress = require('keypress');
const TermMouse = require('term-mouse');

const Renderer = require('./Renderer');
const TileSource = require('./TileSource');
const ProviderManager = require('./providers/ProviderManager');
const Overlay = require('./ui/Overlay');
const { loadUserConfig, saveUserConfig } = require('./userConfig');
const { runSetupWizard } = require('./setupWizard');
const utils = require('./utils');
let config = require('./config');

const TRAVEL_MODES = ['driving', 'walking', 'transit', 'cycling'];
const UNIT_MODES = ['auto', 'mi', 'km'];

class Mapscii {
  constructor(options = {}) {
    this.width = null;
    this.height = null;
    this.mouse = null;

    this.mouseDragging = false;
    this.mousePosition = { x: 0, y: 0 };

    this.tileSource = null;
    this.renderer = null;
    this.overlay = new Overlay();

    this.zoom = 0;
    this.minZoom = null;

    this.userConfig = loadUserConfig();
    if (options.provider) {
      this.userConfig.defaultProvider = options.provider;
    }
    if (options.units) {
      this.userConfig.units = options.units;
    }
    if (options.theme) {
      this.userConfig.theme = options.theme;
    }

    this.providerManager = new ProviderManager(this.userConfig);

    config = Object.assign(config, options);
    if (!options.styleFile && this.userConfig.theme === 'bright') {
      config.styleFile = path.join(config.stylesDir, 'bright.json');
    }

    this.themeName = path.basename(config.styleFile, '.json') || 'dark';
    this.units = this.userConfig.units || 'auto';

    this.center = {
      lat: config.initialLat,
      lon: config.initialLon,
    };

    // Interactive HUD state
    this.dropdownOpen = false;
    this.dropdownIndex = 0;
    this.modal = null; // { type: 'search' | 'directions' | 'help', ... }
    this.route = null;
    this.searchPin = null;

    // Live label refresh state
    this.liveStatus = 'idle';
    this._liveLabelTimer = null;
    this._liveLabelReqId = 0;
    this._statusMessage = null;
    this._statusTimer = null;
    this._pendingRedraw = false;
    this._suspended = false;
    this._boundKeyHandler = null;
    this._boundResizeHandler = null;
  }

  async init() {
    this._initTileSource();
    this._initRenderer();

    if (!config.headless) {
      this._initKeyboard();
      this._initMouse();
      this._write('\x1B[?25l'); // Hide cursor for crisp map rendering
    }

    await this._draw();
    this._scheduleLiveLabels(150);

    const active = this.providerManager.getActive();
    const st = active.getStatus();
    if (!st.ready) {
      this._flashStatus(`${active.name}: ${st.detail}`);
    } else {
      this._flashStatus(
        `MapSCII Live (${active.name}) • Arrows/drag pan • a/z zoom • p provider • / search • d distance • ? help`,
        5000
      );
    }
  }

  cleanup() {
    if (this._liveLabelTimer) clearTimeout(this._liveLabelTimer);
    if (this._statusTimer) clearTimeout(this._statusTimer);
    if (this.mouse) {
      try {
        this.mouse.stop();
      } catch {
        // Ignore
      }
    }
    if (!config.headless) {
      if (config.input.setRawMode) {
        try {
          config.input.setRawMode(false);
        } catch {
          // Ignore
        }
      }
      this._write('\x1B[0m\x1B[?25h\n');
    }
  }

  _initTileSource() {
    this.tileSource = new TileSource();
    this.tileSource.init(config.source);
  }

  _initKeyboard() {
    keypress(config.input);
    if (config.input.setRawMode) {
      config.input.setRawMode(true);
    }
    config.input.resume();

    this._boundKeyHandler = (ch, key) => {
      if (this._suspended) return;
      this._onKey(ch, key);
    };
    config.input.on('keypress', this._boundKeyHandler);
  }

  _initMouse() {
    this.mouse = TermMouse({
      input: config.input,
      output: config.output,
    });
    this.mouse.start();

    this.mouse.on('click', (event) => {
      if (!this._suspended) this._onClick(event);
    });
    this.mouse.on('scroll', (event) => {
      if (!this._suspended) this._onMouseScroll(event);
    });
    this.mouse.on('move', (event) => {
      if (!this._suspended) this._onMouseMove(event);
    });
  }

  _initRenderer() {
    const style = JSON.parse(fs.readFileSync(config.styleFile, 'utf8'));
    this.renderer = new Renderer(config.output, this.tileSource, style);

    this._boundResizeHandler = () => {
      if (this._suspended) return;
      this._resizeRenderer();
      this._draw();
    };
    config.output.on('resize', this._boundResizeHandler);

    this._resizeRenderer();
    this.zoom = config.initialZoom !== null ? config.initialZoom : this.minZoom;
  }

  _resizeRenderer() {
    const cols = (config.size && config.size.width) || config.output.columns || 80;
    const rows = (config.size && config.size.height) || config.output.rows || 24;
    this.termCols = cols;
    this.termRows = rows;

    this.width = config.size && config.size.width ? config.size.width * 2 : (cols >> 1) << 2;
    this.height = config.size && config.size.height ? config.size.height * 4 : Math.max(8, rows * 4 - 4);

    this.minZoom = Math.max(0.5, 4 - Math.log(4096 / this.width) / Math.LN2);
    this.renderer.setSize(this.width, this.height);
  }

  _colrow2ll(x, y) {
    const projected = {
      x: (x - 0.5) * 2,
      y: (y - 0.5) * 4,
    };

    const size = utils.tilesizeAtZoom(this.zoom);
    const dx = projected.x - this.width / 2;
    const dy = projected.y - this.height / 2;

    const z = utils.baseZoom(this.zoom);
    const center = utils.ll2tile(this.center.lon, this.center.lat, z);

    return utils.normalize(utils.tile2ll(center.x + dx / size, center.y + dy / size, z));
  }

  _getViewportBounds() {
    const nw = this._colrow2ll(1, 1);
    const se = this._colrow2ll(this.width / 2, this.height / 4);
    return {
      north: Math.max(nw.lat, se.lat),
      south: Math.min(nw.lat, se.lat),
      west: nw.lon,
      east: se.lon,
    };
  }

  _updateMousePosition(event) {
    this.mousePosition = this._colrow2ll(event.x, event.y);
  }

  _onClick(event) {
    // Check interactive HUD hit targets first (dropdown pill, menu items, search results)
    const hit = this.overlay.hitTest(event.x, event.y);
    if (hit) {
      this._handleHitTarget(hit);
      return;
    }

    // Clicking outside an open dropdown closes it
    if (this.dropdownOpen) {
      this.dropdownOpen = false;
      this._draw();
      return;
    }

    if (this.modal) {
      return;
    }

    if (event.x < 0 || event.x > this.width / 2 || event.y < 0 || event.y > this.height / 4) {
      return;
    }

    this._updateMousePosition(event);

    if (this.mouseDragging && event.button === 'left') {
      this.mouseDragging = false;
    } else {
      this.setCenter(this.mousePosition.lat, this.mousePosition.lon);
    }

    this._draw();
    this._scheduleLiveLabels();
  }

  _handleHitTarget(hit) {
    if (hit.action === 'toggle-dropdown') {
      this.modal = null;
      this.dropdownOpen = !this.dropdownOpen;
      if (this.dropdownOpen) {
        const providers = this.providerManager.list();
        this.dropdownIndex = Math.max(
          0,
          providers.findIndex((p) => p.active)
        );
      }
      this._draw();
      return;
    }

    if (hit.action === 'select-provider') {
      this.dropdownOpen = false;
      this._switchProvider(hit.providerId);
      return;
    }

    if (hit.action === 'open-setup') {
      this.dropdownOpen = false;
      this._openSetupInApp();
      return;
    }

    if (hit.action === 'pick-search-result' && this.modal && this.modal.type === 'search') {
      const item = this.modal.results[hit.index];
      if (item) this._jumpToPlace(item);
    }
  }

  _onMouseScroll(event) {
    if (this.modal || this.dropdownOpen) return;
    this._updateMousePosition(event);

    const targetMouseLonLat = this._colrow2ll(event.x, event.y);
    this.zoomBy(config.zoomStep * (event.button === 'up' ? 1 : -1));
    const offsetMouseLonLat = this._colrow2ll(event.x, event.y);

    const z = utils.baseZoom(this.zoom);
    const targetMouseTile = utils.ll2tile(targetMouseLonLat.lon, targetMouseLonLat.lat, z);
    const offsetMouseTile = utils.ll2tile(offsetMouseLonLat.lon, offsetMouseLonLat.lat, z);
    const centerTile = utils.ll2tile(this.center.lon, this.center.lat, z);

    const offsetCenterLonLat = utils.tile2ll(
      centerTile.x - (offsetMouseTile.x - targetMouseTile.x),
      centerTile.y - (offsetMouseTile.y - targetMouseTile.y),
      z
    );
    this.setCenter(offsetCenterLonLat.lat, offsetCenterLonLat.lon);

    this._draw();
    this._scheduleLiveLabels();
  }

  _onMouseMove(event) {
    if (this.modal || this.dropdownOpen) return;
    if (event.x < 0 || event.x > this.width / 2 || event.y < 0 || event.y > this.height / 4) {
      return;
    }
    if (config.mouseCallback && !config.mouseCallback(event)) {
      return;
    }

    if (event.button === 'left') {
      if (this.mouseDragging) {
        const dx = (this.mouseDragging.x - event.x) * 2;
        const dy = (this.mouseDragging.y - event.y) * 4;
        const size = utils.tilesizeAtZoom(this.zoom);
        const newCenter = utils.tile2ll(
          this.mouseDragging.center.x + dx / size,
          this.mouseDragging.center.y + dy / size,
          utils.baseZoom(this.zoom)
        );
        this.setCenter(newCenter.lat, newCenter.lon);
        this._draw();
        this._scheduleLiveLabels();
      } else {
        this.mouseDragging = {
          x: event.x,
          y: event.y,
          center: utils.ll2tile(this.center.lon, this.center.lat, utils.baseZoom(this.zoom)),
        };
      }
    }

    this._updateMousePosition(event);
    this.notify(this._getFooter());
  }

  _onKey(ch, key) {
    if (config.keyCallback && !config.keyCallback(key)) return;

    // Ctrl+C always exits cleanly
    if (key && key.ctrl && key.name === 'c') {
      this._quit();
      return;
    }

    // Route keys to active modal first
    if (this.modal) {
      this._onModalKey(ch, key);
      return;
    }

    // Route keys to open provider dropdown
    if (this.dropdownOpen) {
      this._onDropdownKey(ch, key);
      return;
    }

    // Character-based shortcuts (handles Shift+K, /, ?, +, -)
    if (ch === '/') {
      this.modal = {
        type: 'search',
        query: '',
        results: [],
        selectedIndex: 0,
        message: '',
      };
      this._draw();
      return;
    }
    if (ch === '?') {
      this.modal = { type: 'help' };
      this._draw();
      return;
    }
    if (ch === 'K') {
      this._openSetupInApp();
      return;
    }
    if (ch === '+' || ch === '=') {
      this.zoomBy(config.zoomStep);
      this._draw();
      this._scheduleLiveLabels();
      return;
    }
    if (ch === '-') {
      this.zoomBy(-config.zoomStep);
      this._draw();
      this._scheduleLiveLabels();
      return;
    }

    if (!key || !key.name) return;

    let draw = true;
    let moved = false;

    switch (key.name) {
      case 'q':
        this._quit();
        return;
      case 'a':
        this.zoomBy(config.zoomStep);
        moved = true;
        break;
      case 'y':
      case 'z':
        this.zoomBy(-config.zoomStep);
        moved = true;
        break;
      case 'left':
      case 'h':
        this.moveBy(0, -8 / Math.pow(2, this.zoom));
        moved = true;
        break;
      case 'right':
      case 'l':
        this.moveBy(0, 8 / Math.pow(2, this.zoom));
        moved = true;
        break;
      case 'up':
      case 'k':
        this.moveBy(6 / Math.pow(2, this.zoom), 0);
        moved = true;
        break;
      case 'down':
      case 'j':
        this.moveBy(-6 / Math.pow(2, this.zoom), 0);
        moved = true;
        break;
      case 'c':
        config.useBraille = !config.useBraille;
        this._flashStatus(`Render mode: ${config.useBraille ? 'Braille' : 'ASCII blocks'}`);
        break;
      case 't':
        this._toggleTheme();
        break;
      case 'p':
      case 'tab': {
        this.dropdownOpen = true;
        const providers = this.providerManager.list();
        this.dropdownIndex = Math.max(
          0,
          providers.findIndex((p) => p.active)
        );
        break;
      }
      case 'd':
        this.modal = {
          type: 'directions',
          field: 1, // Start cursor on destination (origin defaults to current center)
          originText: '',
          destText: '',
          mode: (this.route && this.route.mode) || 'driving',
          message: '',
        };
        break;
      case 'm':
        if (this.route) {
          this._cycleRouteMode();
          draw = false;
        } else {
          draw = false;
        }
        break;
      case 'u': {
        const idx = UNIT_MODES.indexOf(this.units);
        this.units = UNIT_MODES[(idx + 1) % UNIT_MODES.length];
        this._flashStatus(`Distance units: ${this.units}`);
        break;
      }
      case 'x':
      case 'escape':
        if (this.route || this.searchPin) {
          this.route = null;
          this.searchPin = null;
          this.renderer.setRoute(null);
          this.renderer.setSearchPin(null);
          this._flashStatus('Cleared route and pin');
        } else {
          draw = false;
        }
        break;
      default:
        draw = false;
    }

    if (draw) {
      this._draw();
    }
    if (moved) {
      this._scheduleLiveLabels();
    }
  }

  _onDropdownKey(ch, key) {
    const providers = this.providerManager.list();
    const totalItems = providers.length + 1; // +1 for "Configure API Keys"

    if (ch === '1' || ch === '2' || ch === '3') {
      const idx = parseInt(ch, 10) - 1;
      if (providers[idx]) {
        this.dropdownOpen = false;
        this._switchProvider(providers[idx].id);
      }
      return;
    }

    if (ch === 'K') {
      this.dropdownOpen = false;
      this._openSetupInApp();
      return;
    }

    const name = key && key.name;
    if (name === 'escape' || name === 'p' || name === 'tab') {
      this.dropdownOpen = false;
      this._draw();
    } else if (name === 'up' || name === 'k') {
      this.dropdownIndex = (this.dropdownIndex - 1 + totalItems) % totalItems;
      this._draw();
    } else if (name === 'down' || name === 'j') {
      this.dropdownIndex = (this.dropdownIndex + 1) % totalItems;
      this._draw();
    } else if (name === 'return' || name === 'enter') {
      this.dropdownOpen = false;
      if (this.dropdownIndex < providers.length) {
        this._switchProvider(providers[this.dropdownIndex].id);
      } else {
        this._openSetupInApp();
      }
    }
  }

  _onModalKey(ch, key) {
    const name = key && key.name;

    if (this.modal.type === 'help') {
      this.modal = null;
      this._draw();
      return;
    }

    if (name === 'escape') {
      this.modal = null;
      this._draw();
      return;
    }

    if (this.modal.type === 'search') {
      if (name === 'return' || name === 'enter') {
        if (this.modal.results.length > 0 && this.modal.selectedIndex >= 0) {
          this._jumpToPlace(this.modal.results[this.modal.selectedIndex]);
        } else if (this.modal.query.trim()) {
          this._executeSearch(this.modal.query.trim());
        }
        return;
      }
      if (name === 'up' && this.modal.results.length > 0) {
        this.modal.selectedIndex =
          (this.modal.selectedIndex - 1 + this.modal.results.length) % this.modal.results.length;
        this._draw();
        return;
      }
      if (name === 'down' && this.modal.results.length > 0) {
        this.modal.selectedIndex = (this.modal.selectedIndex + 1) % this.modal.results.length;
        this._draw();
        return;
      }
      if (name === 'backspace') {
        this.modal.query = this.modal.query.slice(0, -1);
        this.modal.results = [];
        this.modal.message = '';
        this._draw();
        return;
      }
      if (ch && ch.length === 1 && ch >= ' ' && (!key || !key.ctrl)) {
        this.modal.query += ch;
        this.modal.results = [];
        this.modal.message = '';
        this._draw();
      }
      return;
    }

    if (this.modal.type === 'directions') {
      if (name === 'up' || name === 'down') {
        this.modal.field = this.modal.field === 0 ? 1 : 0;
        this._draw();
        return;
      }
      if (name === 'tab') {
        const idx = TRAVEL_MODES.indexOf(this.modal.mode);
        this.modal.mode = TRAVEL_MODES[(idx + 1) % TRAVEL_MODES.length];
        this._draw();
        return;
      }
      if (name === 'return' || name === 'enter') {
        if (this.modal.field === 0) {
          this.modal.field = 1;
          this._draw();
          return;
        }
        if (!this.modal.destText.trim()) {
          this.modal.message = 'Enter a destination (e.g. "JFK Airport" or "Paris")';
          this._draw();
          return;
        }
        this._executeDirections(
          this.modal.originText.trim(),
          this.modal.destText.trim(),
          this.modal.mode
        );
        return;
      }
      if (name === 'backspace') {
        if (this.modal.field === 0) {
          this.modal.originText = this.modal.originText.slice(0, -1);
        } else {
          this.modal.destText = this.modal.destText.slice(0, -1);
        }
        this.modal.message = '';
        this._draw();
        return;
      }
      if (ch && ch.length === 1 && ch >= ' ' && (!key || !key.ctrl)) {
        if (this.modal.field === 0) {
          this.modal.originText += ch;
        } else {
          this.modal.destText += ch;
        }
        this.modal.message = '';
        this._draw();
      }
    }
  }

  async _switchProvider(providerId) {
    const provider = this.providerManager.setActive(providerId);
    this.userConfig.defaultProvider = providerId;
    try {
      saveUserConfig(this.userConfig);
    } catch {
      // Non-fatal
    }

    this.renderer.setLiveLabels([], providerId);
    const status = provider.getStatus();
    if (!status.ready) {
      this._flashStatus(`${provider.name}: ${status.detail}`, 6000);
    } else {
      this._flashStatus(`Switched to ${provider.name} (${status.mode})`);
    }

    await this._draw();
    this._scheduleLiveLabels(50);

    // If a route is currently displayed, recalculate it using the newly chosen provider
    if (this.route && status.ready) {
      this._recomputeCurrentRoute(this.route.mode);
    }
  }

  async _openSetupInApp() {
    this._suspended = true;
    if (this.mouse) {
      try {
        this.mouse.stop();
      } catch {
        // Ignore
      }
    }
    if (this._boundKeyHandler) {
      config.input.removeListener('keypress', this._boundKeyHandler);
    }
    if (config.input.setRawMode) {
      config.input.setRawMode(false);
    }
    this._write('\x1B[0m\x1B[?25h');

    try {
      await runSetupWizard({ isFirstRun: false });
      this.userConfig = loadUserConfig();
      this.units = this.userConfig.units || this.units;
      this.providerManager.updateConfig(this.userConfig);
      if (this.userConfig.defaultProvider) {
        this.providerManager.setActive(this.userConfig.defaultProvider);
      }
    } finally {
      this._suspended = false;
      this.renderer.lastDrawAt = 0; // Force full screen clear
      if (!config.headless) {
        if (config.input.setRawMode) {
          config.input.setRawMode(true);
        }
        config.input.resume();
        if (this._boundKeyHandler) {
          config.input.on('keypress', this._boundKeyHandler);
        }
        if (this.mouse) {
          this.mouse.start();
        }
        this._write('\x1B[?25l');
      }
      await this._draw();
      this._scheduleLiveLabels(100);
    }
  }

  _toggleTheme() {
    this.themeName = this.themeName === 'dark' ? 'bright' : 'dark';
    const stylePath = path.join(config.stylesDir, `${this.themeName}.json`);
    if (fs.existsSync(stylePath)) {
      const style = JSON.parse(fs.readFileSync(stylePath, 'utf8'));
      this.renderer.setStyle(style);
      this._flashStatus(`Theme: ${this.themeName}`);
    }
  }

  async _executeSearch(query) {
    if (!this.modal || this.modal.type !== 'search') return;
    this.modal.message = `Searching ${this.providerManager.getActive().name}...`;
    this._draw();

    try {
      const results = await this.providerManager.search(query, this.center);
      if (!this.modal || this.modal.type !== 'search') return;
      if (!results || results.length === 0) {
        this.modal.message = `No results found for "${query}"`;
        this.modal.results = [];
        this._draw();
        return;
      }
      if (results.length === 1) {
        this._jumpToPlace(results[0]);
      } else {
        this.modal.results = results.slice(0, 5);
        this.modal.selectedIndex = 0;
        this.modal.message = '';
        this._draw();
      }
    } catch (err) {
      if (this.modal && this.modal.type === 'search') {
        this.modal.message = err.message || 'Search failed';
        this._draw();
      }
    }
  }

  _jumpToPlace(place) {
    this.modal = null;
    this.setCenter(place.lat, place.lon);
    this.zoom = utils.clamp(Math.max(this.zoom, 12.5), this.minZoom, config.maxZoom);
    this.searchPin = { name: place.name, lat: place.lat, lon: place.lon };
    this.renderer.setSearchPin(this.searchPin);
    this._flashStatus(`Jumped to ${place.name}`);
    this._draw();
    this._scheduleLiveLabels(80);
  }

  async _executeDirections(originQuery, destQuery, mode) {
    if (!this.modal || this.modal.type !== 'directions') return;
    const active = this.providerManager.getActive();
    this.modal.message = `Calculating ${mode} route via ${active.name}...`;
    this._draw();

    try {
      let origin = { lat: this.center.lat, lon: this.center.lon };
      let originName = 'Center';

      if (originQuery) {
        const origResults = await this.providerManager.search(originQuery, this.center);
        if (!origResults || origResults.length === 0) {
          this.modal.message = `Origin not found: "${originQuery}"`;
          this._draw();
          return;
        }
        origin = { lat: origResults[0].lat, lon: origResults[0].lon };
        originName = origResults[0].name;
      } else {
        const rev = await this.providerManager.reverseGeocode(origin.lat, origin.lon);
        if (rev && rev.name) {
          originName = rev.name;
        }
      }

      const destResults = await this.providerManager.search(destQuery, origin);
      if (!destResults || destResults.length === 0) {
        this.modal.message = `Destination not found: "${destQuery}"`;
        this._draw();
        return;
      }
      const dest = { lat: destResults[0].lat, lon: destResults[0].lon };
      const destName = destResults[0].name;

      const routeResult = await this.providerManager.getDirections(origin, dest, mode);
      this.route = {
        ...routeResult,
        origin,
        destination: dest,
        originName,
        destinationName: destName,
      };
      this.modal = null;
      this.searchPin = null;
      this.renderer.setSearchPin(null);
      this.renderer.setRoute(this.route);

      // Frame both origin and destination cleanly on the Braille canvas
      const fitPoints =
        this.route.geometry && this.route.geometry.length >= 2
          ? this.route.geometry
          : [origin, dest];
      const view = utils.fitBoundsView(
        fitPoints,
        this.width,
        this.height,
        this.minZoom,
        Math.min(config.maxZoom, 15.5)
      );
      if (view) {
        this.setCenter(view.center.lat, view.center.lon);
        this.zoom = view.zoom;
      }

      this._flashStatus(
        `${originName} → ${destName}: ${utils.formatDistance(this.route.distanceMeters, this.units)}`
      );
      await this._draw();
      this._scheduleLiveLabels(150);
    } catch (err) {
      if (this.modal && this.modal.type === 'directions') {
        this.modal.message = err.message || 'Could not compute route';
        this._draw();
      }
    }
  }

  async _cycleRouteMode() {
    if (!this.route) return;
    const idx = TRAVEL_MODES.indexOf(this.route.mode);
    const nextMode = TRAVEL_MODES[(idx + 1) % TRAVEL_MODES.length];
    this._flashStatus(`Recalculating ${nextMode} route...`);
    await this._recomputeCurrentRoute(nextMode);
  }

  async _recomputeCurrentRoute(mode) {
    if (!this.route) return;
    const { origin, destination, originName, destinationName } = this.route;
    try {
      const updated = await this.providerManager.getDirections(origin, destination, mode);
      this.route = {
        ...updated,
        origin,
        destination,
        originName,
        destinationName,
      };
      this.renderer.setRoute(this.route);
      this._flashStatus(
        `${mode} via ${this.route.provider}: ${utils.formatDistance(this.route.distanceMeters, this.units)}`
      );
      await this._draw();
    } catch (err) {
      this._flashStatus(err.message || 'Route update failed');
    }
  }

  _scheduleLiveLabels(delayMs = 350) {
    if (config.headless) return;
    if (this._liveLabelTimer) clearTimeout(this._liveLabelTimer);

    const active = this.providerManager.getActive();
    if (active.id === 'osm' || !active.getStatus().ready) {
      this.liveStatus = 'idle';
      return;
    }

    this._liveLabelTimer = setTimeout(async () => {
      const reqId = ++this._liveLabelReqId;
      const providerId = this.providerManager.activeId;
      const bounds = this._getViewportBounds();
      const zoom = this.zoom;

      this.liveStatus = 'loading';
      this._renderOverlaysOnly();

      try {
        const labels = await this.providerManager.fetchViewportLabels(bounds, zoom);
        if (reqId !== this._liveLabelReqId || providerId !== this.providerManager.activeId) {
          return;
        }
        this.liveStatus = 'ready';
        this.renderer.setLiveLabels(labels, providerId);
        await this._draw();
      } catch {
        if (reqId === this._liveLabelReqId) {
          this.liveStatus = 'idle';
          this._renderOverlaysOnly();
        }
      }
    }, delayMs);
  }

  _getOverlayState() {
    return {
      cols: this.termCols || config.output.columns || 80,
      rows: this.termRows || config.output.rows || 24,
      activeProvider: this.providerManager.getActive(),
      providers: this.providerManager.list(),
      dropdownOpen: this.dropdownOpen,
      dropdownIndex: this.dropdownIndex,
      liveStatus: this.liveStatus,
      modal: this.modal,
      route: this.route,
      units: this.units,
    };
  }

  _renderOverlaysOnly() {
    if (config.headless || this._suspended) return;
    const hud = this.overlay.render(this._getOverlayState());
    if (hud) this._write(hud);
    this.notify(this._getFooter());
  }

  async _draw() {
    if (this._suspended) return;
    try {
      const frame = await this.renderer.draw(this.center, this.zoom);
      if (this._suspended) return;
      this._write(frame);
      if (!config.headless) {
        const hud = this.overlay.render(this._getOverlayState());
        if (hud) this._write(hud);
      }
      this.notify(this._getFooter());

      if (this._pendingRedraw) {
        this._pendingRedraw = false;
        this._draw();
      }
    } catch {
      this._pendingRedraw = true;
    }
  }

  _getFooter() {
    const active = this.providerManager.getActive();
    let footer = `center: ${utils.digits(this.center.lat, 3)}, ${utils.digits(this.center.lon, 3)} `;
    footer += ` zoom: ${utils.digits(this.zoom, 2)} `;
    if (this.mousePosition.lat !== undefined) {
      footer += ` mouse: ${utils.digits(this.mousePosition.lat, 3)}, ${utils.digits(this.mousePosition.lon, 3)} `;
    }
    if (this._statusMessage) {
      footer = this._statusMessage;
    } else {
      footer += ` | ${active.name} | [/] search [d] distance [p] provider [?] help`;
    }
    const maxCols = (this.termCols || config.output.columns || 80) - 1;
    return footer.length > maxCols ? footer.slice(0, maxCols) : footer;
  }

  _flashStatus(text, durationMs = 3500) {
    this._statusMessage = text;
    if (this._statusTimer) clearTimeout(this._statusTimer);
    this.notify(text);
    this._statusTimer = setTimeout(() => {
      this._statusMessage = null;
      if (!this._suspended) {
        this.notify(this._getFooter());
      }
    }, durationMs);
  }

  notify(text) {
    if (config.onUpdate) config.onUpdate();
    if (!config.headless && !this._suspended) {
      const row = this.termRows || config.output.rows || 24;
      this._write(`\x1B[${row};1H\x1B[0m\x1B[K${text}`);
    }
  }

  _write(output) {
    config.output.write(output);
  }

  _quit() {
    this.cleanup();
    if (config.quitCallback) {
      config.quitCallback();
    } else {
      process.exit(0);
    }
  }

  zoomBy(step) {
    if (this.zoom + step < this.minZoom) {
      this.zoom = this.minZoom;
      return this.zoom;
    }
    if (this.zoom + step > config.maxZoom) {
      this.zoom = config.maxZoom;
      return this.zoom;
    }
    this.zoom += step;
    return this.zoom;
  }

  moveBy(lat, lon) {
    this.setCenter(this.center.lat + lat, this.center.lon + lon);
  }

  setCenter(lat, lon) {
    this.center = utils.normalize({ lon, lat });
  }
}

module.exports = Mapscii;
