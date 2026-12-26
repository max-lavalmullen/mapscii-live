'use strict';
const GoogleMapsProvider = require('./GoogleMapsProvider');
const AppleMapsProvider = require('./AppleMapsProvider');
const OsmProvider = require('./OsmProvider');

class ProviderManager {
  constructor(userConfig) {
    this.providers = [
      new GoogleMapsProvider(userConfig),
      new AppleMapsProvider(userConfig),
      new OsmProvider(userConfig),
    ];
    this.byId = new Map(this.providers.map((p) => [p.id, p]));

    const preferred = (userConfig && userConfig.defaultProvider) || 'osm';
    this.activeId = this.byId.has(preferred) ? preferred : 'osm';
  }

  updateConfig(userConfig) {
    for (const p of this.providers) {
      p.updateConfig(userConfig);
    }
  }

  list() {
    return this.providers.map((p) => ({
      id: p.id,
      name: p.name,
      shortBadge: p.shortBadge,
      active: p.id === this.activeId,
      status: p.getStatus(),
    }));
  }

  getActive() {
    return this.byId.get(this.activeId);
  }

  setActive(id) {
    if (!this.byId.has(id)) {
      throw new Error(`Unknown provider: ${id}`);
    }
    this.activeId = id;
    return this.getActive();
  }

  async fetchViewportLabels(bounds, zoom) {
    return this.getActive().fetchViewportLabels(bounds, zoom);
  }

  async search(query, center) {
    return this.getActive().search(query, center);
  }

  async reverseGeocode(lat, lon) {
    return this.getActive().reverseGeocode(lat, lon);
  }

  async getDirections(origin, destination, mode) {
    return this.getActive().getDirections(origin, destination, mode);
  }
}

module.exports = ProviderManager;
