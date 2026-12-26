'use strict';
const utils = require('../utils');

const CACHE_TTL_MS = 5 * 60 * 1000;

class GoogleMapsProvider {
  constructor(userConfig) {
    this.id = 'google';
    this.name = 'Google Maps';
    this.shortBadge = 'G Google Maps';
    this.updateConfig(userConfig);
    this.labelCache = new Map();
  }

  updateConfig(userConfig) {
    this.apiKey = (userConfig && userConfig.google && userConfig.google.apiKey) || '';
    this.labelCache && this.labelCache.clear();
  }

  getStatus() {
    if (this.apiKey) {
      return { ready: true, mode: 'Google Maps API', detail: 'Places & Routes Live' };
    }
    return {
      ready: false,
      mode: 'API Key Required',
      detail: 'Press K to add your Google Maps API key',
    };
  }

  _classifyGoogleTypes(types = [], primaryType = '') {
    const all = [primaryType, ...(types || [])].filter(Boolean);
    if (all.some((t) => t === 'country')) return { category: 'country', rank: 1 };
    if (all.some((t) => t === 'administrative_area_level_1')) return { category: 'state', rank: 2 };
    if (all.some((t) => t === 'locality')) return { category: 'city', rank: 3 };
    if (all.some((t) => ['sublocality', 'neighborhood', 'sublocality_level_1'].includes(t))) {
      return { category: 'neighborhood', rank: 5 };
    }
    if (all.some((t) => t.includes('airport'))) return { category: 'airport', rank: 6 };
    if (
      all.some((t) =>
        ['transit_station', 'subway_station', 'train_station', 'light_rail_station'].includes(t)
      )
    ) {
      return { category: 'transit', rank: 8 };
    }
    if (all.some((t) => ['park', 'national_park', 'natural_feature'].includes(t))) {
      return { category: 'park', rank: 10 };
    }
    if (
      all.some((t) =>
        ['tourist_attraction', 'museum', 'stadium', 'university', 'historical_landmark'].includes(t)
      )
    ) {
      return { category: 'landmark', rank: 12 };
    }
    return { category: 'poi', rank: 20 };
  }

  _getCacheKey(bounds, zoom) {
    const zBucket = Math.floor(zoom);
    const step = zBucket >= 14 ? 0.01 : zBucket >= 11 ? 0.05 : zBucket >= 7 ? 0.5 : 3.0;
    const lat = Math.round(((bounds.north + bounds.south) / 2) / step) * step;
    const lon = Math.round(((bounds.east + bounds.west) / 2) / step) * step;
    return `${zBucket}:${lat.toFixed(3)}:${lon.toFixed(3)}`;
  }

  async fetchViewportLabels(bounds, zoom) {
    if (!this.apiKey) return [];
    // At world zoom (< 4.5), keep classic country labels from base tiles without burning Places quota
    if (zoom < 4.5) return [];

    const cacheKey = this._getCacheKey(bounds, zoom);
    const cached = this.labelCache.get(cacheKey);
    if (cached && Date.now() - cached.ts < CACHE_TTL_MS) {
      return cached.items;
    }

    const centerLat = (bounds.north + bounds.south) / 2;
    const centerLon = (bounds.east + bounds.west) / 2;
    const diagMeters = utils.haversineDistanceMeters(
      bounds.south,
      bounds.west,
      bounds.north,
      bounds.east
    );
    const radius = Math.min(50000, Math.max(400, Math.round(diagMeters * 0.45)));

    let items = [];

    if (zoom >= 10.5) {
      items = await this._fetchNearbyPlacesNew(centerLat, centerLon, radius, zoom);
      if (items === null) {
        items = await this._fetchNearbyPlacesLegacy(centerLat, centerLon, radius);
      }
    } else {
      items = await this._fetchRegionalNames(centerLat, centerLon);
    }

    const result = Array.isArray(items) ? items : [];
    this.labelCache.set(cacheKey, { ts: Date.now(), items: result });
    if (this.labelCache.size > 120) {
      const oldest = this.labelCache.keys().next().value;
      this.labelCache.delete(oldest);
    }
    return result;
  }

  async _fetchNearbyPlacesNew(lat, lon, radius, zoom = 14) {
    try {
      const body = {
        maxResultCount: 20,
        rankPreference: 'POPULARITY',
        locationRestriction: {
          circle: {
            center: { latitude: lat, longitude: lon },
            radius,
          },
        },
      };
      // At city zoom, highlight major landmarks, parks, transit, airports, museums
      if (zoom < 14) {
        body.includedTypes = [
          'airport',
          'train_station',
          'subway_station',
          'park',
          'national_park',
          'museum',
          'stadium',
          'university',
          'tourist_attraction',
          'historical_landmark',
          'hospital',
          'zoo',
        ];
      }

      const res = await fetch('https://places.googleapis.com/v1/places:searchNearby', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'X-Goog-Api-Key': this.apiKey,
          'X-Goog-FieldMask':
            'places.displayName,places.location,places.primaryType,places.types',
        },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(6000),
      });

