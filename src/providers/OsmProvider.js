'use strict';
const utils = require('../utils');

class OsmProvider {
  constructor() {
    this.id = 'osm';
    this.name = 'OpenStreetMap';
    this.shortBadge = '◎ OSM Live';
  }

  updateConfig() {}

  getStatus() {
    return {
      ready: true,
      mode: 'OpenFreeMap + OSRM',
      detail: 'Zero-Key Live Open Data',
    };
  }

  async fetchViewportLabels() {
    // OpenFreeMap weekly live planet tiles already render fresh OSM labels directly
    return [];
  }

  async search(query, center) {
    let url =
      `https://nominatim.openstreetmap.org/search` +
      `?format=json&limit=6&q=${encodeURIComponent(query)}`;
    if (center && typeof center.lat === 'number' && typeof center.lon === 'number') {
      const d = 1.0;
      url += `&viewbox=${center.lon - d},${center.lat + d},${center.lon + d},${center.lat - d}`;
    }

    const res = await fetch(url, {
      headers: { 'User-Agent': 'mapscii-live/1.0 (https://github.com/max-lavalmullen/mapscii-live)' },
      signal: AbortSignal.timeout(7000),
    });
    if (!res.ok) {
      throw new Error(`OpenStreetMap search failed (HTTP ${res.status})`);
    }
    const data = await res.json();
    return (data || []).map((item) => ({
      name: item.name || item.display_name.split(',')[0],
      address: item.display_name || '',
      lat: parseFloat(item.lat),
      lon: parseFloat(item.lon),
      category: item.type === 'city' ? 'city' : 'poi',
      source: 'osm',
    }));
  }

  async reverseGeocode(lat, lon) {
    try {
      const url =
        `https://nominatim.openstreetmap.org/reverse` +
        `?format=json&lat=${lat}&lon=${lon}`;
      const res = await fetch(url, {
        headers: { 'User-Agent': 'mapscii-live/1.0 (https://github.com/max-lavalmullen/mapscii-live)' },
        signal: AbortSignal.timeout(5000),
      });
      if (!res.ok) return null;
      const data = await res.json();
      if (!data || !data.display_name) return null;
      return {
        name: data.name || data.display_name.split(',').slice(0, 2).join(', '),
        lat,
        lon,
      };
    } catch {
      return null;
    }
  }

  async getDirections(origin, destination, mode = 'driving') {
    const straightLineMeters = utils.haversineDistanceMeters(
      origin.lat,
      origin.lon,
      destination.lat,
      destination.lon
    );

    const profileMap = {
      driving: 'driving',
      walking: 'foot',
      cycling: 'bike',
      transit: 'driving',
    };
    const profile = profileMap[mode] || 'driving';

    try {
      const url =
        `https://router.project-osrm.org/route/v1/${profile}/` +
        `${origin.lon},${origin.lat};${destination.lon},${destination.lat}` +
        `?overview=full&geometries=polyline`;
      const res = await fetch(url, {
        headers: { 'User-Agent': 'mapscii-live/1.0' },
        signal: AbortSignal.timeout(8000),
      });
      if (res.ok) {
        const data = await res.json();
        const route = data.routes && data.routes[0];
        if (route) {
          const geometry = route.geometry
            ? utils.decodePolyline(route.geometry)
            : [origin, destination];
          return {
            provider: this.name,
            mode,
            distanceMeters: route.distance,
            durationSeconds: route.duration,
            straightLineMeters,
            summary: '',
            geometry,
            isStraightLineFallback: false,
          };
        }
      }
    } catch {
      // Fall through to straight-line fallback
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

module.exports = OsmProvider;
