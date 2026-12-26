/*
  MapSCII Live — Mapbox Style Spec filter compiler
  Based on MapSCII by Michael Strassburger <codepoet@cpan.org>
  (Fixes upstream `all` and `none` filter logic bugs)
*/
'use strict';

class Styler {
  constructor(style) {
    const cloned = JSON.parse(JSON.stringify(style));
    this.styleById = {};
    this.styleByLayer = {};
    this.styleName = cloned.name;

    if (cloned.constants) {
      this._replaceConstants(cloned.constants, cloned.layers);
    }

    for (const layer of cloned.layers) {
      if (layer.ref && this.styleById[layer.ref]) {
        for (const ref of ['type', 'source-layer', 'minzoom', 'maxzoom', 'filter']) {
          if (this.styleById[layer.ref][ref] && !layer[ref]) {
            layer[ref] = this.styleById[layer.ref][ref];
          }
        }
      }

      layer.appliesTo = this._compileFilter(layer.filter);

      const sourceLayer = layer['source-layer'];
      if (sourceLayer) {
        if (!this.styleByLayer[sourceLayer]) {
          this.styleByLayer[sourceLayer] = [];
        }
        this.styleByLayer[sourceLayer].push(layer);
      }
      this.styleById[layer.id] = layer;
    }
  }

  getStyleFor(layer, feature) {
    const candidates = this.styleByLayer[layer];
    if (!candidates) return false;

    for (const style of candidates) {
      if (style.appliesTo(feature)) {
        return style;
      }
    }
    return false;
  }

  _replaceConstants(constants, tree) {
    for (const id in tree) {
      const node = tree[id];
      if (node && typeof node === 'object') {
        if (node.constructor && /Stream/.test(node.constructor.name)) continue;
        this._replaceConstants(constants, node);
      } else if (typeof node === 'string' && node.charAt(0) === '@') {
        if (constants[node] !== undefined) {
          tree[id] = constants[node];
        }
      }
    }
  }

  _compileFilter(filter) {
    if (!Array.isArray(filter) || filter.length === 0) {
      return () => true;
    }
    switch (filter[0]) {
      case 'all': {
        const subFilters = filter.slice(1).map((sub) => this._compileFilter(sub));
        return (feature) => subFilters.every((fn) => fn(feature));
      }
      case 'any': {
        const subFilters = filter.slice(1).map((sub) => this._compileFilter(sub));
        return (feature) => subFilters.some((fn) => fn(feature));
      }
      case 'none': {
        const subFilters = filter.slice(1).map((sub) => this._compileFilter(sub));
        return (feature) => subFilters.every((fn) => !fn(feature));
      }
      case '==':
        return (feature) => feature.properties[filter[1]] === filter[2];
      case '!=':
        return (feature) => feature.properties[filter[1]] !== filter[2];
      case 'in': {
        const values = filter.slice(2);
        return (feature) => values.includes(feature.properties[filter[1]]);
      }
      case '!in': {
        const values = filter.slice(2);
        return (feature) => !values.includes(feature.properties[filter[1]]);
      }
      case 'has':
        return (feature) => feature.properties[filter[1]] !== undefined;
      case '!has':
        return (feature) => feature.properties[filter[1]] === undefined;
      case '>':
        return (feature) => feature.properties[filter[1]] > filter[2];
      case '>=':
        return (feature) => feature.properties[filter[1]] >= filter[2];
      case '<':
        return (feature) => feature.properties[filter[1]] < filter[2];
      case '<=':
        return (feature) => feature.properties[filter[1]] <= filter[2];
      default:
        return () => true;
    }
  }
}

module.exports = Styler;