      if (!res.ok) return null;
      const data = await res.json();
      const places = data.places || [];
      return places
        .map((p, idx) => {
          const name = p.displayName && p.displayName.text;
          const loc = p.location;
          if (!name || !loc) return null;
          const { category, rank } = this._classifyGoogleTypes(p.types, p.primaryType);
          return {
            name,
            lat: loc.latitude,
            lon: loc.longitude,
            category,
            rank: rank + idx * 0.1,
            source: 'google',
          };
        })
        .filter(Boolean);
    } catch {
      return null;
    }
  }

  async _fetchNearbyPlacesLegacy(lat, lon, radius) {
    try {
      const url =
        `https://maps.googleapis.com/maps/api/place/nearbysearch/json` +
        `?location=${lat},${lon}&radius=${radius}&key=${encodeURIComponent(this.apiKey)}`;
      const res = await fetch(url, { signal: AbortSignal.timeout(6000) });
      if (!res.ok) return [];
      const data = await res.json();
      if (data.status !== 'OK' && data.status !== 'ZERO_RESULTS') return [];
      return (data.results || [])
        .map((p, idx) => {
          const loc = p.geometry && p.geometry.location;
          if (!p.name || !loc) return null;
          const { category, rank } = this._classifyGoogleTypes(p.types);
          return {
            name: p.name,
            lat: loc.lat,
            lon: loc.lng,
            category,
            rank: rank + idx * 0.1,
            source: 'google',
          };
        })
        .filter(Boolean);
    } catch {
      return [];
    }
  }

  async _fetchRegionalNames(lat, lon) {
    try {
      const url =
        `https://maps.googleapis.com/maps/api/geocode/json` +
        `?latlng=${lat},${lon}&result_type=locality|administrative_area_level_1|sublocality&key=${encodeURIComponent(this.apiKey)}`;
      const res = await fetch(url, { signal: AbortSignal.timeout(5000) });
      if (!res.ok) return [];
      const data = await res.json();
      if (!Array.isArray(data.results)) return [];
      const items = [];
      for (const r of data.results.slice(0, 6)) {
        const comp = r.address_components && r.address_components[0];
        const loc = r.geometry && r.geometry.location;
        if (!comp || !loc) continue;
        const { category, rank } = this._classifyGoogleTypes(r.types);
        items.push({
          name: comp.long_name,
          lat: loc.lat,
          lon: loc.lng,
          category,
          rank,
          source: 'google',
        });
      }
      return items;
    } catch {
      return [];
    }
  }

  async search(query, center) {
    if (!this.apiKey) {
      throw new Error('Google Maps API key not configured. Press K to set your key.');
    }

    // Try Places API (New) Text Search first
    try {
      const body = {
        textQuery: query,
        maxResultCount: 6,
      };
      if (center && typeof center.lat === 'number' && typeof center.lon === 'number') {
        body.locationBias = {
          circle: {
            center: { latitude: center.lat, longitude: center.lon },
            radius: 50000,
          },
        };
      }

      const res = await fetch('https://places.googleapis.com/v1/places:searchText', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'X-Goog-Api-Key': this.apiKey,
          'X-Goog-FieldMask':
            'places.displayName,places.formattedAddress,places.location,places.primaryType,places.types',
        },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(7000),
      });

      if (res.ok) {
        const data = await res.json();
        if (Array.isArray(data.places) && data.places.length > 0) {
          return data.places
            .map((p) => ({
              name: (p.displayName && p.displayName.text) || query,
              address: p.formattedAddress || '',
              lat: p.location.latitude,
              lon: p.location.longitude,
              category: this._classifyGoogleTypes(p.types, p.primaryType).category,
              source: 'google',
            }))
            .filter((p) => typeof p.lat === 'number' && typeof p.lon === 'number');
        }
      }
    } catch {
      // Fall through to Geocoding API
    }

    // Fallback to Google Geocoding API
    const geoUrl =
      `https://maps.googleapis.com/maps/api/geocode/json` +
      `?address=${encodeURIComponent(query)}&key=${encodeURIComponent(this.apiKey)}`;
    const res = await fetch(geoUrl, { signal: AbortSignal.timeout(7000) });
    if (!res.ok) {
      throw new Error(`Google Maps search failed (HTTP ${res.status})`);
    }
    const data = await res.json();
    if (data.status === 'REQUEST_DENIED') {
      throw new Error(data.error_message || 'Google Maps API key denied — check enabled APIs');
    }
    return (data.results || []).slice(0, 6).map((r) => ({
      name:
        (r.address_components && r.address_components[0] && r.address_components[0].long_name) ||
        r.formatted_address,
      address: r.formatted_address || '',
      lat: r.geometry.location.lat,
      lon: r.geometry.location.lng,
      category: this._classifyGoogleTypes(r.types).category,
      source: 'google',
    }));
  }

  async reverseGeocode(lat, lon) {
    if (!this.apiKey) return null;
    try {
      const url =
        `https://maps.googleapis.com/maps/api/geocode/json` +
        `?latlng=${lat},${lon}&key=${encodeURIComponent(this.apiKey)}`;
      const res = await fetch(url, { signal: AbortSignal.timeout(5000) });
      if (!res.ok) return null;
      const data = await res.json();
      const first = data.results && data.results[0];
      if (!first) return null;
      return {
        name: first.formatted_address,
        lat,
        lon,
      };
    } catch {
      return null;
    }
  }

  async getDirections(origin, destination, mode = 'driving') {
    if (!this.apiKey) {
      throw new Error('Google Maps API key not configured. Press K to set your key.');
    }

    const straightLineMeters = utils.haversineDistanceMeters(
      origin.lat,
      origin.lon,
      destination.lat,
      destination.lon
    );

    const routesModeMap = {
      driving: 'DRIVE',
      walking: 'WALK',
      transit: 'TRANSIT',
      cycling: 'BICYCLE',
    };
    const travelMode = routesModeMap[mode] || 'DRIVE';

    // 1. Try modern Google Routes API v2
    try {
      const payload = {
        origin: { location: { latLng: { latitude: origin.lat, longitude: origin.lon } } },
        destination: {
          location: { latLng: { latitude: destination.lat, longitude: destination.lon } },
        },
        travelMode,
      };
      if (travelMode === 'DRIVE') {
        payload.routingPreference = 'TRAFFIC_AWARE';
      }

      const res = await fetch('https://routes.googleapis.com/directions/v2:computeRoutes', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'X-Goog-Api-Key': this.apiKey,
          'X-Goog-FieldMask':
            'routes.duration,routes.distanceMeters,routes.polyline.encodedPolyline,routes.description',
        },
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(8000),
      });

      if (res.ok) {
        const data = await res.json();
        const route = data.routes && data.routes[0];
        if (route) {
          const durationSeconds = route.duration
            ? parseInt(String(route.duration).replace('s', ''), 10)
            : null;
          const geometry =
            route.polyline && route.polyline.encodedPolyline
              ? utils.decodePolyline(route.polyline.encodedPolyline)
              : [origin, destination];

          return {
            provider: this.name,
            mode,
            distanceMeters: route.distanceMeters,
            durationSeconds,
            straightLineMeters,
            summary: route.description || '',
            geometry,
            isStraightLineFallback: false,
          };
        }
      }
    } catch {
      // Fall through to legacy Directions API
    }

    // 2. Fallback to Google Directions API
    try {
      const legacyMode = mode === 'cycling' ? 'bicycling' : mode;
      const url =
        `https://maps.googleapis.com/maps/api/directions/json` +
        `?origin=${origin.lat},${origin.lon}` +
        `&destination=${destination.lat},${destination.lon}` +
        `&mode=${encodeURIComponent(legacyMode)}` +
        `&key=${encodeURIComponent(this.apiKey)}`;

      const res = await fetch(url, { signal: AbortSignal.timeout(8000) });
      if (res.ok) {
        const data = await res.json();
        const route = data.routes && data.routes[0];
        const leg = route && route.legs && route.legs[0];
        if (route && leg) {
          const geometry =
            route.overview_polyline && route.overview_polyline.points
              ? utils.decodePolyline(route.overview_polyline.points)
              : [origin, destination];
          return {
            provider: this.name,
            mode,
            distanceMeters: leg.distance ? leg.distance.value : straightLineMeters,
            durationSeconds: leg.duration ? leg.duration.value : null,
            straightLineMeters,
            summary: route.summary || '',
            geometry,
            isStraightLineFallback: false,
          };
        }
      }
    } catch {
      // Fall through to straight-line fallback
    }

    // 3. Straight-line fallback (e.g., transoceanic routes or restricted API)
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

module.exports = GoogleMapsProvider;
