/*
  MapSCII Live — Console Vector Tile Renderer
  Preserves exact MapSCII Braille/ASCII aesthetics while overlaying:
  * Live place names from Google Maps / Apple Maps / OpenStreetMap
  * Route polylines & Origin/Destination pins for distance measurement
*/
'use strict';
const x256 = require('x256');
const simplify = require('simplify-js');

const Canvas = require('./Canvas');
const LabelBuffer = require('./LabelBuffer');
const Styler = require('./Styler');
const utils = require('./utils');
const config = require('./config');

const LABEL_LAYERS = new Set([
  'place',
  'water_name',
  'aerodrome_label',
  'poi',
  'transportation_name',
  'mountain_peak',
  'housenumber',
  // Legacy osm2vectortiles label layers
  'country_label',
  'state_label',
  'marine_label',
  'water_label',
  'place_label',
  'rail_station_label',
  'poi_label',
  'road_label',
  'housenum_label',
  'airport_label',
]);

// Live label colors matching classic MapSCII's exact palette
const LIVE_LABEL_COLORS = {
  country: x256([255, 255, 0]),       // #ff0
  state: x256([221, 221, 136]),       // #dd8
  city: x256([255, 0, 0]),            // #f00
  town: x256([221, 51, 51]),          // #d33
  neighborhood: x256([204, 68, 68]),  // #c44
  transit: x256([153, 204, 255]),     // #9cf
  airport: x256([187, 187, 187]),     // #bbb
  park: x256([136, 221, 102]),        // #8d6
  water: x256([116, 174, 233]),       // #74aee9
  poi: x256([255, 255, 0]),           // #ff0
  landmark: x256([255, 238, 0]),      // #fe0
  default: x256([255, 238, 0]),       // #fe0
};

const ROUTE_LINE_COLOR = x256([0, 195, 255]);    // Bright Google/Apple Maps route blue
const STRAIGHT_LINE_COLOR = x256([255, 175, 0]); // Amber dashed great-circle line
const PIN_ORIGIN_COLOR = x256([0, 255, 135]);    // Bright green A pin
const PIN_DEST_COLOR = x256([255, 85, 85]);      // Bright red B pin
const PIN_SEARCH_COLOR = x256([255, 255, 0]);    // Bright yellow search pin

class Renderer {
  constructor(output, tileSource, style) {
    this.output = output;
    this.tileSource = tileSource;
    this.labelBuffer = new LabelBuffer();
    this.styler = new Styler(style);
    this.tileSource.useStyler(this.styler);

    this.isDrawing = false;
    this.lastDrawAt = 0;
    this.tilePadding = 64;

    // Live overlays
    this.liveLabels = [];
    this.liveProviderId = 'osm';
    this.route = null;
    this.searchPin = null;
  }

  setStyle(style) {
    this.styler = new Styler(style);
    this.tileSource.useStyler(this.styler);
  }

  setLiveLabels(labels, providerId) {
    this.liveLabels = Array.isArray(labels) ? labels : [];
    this.liveProviderId = providerId || 'osm';
  }

  setRoute(route) {
    this.route = route || null;
  }

  setSearchPin(pin) {
    this.searchPin = pin || null;
  }

  setSize(width, height) {
    this.width = width;
    this.height = height;
    this.canvas = new Canvas(width, height);
  }

  projectLatLon(lat, lon, center, zoom) {
    const z = utils.baseZoom(zoom);
    const tileSize = utils.tilesizeAtZoom(zoom);
    const centerTile = utils.ll2tile(center.lon, center.lat, z);
    const ptTile = utils.ll2tile(lon, lat, z);

    // Handle antimeridian wrap shortest path
    const gridSize = Math.pow(2, z);
    let dxTiles = ptTile.x - centerTile.x;
    if (dxTiles > gridSize / 2) dxTiles -= gridSize;
    if (dxTiles < -gridSize / 2) dxTiles += gridSize;

    return {
      x: Math.floor(this.width / 2 + dxTiles * tileSize),
      y: Math.floor(this.height / 2 + (ptTile.y - centerTile.y) * tileSize),
    };
  }

