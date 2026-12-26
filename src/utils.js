'use strict';
const config = require('./config');

const EARTH_RADIUS_M = 6371008.8;
const MERCATOR_RADIUS = 6378137;

const utils = {
  clamp: (num, min, max) => {
    if (num <= min) return min;
    if (num >= max) return max;
    return num;
  },

  baseZoom: (zoom) => {
    return Math.min(config.tileRange, Math.max(0, Math.floor(zoom)));
  },

  tilesizeAtZoom: (zoom) => {
    return config.projectSize * Math.pow(2, zoom - utils.baseZoom(zoom));
  },

  deg2rad: (angle) => {
    return angle * 0.017453292519943295;
  },

  ll2tile: (lon, lat, zoom) => {
    const clampedLat = utils.clamp(lat, -85.0511, 85.0511);
    return {
      x: ((lon + 180) / 360) * Math.pow(2, zoom),
      y:
        ((1 -
          Math.log(
            Math.tan((clampedLat * Math.PI) / 180) +
              1 / Math.cos((clampedLat * Math.PI) / 180)
          ) /
            Math.PI) /
          2) *
        Math.pow(2, zoom),
      z: zoom,
    };
  },

  tile2ll: (x, y, zoom) => {
    const n = Math.PI - (2 * Math.PI * y) / Math.pow(2, zoom);
    return {
      lon: (x / Math.pow(2, zoom)) * 360 - 180,
      lat: (180 / Math.PI) * Math.atan(0.5 * (Math.exp(n) - Math.exp(-n))),
    };
  },

  metersPerPixel: (zoom, lat = 0) => {
    return (
      (Math.cos((lat * Math.PI) / 180) * 2 * Math.PI * MERCATOR_RADIUS) /
      (256 * Math.pow(2, zoom))
    );
  },

  hex2rgb: (color) => {
    if (typeof color !== 'string') return [255, 0, 0];
    if (!/^#[a-fA-F0-9]{3,6}$/.test(color)) {
      throw new Error(`${color} isn't a supported hex color`);
    }
    const hex = color.slice(1);
    const decimal = parseInt(hex, 16);
    if (hex.length === 3) {
      const rgb = [decimal >> 8, (decimal >> 4) & 15, decimal & 15];
      return rgb.map((c) => c + (c << 4));
    }
    return [(decimal >> 16) & 255, (decimal >> 8) & 255, decimal & 255];
  },

  digits: (number, digits) => {
    const factor = Math.pow(10, digits);
    return (Math.round(number * factor) / factor).toFixed(digits);
  },

  normalize: (ll) => {
    let { lon, lat } = ll;
    while (lon < -180) lon += 360;
    while (lon > 180) lon -= 360;
    if (lat > 85.0511) lat = 85.0511;
    if (lat < -85.0511) lat = -85.0511;
    return { lon, lat };
  },

  population: (val) => {
    let bits = 0;
    let v = val;
    while (v > 0) {
      bits += v & 1;
      v >>= 1;
    }
    return bits;
  },

  /**
   * Great-circle (Haversine) distance in meters between two coordinates.
   */
  haversineDistanceMeters: (lat1, lon1, lat2, lon2) => {
    const dLat = utils.deg2rad(lat2 - lat1);
    const dLon = utils.deg2rad(lon2 - lon1);
    const a =
      Math.sin(dLat / 2) * Math.sin(dLat / 2) +
      Math.cos(utils.deg2rad(lat1)) *
        Math.cos(utils.deg2rad(lat2)) *
        Math.sin(dLon / 2) *
        Math.sin(dLon / 2);
    const c = 2 * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
    return EARTH_RADIUS_M * c;
  },

  /**
   * Format distance in miles, kilometers, or both (like Google Maps).
   */
  formatDistance: (meters, units = 'auto') => {
    if (meters == null || Number.isNaN(meters)) return '—';
    const km = meters / 1000;
    const mi = meters / 1609.344;

    const fmtKm = km < 1 ? `${Math.round(meters)} m` : km < 10 ? `${km.toFixed(1)} km` : `${Math.round(km).toLocaleString('en-US')} km`;
    const fmtMi = mi < 0.2 ? `${Math.round(meters * 3.28084)} ft` : mi < 10 ? `${mi.toFixed(1)} mi` : `${Math.round(mi).toLocaleString('en-US')} mi`;

    if (units === 'km') return fmtKm;
    if (units === 'mi') return fmtMi;
    return `${fmtMi} (${fmtKm})`;
  },

  /**
   * Format travel duration in seconds (e.g., "14 min", "2 hr 18 min").
   */
  formatDuration: (seconds) => {
    if (seconds == null || Number.isNaN(seconds) || seconds <= 0) return '';
    const totalMin = Math.round(seconds / 60);
    if (totalMin < 1) return '<1 min';
    if (totalMin < 60) return `${totalMin} min`;
    const hours = Math.floor(totalMin / 60);
    const mins = totalMin % 60;
    if (hours >= 24) {
      const days = Math.floor(hours / 24);
      const remHours = hours % 24;
      return remHours > 0 ? `${days}d ${remHours}h` : `${days}d`;
    }
    return mins > 0 ? `${hours} hr ${mins} min` : `${hours} hr`;
  },

  /**
   * Decode a Google/OSRM Encoded Polyline string into [{ lat, lon }, ...].
   */
  decodePolyline: (encoded, precision = 5) => {
    if (!encoded || typeof encoded !== 'string') return [];
    const factor = Math.pow(10, precision);
    const points = [];
    let index = 0;
    let lat = 0;
    let lon = 0;

    while (index < encoded.length) {
      let result = 0;
      let shift = 0;
      let byte;
      do {
        byte = encoded.charCodeAt(index++) - 63;
        result |= (byte & 0x1f) << shift;
        shift += 5;
      } while (byte >= 0x20 && index < encoded.length);
      const dLat = result & 1 ? ~(result >> 1) : result >> 1;
      lat += dLat;

      result = 0;
      shift = 0;
      do {
        byte = encoded.charCodeAt(index++) - 63;
        result |= (byte & 0x1f) << shift;
        shift += 5;
      } while (byte >= 0x20 && index < encoded.length);
      const dLon = result & 1 ? ~(result >> 1) : result >> 1;
      lon += dLon;

      points.push({ lat: lat / factor, lon: lon / factor });
    }
    return points;
  },

  /**
   * Compute center & zoom that neatly frames a list of lat/lon points in a canvas of (width x height) subpixels.
   */
  fitBoundsView: (points, canvasWidth, canvasHeight, minZoom = 1, maxZoom = 16) => {
    if (!points || points.length === 0) return null;
    let minLat = 90;
    let maxLat = -90;
    let minLon = 180;
    let maxLon = -180;
    for (const p of points) {
      if (p.lat < minLat) minLat = p.lat;
      if (p.lat > maxLat) maxLat = p.lat;
      if (p.lon < minLon) minLon = p.lon;
      if (p.lon > maxLon) maxLon = p.lon;
    }

    const center = {
      lat: (minLat + maxLat) / 2,
      lon: (minLon + maxLon) / 2,
    };

    const padX = canvasWidth * 0.72;
    const padY = canvasHeight * 0.65;
    let bestZoom = minZoom;

    for (let z = maxZoom; z >= minZoom; z -= 0.25) {
      const bz = utils.baseZoom(z);
      const tileSize = utils.tilesizeAtZoom(z);
      const tl = utils.ll2tile(minLon, maxLat, bz);
      const br = utils.ll2tile(maxLon, minLat, bz);
      const spanX = Math.abs(br.x - tl.x) * tileSize;
      const spanY = Math.abs(br.y - tl.y) * tileSize;
      if (spanX <= padX && spanY <= padY) {
        bestZoom = z;
        break;
      }
    }

    return { center, zoom: utils.clamp(bestZoom, minZoom, maxZoom) };
  },
};

module.exports = utils;
