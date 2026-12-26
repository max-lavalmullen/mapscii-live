/*
  MapSCII Live — Live Vector Tile Source
  Supports:
  * TileJSON endpoints (default: OpenFreeMap live planet vector tiles)
  * Direct {z}/{x}/{y}.pbf URL templates
  * Legacy MapSCII prefix URLs
  * Optional local .mbtiles files
*/
'use strict';
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const envPaths = require('env-paths');
const paths = envPaths('mapscii-live');

const Tile = require('./Tile');
const config = require('./config');

let MBTiles = null;
try {
  MBTiles = require('@mapbox/mbtiles');
} catch {
  // Optional dependency
}

const modes = {
  MBTiles: 1,
  HTTP: 2,
};

class TileSource {
  constructor() {
    this.cache = new Map();
    this.cacheSize = 64;
    this.inFlight = new Map();
    this.mode = null;
    this.mbtiles = null;
    this.styler = null;
    this.tileTemplate = null;
    this.snapshotKey = 'default';
    this.sourceReady = null;
  }

  init(source) {
    this.source = source;
    this.cache.clear();
    this.inFlight.clear();

    if (this.source.startsWith('http://') || this.source.startsWith('https://')) {
      this.mode = modes.HTTP;
      this.sourceReady = this._resolveHttpTemplate(this.source);
      return this.sourceReady;
    } else if (this.source.endsWith('.mbtiles')) {
      if (!MBTiles) {
        throw new Error(
          "MBTiles support requires installing '@mapbox/mbtiles': npm install -g @mapbox/mbtiles"
        );
      }
      this.mode = modes.MBTiles;
      this.sourceReady = this.loadMBTiles(this.source);
      return this.sourceReady;
    } else {
      throw new Error(`Unsupported tile source: ${this.source}`);
    }
  }

  async _resolveHttpTemplate(source) {
    // Already a direct URL template like https://.../{z}/{x}/{y}.pbf
    if (source.includes('{z}') && source.includes('{x}') && source.includes('{y}')) {
      this.tileTemplate = source;
      this.snapshotKey = this._hashSource(source);
    } else if (source.endsWith('/')) {
      // Legacy prefix URL like http://mapscii.me/
      this.tileTemplate = `${source}{z}/{x}/{y}.pbf`;
      this.snapshotKey = this._hashSource(this.tileTemplate);
    } else {
      // TileJSON endpoint (e.g., https://tiles.openfreemap.org/planet)
      try {
        const res = await fetch(source, {
          headers: { Accept: 'application/json', 'User-Agent': 'mapscii-live/1.0' },
          signal: AbortSignal.timeout(8000),
        });
        if (!res.ok) {
          throw new Error(`TileJSON HTTP ${res.status}`);
        }
        const tilejson = await res.json();
        if (Array.isArray(tilejson.tiles) && tilejson.tiles.length > 0) {
          this.tileTemplate = tilejson.tiles[0];
          if (typeof tilejson.maxzoom === 'number') {
            config.tileRange = tilejson.maxzoom;
          }
          // Extract snapshot tag (e.g., 20261220_080001_pt) so cache auto-invalidates on weekly updates
          this.snapshotKey = this._hashSource(this.tileTemplate);
        } else {
          this.tileTemplate = `${source}/{z}/{x}/{y}.pbf`;
          this.snapshotKey = this._hashSource(this.tileTemplate);
        }
      } catch {
        // Fallback if TileJSON fails transiently
        this.tileTemplate = `${source.replace(/\/$/, '')}/{z}/{x}/{y}.pbf`;
        this.snapshotKey = this._hashSource(this.tileTemplate);
      }
    }

    if (config.persistDownloadedTiles) {
      this._initPersistence();
    }
  }

  _hashSource(str) {
    return crypto.createHash('sha1').update(str).digest('hex').slice(0, 12);
  }

  loadMBTiles(source) {
    return new Promise((resolve, reject) => {
      new MBTiles(source, (err, mbtiles) => {
        if (err) return reject(err);
        this.mbtiles = mbtiles;
        resolve();
      });
    });
  }

  useStyler(styler) {
    this.styler = styler;
    this.cache.clear();
  }

  async getTile(z, x, y) {
    if (!this.mode) {
      throw new Error('TileSource has not been initialized');
    }
    if (this.sourceReady) {
      await this.sourceReady;
    }

    const key = `${z}-${x}-${y}`;
    if (this.cache.has(key)) {
      const hit = this.cache.get(key);
      // Refresh LRU order
      this.cache.delete(key);
      this.cache.set(key, hit);
      return hit;
    }

    if (this.inFlight.has(key)) {
      return this.inFlight.get(key);
    }

    const promise =
      this.mode === modes.MBTiles
        ? this._getMBTile(z, x, y)
        : this._getHTTP(z, x, y);

    this.inFlight.set(key, promise);
    try {
      const tile = await promise;
      this._storeInCache(key, tile);
      return tile;
    } finally {
      this.inFlight.delete(key);
    }
  }

  _storeInCache(key, tile) {
    this.cache.set(key, tile);
    while (this.cache.size > this.cacheSize) {
      const oldestKey = this.cache.keys().next().value;
      this.cache.delete(oldestKey);
    }
  }

  async _getHTTP(z, x, y) {
    const persisted = config.persistDownloadedTiles ? this._getPersisted(z, x, y) : null;
    if (persisted) {
      return this._createTile(persisted);
    }

    const url = this.tileTemplate
      .replace('{z}', String(z))
      .replace('{x}', String(x))
      .replace('{y}', String(y));

    try {
      const res = await fetch(url, {
        headers: { 'User-Agent': 'mapscii-live/1.0' },
        signal: AbortSignal.timeout(10000),
      });

      if (res.status === 204 || res.status === 404) {
        return this._createTile(Buffer.alloc(0));
      }
      if (!res.ok) {
        return this._createTile(Buffer.alloc(0));
      }

      const buffer = Buffer.from(await res.arrayBuffer());
      if (config.persistDownloadedTiles && buffer.length > 0) {
        this._persistTile(z, x, y, buffer);
      }
      return this._createTile(buffer);
    } catch {
      return this._createTile(Buffer.alloc(0));
    }
  }

  _getMBTile(z, x, y) {
    return new Promise((resolve, reject) => {
      this.mbtiles.getTile(z, x, y, (err, buffer) => {
        if (err) return reject(err);
        resolve(this._createTile(buffer));
      });
    });
  }

  _createTile(buffer) {
    const tile = new Tile(this.styler);
    return tile.load(buffer);
  }

  _cacheDirForZoom(z) {
    return path.join(paths.cache, 'tiles', this.snapshotKey, String(z));
  }

  _initPersistence() {
    try {
      fs.mkdirSync(path.join(paths.cache, 'tiles', this.snapshotKey), { recursive: true });
    } catch {
      config.persistDownloadedTiles = false;
    }
  }

  _persistTile(z, x, y, buffer) {
    try {
      const dir = this._cacheDirForZoom(z);
      fs.mkdirSync(dir, { recursive: true });
      fs.writeFile(path.join(dir, `${x}-${y}.pbf`), buffer, () => {});
    } catch {
      // Non-fatal cache write failure
    }
  }

  _getPersisted(z, x, y) {
    try {
      return fs.readFileSync(path.join(this._cacheDirForZoom(z), `${x}-${y}.pbf`));
    } catch {
      return null;
    }
  }
}

module.exports = TileSource;