  async draw(center, zoom) {
    if (this.isDrawing) return Promise.reject(new Error('busy'));
    this.isDrawing = true;

    this.labelBuffer.clear();
    this._seen = Object.create(null);

    const bgStyle = this.styler.styleById['background'];
    const color = bgStyle && bgStyle.paint ? bgStyle.paint['background-color'] : undefined;
    if (color) {
      this.canvas.setBackground(x256(utils.hex2rgb(color)));
    }

    this.canvas.clear();

    try {
      const tiles = this._visibleTiles(center, zoom);
      await Promise.all(
        tiles.map(async (tile) => {
          await this._getTile(tile);
          this._getTileFeatures(tile, zoom);
        })
      );

      this._renderGeometry(tiles);
      this._renderRoute(center, zoom);
      this._renderPins(center, zoom);
      this._renderLiveLabels(center, zoom);
      this._renderTileLabels(tiles);

      return this._getFrame();
    } finally {
      this.isDrawing = false;
      this.lastDrawAt = Date.now();
    }
  }

  _visibleTiles(center, zoom) {
    const z = utils.baseZoom(zoom);
    const centerTile = utils.ll2tile(center.lon, center.lat, z);
    const tiles = [];
    const tileSize = utils.tilesizeAtZoom(zoom);
    const gridSize = Math.pow(2, z);

    const spanX = Math.ceil(this.width / (2 * tileSize)) + 1;
    const spanY = Math.ceil(this.height / (2 * tileSize)) + 1;

    for (let y = Math.floor(centerTile.y) - spanY; y <= Math.floor(centerTile.y) + spanY; y++) {
      for (let x = Math.floor(centerTile.x) - spanX; x <= Math.floor(centerTile.x) + spanX; x++) {
        const position = {
          x: this.width / 2 - (centerTile.x - x) * tileSize,
          y: this.height / 2 - (centerTile.y - y) * tileSize,
        };

        let tx = x % gridSize;
        if (tx < 0) tx = z === 0 ? 0 : tx + gridSize;

        if (
          y < 0 ||
          y >= gridSize ||
          position.x + tileSize < 0 ||
          position.y + tileSize < 0 ||
          position.x > this.width ||
          position.y > this.height
        ) {
          continue;
        }

        tiles.push({
          xyz: { x: tx, y, z },
          zoom,
          position,
          size: tileSize,
        });
      }
    }
    return tiles;
  }

  async _getTile(tile) {
    tile.data = await this.tileSource.getTile(tile.xyz.z, tile.xyz.x, tile.xyz.y);
    return tile;
  }

  _getTileFeatures(tile, zoom) {
    const position = tile.position;
    const layers = {};
    const drawOrder = this._generateDrawOrder(zoom);

    for (const layerId of drawOrder) {
      const layer = (tile.data.layers || {})[layerId];
      if (!layer) continue;

      const scale = layer.extent / utils.tilesizeAtZoom(zoom);
      layers[layerId] = {
        scale,
        features: layer.tree.search({
          minX: -position.x * scale,
          minY: -position.y * scale,
          maxX: (this.width - position.x) * scale,
          maxY: (this.height - position.y) * scale,
        }),
      };
    }

    tile.layers = layers;
    return tile;
  }

  _renderGeometry(tiles) {
    if (tiles.length === 0) return;
    const drawOrder = this._generateDrawOrder(tiles[0].zoom);

    for (const layerId of drawOrder) {
      if (LABEL_LAYERS.has(layerId)) continue;
      for (const tile of tiles) {
        const layer = tile.layers[layerId];
        if (!layer) continue;
        for (const feature of layer.features) {
          this._drawFeature(tile, feature, layer.scale);
        }
      }
    }
  }

  _renderRoute(center, zoom) {
    if (!this.route) return;
    const geom = this.route.geometry;
    if (Array.isArray(geom) && geom.length >= 2) {
      const pts = [];
      let lastX = null;
      let lastY = null;
      for (const p of geom) {
        const proj = this.projectLatLon(p.lat, p.lon, center, zoom);
        if (proj.x === lastX && proj.y === lastY) continue;
        lastX = proj.x;
        lastY = proj.y;
        pts.push(proj);
      }
      if (pts.length >= 2) {
        const lineColor = this.route.isStraightLineFallback
          ? STRAIGHT_LINE_COLOR
          : ROUTE_LINE_COLOR;
        this.canvas.polyline(pts, lineColor, 2);
      }
    }
  }

