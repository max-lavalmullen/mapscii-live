'use strict';
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { execFile } = require('child_process');
const envPaths = require('env-paths');
const utils = require('../utils');

const paths = envPaths('mapscii-live');
const CACHE_TTL_MS = 5 * 60 * 1000;

function base64Url(input) {
  const buf = Buffer.isBuffer(input) ? input : Buffer.from(input, 'utf8');
  return buf.toString('base64').replace(/=/g, '').replace(/\+/g, '-').replace(/\//g, '_');
}

class AppleMapsProvider {
  constructor(userConfig) {
    this.id = 'apple';
    this.name = 'Apple Maps';
    this.shortBadge = ' Apple Maps';
    this.labelCache = new Map();
    this.accessToken = null;
    this.accessTokenExpiresAt = 0;
    this.helperCompilePromise = null;
    this.helperPath = path.join(paths.cache, 'apple-mapkit-helper');
    this.swiftSource = path.join(__dirname, '..', 'native', 'apple-mapkit-helper.swift');
    this.updateConfig(userConfig);
  }

  updateConfig(userConfig) {
    const apple = (userConfig && userConfig.apple) || {};
    this.modePref = apple.mode || (process.platform === 'darwin' ? 'auto' : 'server');
    this.teamId = apple.teamId || '';
    this.keyId = apple.keyId || '';
    this.privateKeyPath = apple.privateKeyPath || '';
    this.staticToken = apple.token || '';
    this.accessToken = null;
    this.accessTokenExpiresAt = 0;
    this.labelCache && this.labelCache.clear();
  }

  _hasServerCredentials() {
    if (this.staticToken) return true;
    return Boolean(this.teamId && this.keyId && this.privateKeyPath && fs.existsSync(this.privateKeyPath));
  }

  _canUseNativeMacOS() {
    return process.platform === 'darwin' && fs.existsSync('/usr/bin/swiftc');
  }

  _activeBackend() {
    if (this.modePref === 'server') {
      return this._hasServerCredentials() ? 'server' : 'none';
    }
    if (this.modePref === 'native-macos') {
      return this._canUseNativeMacOS() ? 'native-macos' : 'none';
    }
    // 'auto': prefer Server API if credentials provided, else native macOS MapKit
    if (this._hasServerCredentials()) return 'server';
    if (this._canUseNativeMacOS()) return 'native-macos';
    return 'none';
  }

  getStatus() {
    const backend = this._activeBackend();
    if (backend === 'server') {
      return { ready: true, mode: 'Apple Maps Server API', detail: 'Search & Directions Live' };
    }
    if (backend === 'native-macos') {
      return { ready: true, mode: 'macOS Native MapKit', detail: 'Zero-Key Apple Maps Live' };
    }
    return {
      ready: false,
      mode: 'Credentials Required',
      detail: 'Press K to add Apple Maps Server API credentials',
    };
  }

  /**
   * Create a signed ES256 Apple Maps Auth JWT using Node's built-in crypto module.
   */
  _createSignedJwt() {
    if (this.staticToken) return this.staticToken;
    const privateKeyPem = fs.readFileSync(this.privateKeyPath, 'utf8');
    const now = Math.floor(Date.now() / 1000);
    const header = { alg: 'ES256', kid: this.keyId, typ: 'JWT' };
    const payload = { iss: this.teamId, iat: now, exp: now + 1800 };

    const signingInput = `${base64Url(JSON.stringify(header))}.${base64Url(JSON.stringify(payload))}`;
    const signature = crypto.sign('sha256', Buffer.from(signingInput), {
      key: privateKeyPem,
      dsaEncoding: 'ieee-p1363',
    });
    return `${signingInput}.${base64Url(signature)}`;
  }

  async _getServerAccessToken() {
    if (this.accessToken && Date.now() < this.accessTokenExpiresAt - 60000) {
      return this.accessToken;
    }
    const authJwt = this._createSignedJwt();
    const res = await fetch('https://maps-api.apple.com/v1/token', {
      headers: { Authorization: `Bearer ${authJwt}` },
      signal: AbortSignal.timeout(7000),
    });
    if (!res.ok) {
      throw new Error(`Apple Maps token exchange failed (HTTP ${res.status})`);
    }
    const data = await res.json();
    this.accessToken = data.accessToken;
    this.accessTokenExpiresAt = Date.now() + (data.expiresInSeconds || 1800) * 1000;
    return this.accessToken;
  }

  async _ensureNativeHelper() {
    if (fs.existsSync(this.helperPath)) {
      const srcStat = fs.statSync(this.swiftSource);
      const binStat = fs.statSync(this.helperPath);
      if (binStat.mtimeMs >= srcStat.mtimeMs) {
        return this.helperPath;
      }
    }

    if (!this.helperCompilePromise) {
      this.helperCompilePromise = new Promise((resolve, reject) => {
        fs.mkdirSync(path.dirname(this.helperPath), { recursive: true });
        execFile(
          '/usr/bin/swiftc',
          ['-O', '-framework', 'MapKit', '-framework', 'CoreLocation', this.swiftSource, '-o', this.helperPath],
          { timeout: 30000 },
          (err) => {
            if (err) {
              this.helperCompilePromise = null;
              return reject(err);
            }
            resolve(this.helperPath);
          }
        );
      });
    }
    return this.helperCompilePromise;
  }

  async _runNativeHelper(args) {
    const bin = await this._ensureNativeHelper();
    return new Promise((resolve, reject) => {
      execFile(bin, args, { timeout: 11000, maxBuffer: 2 * 1024 * 1024 }, (err, stdout) => {
        if (err) return reject(err);
        try {
          resolve(JSON.parse(stdout.trim() || '[]'));
        } catch (parseErr) {
          reject(parseErr);
        }
      });
    });
  }

  _getCacheKey(bounds, zoom) {
    const zBucket = Math.floor(zoom);
    const step = zBucket >= 14 ? 0.01 : zBucket >= 11 ? 0.05 : zBucket >= 7 ? 0.5 : 3.0;
    const lat = Math.round(((bounds.north + bounds.south) / 2) / step) * step;
    const lon = Math.round(((bounds.east + bounds.west) / 2) / step) * step;
    return `${zBucket}:${lat.toFixed(3)}:${lon.toFixed(3)}`;
  }

  async fetchViewportLabels(bounds, zoom) {
    const backend = this._activeBackend();
    if (backend === 'none' || zoom < 10) return [];

    const cacheKey = this._getCacheKey(bounds, zoom);
    const cached = this.labelCache.get(cacheKey);
    if (cached && Date.now() - cached.ts < CACHE_TTL_MS) {
      return cached.items;
    }

    let items = [];
    try {
      if (backend === 'server') {
        items = await this._fetchServerViewportLabels(bounds);
      } else if (backend === 'native-macos') {
        const lat = (bounds.north + bounds.south) / 2;
        const lon = (bounds.east + bounds.west) / 2;
        const latDelta = Math.abs(bounds.north - bounds.south);
        const lonDelta = Math.abs(bounds.east - bounds.west);
        const raw = await this._runNativeHelper([
          'nearby',
          String(lat),
          String(lon),
          String(latDelta),
          String(lonDelta),
          String(zoom),
        ]);
        items = (raw || []).map((r) => ({ ...r, source: 'apple' }));
      }
    } catch {
      items = [];
    }

    this.labelCache.set(cacheKey, { ts: Date.now(), items });
    if (this.labelCache.size > 120) {
      const oldest = this.labelCache.keys().next().value;
      this.labelCache.delete(oldest);
    }
    return items;
  }

  async _fetchServerViewportLabels(bounds) {
    const token = await this._getServerAccessToken();
    const region = `${bounds.north},${bounds.east},${bounds.south},${bounds.west}`;
    const url =
      `https://maps-api.apple.com/v1/search` +
      `?q=landmark&searchRegion=${encodeURIComponent(region)}&resultTypeFilter=Poi`;
    const res = await fetch(url, {
      headers: { Authorization: `Bearer ${token}` },
      signal: AbortSignal.timeout(6000),
    });
    if (!res.ok) return [];
    const data = await res.json();
    return (data.results || []).slice(0, 20).map((r, idx) => ({
      name: r.name,
      lat: r.coordinate.latitude,
      lon: r.coordinate.longitude,
      category: this._classifyAppleCategory(r.poiCategory),
      rank: idx + 1,
      source: 'apple',
    }));
  }

  _classifyAppleCategory(cat = '') {
    const c = String(cat).toLowerCase();
    if (c.includes('airport')) return 'airport';
    if (c.includes('transit') || c.includes('transport') || c.includes('rail')) return 'transit';
    if (c.includes('park') || c.includes('beach')) return 'park';
    if (c.includes('museum') || c.includes('theater') || c.includes('university') || c.includes('stadium')) {
      return 'landmark';
    }
    return 'poi';
  }

  async search(query, center) {
    const backend = this._activeBackend();
    if (backend === 'none') {
      throw new Error('Apple Maps credentials not configured. Press K to set them up.');
    }

    if (backend === 'server') {
      const token = await this._getServerAccessToken();
      let url = `https://maps-api.apple.com/v1/search?q=${encodeURIComponent(query)}`;
      if (center && typeof center.lat === 'number' && typeof center.lon === 'number') {
        url += `&searchLocation=${center.lat},${center.lon}`;
      }
      const res = await fetch(url, {
        headers: { Authorization: `Bearer ${token}` },
        signal: AbortSignal.timeout(7000),
      });
      if (!res.ok) {
        throw new Error(`Apple Maps search failed (HTTP ${res.status})`);
      }
      const data = await res.json();
      return (data.results || []).slice(0, 6).map((r) => ({
        name: r.name || query,
        address: Array.isArray(r.formattedAddressLines) ? r.formattedAddressLines.join(', ') : '',
        lat: r.coordinate.latitude,
        lon: r.coordinate.longitude,
        category: this._classifyAppleCategory(r.poiCategory),
        source: 'apple',
      }));
    }

    // Native macOS MapKit
    const lat = center ? center.lat : 37.7749;
    const lon = center ? center.lon : -122.4194;
    const results = await this._runNativeHelper(['search', query, String(lat), String(lon)]);
    return (results || []).map((r) => ({ ...r, source: 'apple' }));
  }

  async reverseGeocode(lat, lon) {
    const backend = this._activeBackend();
    if (backend === 'none') return null;

    try {
      if (backend === 'server') {
        const token = await this._getServerAccessToken();
        const url = `https://maps-api.apple.com/v1/reverseGeocode?loc=${lat},${lon}`;
        const res = await fetch(url, {
          headers: { Authorization: `Bearer ${token}` },
          signal: AbortSignal.timeout(5000),
        });
        if (!res.ok) return null;
        const data = await res.json();
        const first = data.results && data.results[0];
        if (!first) return null;
        return {
          name:
            first.name ||
            (Array.isArray(first.formattedAddressLines)
              ? first.formattedAddressLines.join(', ')
              : ''),
          lat,
          lon,
        };
      }

      const results = await this._runNativeHelper(['reverse', String(lat), String(lon)]);
      return results && results[0] ? results[0] : null;
    } catch {
      return null;
    }
  }

  async getDirections(origin, destination, mode = 'driving') {
    const backend = this._activeBackend();
    if (backend === 'none') {
      throw new Error('Apple Maps credentials not configured. Press K to set them up.');
    }

    const straightLineMeters = utils.haversineDistanceMeters(
      origin.lat,
      origin.lon,
      destination.lat,
      destination.lon
    );

    if (backend === 'server') {
      try {
        const token = await this._getServerAccessToken();
        const transportMap = {
          driving: 'Automobile',
          walking: 'Walking',
          transit: 'Transit',
          cycling: 'Walking',
        };
        const transportType = transportMap[mode] || 'Automobile';
        const url =
          `https://maps-api.apple.com/v1/directions` +
          `?origin=${origin.lat},${origin.lon}` +
          `&destination=${destination.lat},${destination.lon}` +
          `&transportType=${transportType}`;

        const res = await fetch(url, {
          headers: { Authorization: `Bearer ${token}` },
          signal: AbortSignal.timeout(8000),
        });
        if (res.ok) {
          const data = await res.json();
          const route = data.routes && data.routes[0];
          if (route) {
            const geometry = [];
            if (Array.isArray(data.stepPaths)) {
              for (const stepPath of data.stepPaths) {
                for (const pt of stepPath) {
                  if (typeof pt.latitude === 'number' && typeof pt.longitude === 'number') {
                    geometry.push({ lat: pt.latitude, lon: pt.longitude });
                  }
                }
              }
            }
            return {
              provider: this.name,
              mode,
              distanceMeters: route.distanceMeters,
              durationSeconds: route.durationSeconds,
              straightLineMeters,
              summary: route.name || '',
              geometry: geometry.length >= 2 ? geometry : [origin, destination],
              isStraightLineFallback: false,
            };
          }
        }
      } catch {
        // Fall through to straight-line fallback
      }
    } else if (backend === 'native-macos') {
      try {
        const raw = await this._runNativeHelper([
          'directions',
          String(origin.lat),
          String(origin.lon),
          String(destination.lat),
          String(destination.lon),
          mode,
        ]);
        if (raw && typeof raw.distanceMeters === 'number') {
          return {
            provider: this.name,
            mode,
            distanceMeters: raw.distanceMeters,
            durationSeconds: raw.durationSeconds,
            straightLineMeters,
            summary: raw.summary || '',
            geometry:
              Array.isArray(raw.geometry) && raw.geometry.length >= 2
                ? raw.geometry
                : [origin, destination],
            isStraightLineFallback: false,
          };
        }
      } catch {
        // Fall through to straight-line fallback
      }
    }

    return {
      provider: this.name,
      mode,
      distanceMeters: straightLineMeters,
      durationSeconds: null,
      straightLineMeters,
      summary: 'Direct distance (no road route available)',
      geometry: [origin, destination],
      isStraightLineFallback: true,
    };
  }
}

module.exports = AppleMapsProvider;