  _renderPins(center, zoom) {
    if (this.route) {
      if (this.route.origin) {
        const pt = this.projectLatLon(
          this.route.origin.lat,
          this.route.origin.lon,
          center,
          zoom
        );
        const text = `◉ A: ${this._truncate(this.route.originName || 'Origin', 22)}`;
        if (this._inBounds(pt)) {
          const x = Math.max(0, Math.min(this.width - text.length * 2, pt.x - text.length));
          this.labelBuffer.writeIfPossible(text, x, pt.y, { live: true, pin: 'A' }, 2);
          this.canvas.text(text, x, pt.y, PIN_ORIGIN_COLOR, false);
        }
      }
      if (this.route.destination) {
        const pt = this.projectLatLon(
          this.route.destination.lat,
          this.route.destination.lon,
          center,
          zoom
        );
        const text = `◉ B: ${this._truncate(this.route.destinationName || 'Dest', 22)}`;
        if (this._inBounds(pt)) {
          const x = Math.max(0, Math.min(this.width - text.length * 2, pt.x - text.length));
          this.labelBuffer.writeIfPossible(text, x, pt.y, { live: true, pin: 'B' }, 2);
          this.canvas.text(text, x, pt.y, PIN_DEST_COLOR, false);
        }
      }
    }

    if (this.searchPin && !this.route) {
      const pt = this.projectLatLon(this.searchPin.lat, this.searchPin.lon, center, zoom);
      if (this._inBounds(pt)) {
        const text = `◉ ${this._truncate(this.searchPin.name || 'Pin', 28)}`;
        const x = Math.max(0, Math.min(this.width - text.length * 2, pt.x - text.length));
        this.labelBuffer.writeIfPossible(text, x, pt.y, { live: true, pin: 'search' }, 2);
        this.canvas.text(text, x, pt.y, PIN_SEARCH_COLOR, false);
      }
    }
  }

  _renderLiveLabels(center, zoom) {
    if (!this.liveLabels || this.liveLabels.length === 0) return;
    if (this.liveProviderId === 'osm') return;

    // Sort live provider labels by importance rank (lower = more important)
    const sorted = [...this.liveLabels].sort((a, b) => (a.rank || 50) - (b.rank || 50));

    for (const item of sorted) {
      if (!item.name) continue;
      const key = item.name.toLowerCase();
      if (this._seen[key]) continue;

      const pt = this.projectLatLon(item.lat, item.lon, center, zoom);
      if (!this._inBounds(pt)) continue;

      const labelText = this._truncate(item.name, 26);
      const x = pt.x - labelText.length;
      const color = LIVE_LABEL_COLORS[item.category] || LIVE_LABEL_COLORS.default;
      const margin = item.category === 'city' || item.category === 'country' ? 6 : 4;

      if (this.labelBuffer.writeIfPossible(labelText, x, pt.y, item, margin)) {
        this.canvas.text(labelText, x, pt.y, color, false);
        this._seen[key] = true;
      }
    }
  }

  _renderTileLabels(tiles) {
    if (tiles.length === 0) return;
    const drawOrder = this._generateDrawOrder(tiles[0].zoom);
    const labels = [];

    for (const layerId of drawOrder) {
      if (!LABEL_LAYERS.has(layerId)) continue;
      for (const tile of tiles) {
        const layer = tile.layers[layerId];
        if (!layer) continue;
        for (const feature of layer.features) {
          labels.push({ tile, feature, scale: layer.scale });
        }
      }
    }

    // Prioritize higher-importance labels first (fixed upstream `sorty` typo!)
    labels.sort((a, b) => (a.feature.sort || 100) - (b.feature.sort || 100));

    for (const label of labels) {
      this._drawFeature(label.tile, label.feature, label.scale);
    }
  }

  _inBounds(pt) {
    return pt.x >= 0 && pt.x < this.width && pt.y >= 4 && pt.y < this.height - 4;
  }

  _truncate(str, maxLen) {
    if (!str) return '';
    return str.length > maxLen ? `${str.slice(0, maxLen - 1)}…` : str;
  }

  _getFrame() {
    let frame = '';
    if (!this.lastDrawAt) {
      frame += this.terminal.CLEAR;
    }
    frame += this.terminal.HOME;
    frame += this.canvas.frame();
    return frame;
  }

  featuresAt(x, y) {
    return this.labelBuffer.featuresAt(x, y);
  }

  _drawFeature(tile, feature, scale) {
    if (feature.style.minzoom && tile.zoom < feature.style.minzoom) {
      return false;
    }
    if (feature.style.maxzoom && tile.zoom > feature.style.maxzoom) {
      return false;
    }

    switch (feature.style.type) {
      case 'line': {
        let width = feature.style.paint['line-width'] || 1;
        if (width && typeof width === 'object' && Array.isArray(width.stops)) {
          width = width.stops[0][1];
        }
        const points = this._scaleAndReduce(tile, feature, feature.points, scale);
        if (points.length >= 2) {
          this.canvas.polyline(points, feature.color, width);
        }
        break;
      }
      case 'fill': {
        const rings = feature.points.map((p) =>
          this._scaleAndReduce(tile, feature, p, scale, false)
        );
        this.canvas.polygon(rings, feature.color);
        break;
      }
      case 'symbol': {
        const text = feature.label;
        if (!text) return false;

        const seenKey = text.toLowerCase();
        if (this._seen[seenKey]) return false;

        let placed = false;
        const pointsOfInterest = this._scaleAndReduce(tile, feature, feature.points, scale);
        for (const point of pointsOfInterest) {
          if (point.y < 4 || point.y >= this.height - 4) continue;
          const x = point.x - text.length;
          const layerConf = config.layers[feature.layer] || {};
          const margin = layerConf.margin || config.labelMargin;

          if (this.labelBuffer.writeIfPossible(text, x, point.y, feature, margin)) {
            this.canvas.text(text, x, point.y, feature.color, false);
            placed = true;
            break;
          } else if (
            layerConf.cluster &&
            this.labelBuffer.writeIfPossible(config.poiMarker, point.x, point.y, feature, 3)
          ) {
            this.canvas.text(config.poiMarker, point.x, point.y, feature.color, false);
            placed = true;
            break;
          }
        }
        if (placed) {
          this._seen[seenKey] = true;
        }
        break;
      }
    }
    return true;
  }

  _scaleAndReduce(tile, feature, points, scale, filter = true) {
    let lastX;
    let lastY;
    let outside = false;
    const scaled = [];

    const minX = -this.tilePadding;
    const minY = -this.tilePadding;
    const maxX = this.width + this.tilePadding;
    const maxY = this.height + this.tilePadding;

    for (const point of points) {
      const x = Math.floor(tile.position.x + point.x / scale);
      const y = Math.floor(tile.position.y + point.y / scale);
      if (lastX === x && lastY === y) continue;
      lastX = x;
      lastY = y;

      if (filter) {
        if (x < minX || x > maxX || y < minY || y > maxY) {
          if (outside) continue;
          outside = true;
        } else if (outside) {
          outside = false;
          scaled.push({ x: lastX, y: lastY });
        }
      }
      scaled.push({ x, y });
    }

    if (feature.style.type !== 'symbol') {
      if (scaled.length < 2) return [];
      return config.simplifyPolylines ? simplify(scaled, 0.5, true) : scaled;
    }
    return scaled;
  }

  _generateDrawOrder(zoom) {
    if (zoom < 2.5) {
      return [
        'water',
        'boundary',
        'admin',
        'place',
        'water_name',
        'country_label',
        'marine_label',
      ];
    }
    return [
      // Geometry layers (OpenMapTiles v3 + legacy)
      'park',
      'landcover',
      'landuse',
      'water',
      'waterway',
      'aeroway',
      'building',
      'transportation',
      'road',
      'boundary',
      'admin',
      // Label layers
      'place',
      'water_name',
      'aerodrome_label',
      'poi',
      'transportation_name',
      // Legacy label layers
      'country_label',
      'state_label',
      'marine_label',
      'water_label',
      'place_label',
      'rail_station_label',
      'poi_label',
      'road_label',
      'housenum_label',
    ];
  }
}

Renderer.prototype.terminal = {
  CLEAR: '\x1B[2J',
  HOME: '\x1B[H',
};

module.exports = Renderer;
