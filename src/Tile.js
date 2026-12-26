/*
  MapSCII Live — VectorTile parser & spatial index builder
  Supports OpenMapTiles v3 (OpenFreeMap) and legacy osm2vectortiles
  Based on MapSCII by Michael Strassburger <codepoet@cpan.org>
*/
'use strict';
const { VectorTile } = require('@mapbox/vector-tile');
const Protobuf = require('pbf');
const zlib = require('zlib');
const RBush = require('rbush');
const x256 = require('x256');

const config = require('./config');
const utils = require('./utils');

class Tile {
  constructor(styler) {
    this.styler = styler;
    this.layers = {};
  }

  async load(buffer) {
    if (!buffer || buffer.length === 0) {
      this.layers = {};
      return this;
    }
    const unzipped = await this._unzipIfNeeded(buffer);
    this._loadTile(unzipped);
    this._loadLayers();
    return this;
  }

  _loadTile(buffer) {
    this.tile = new VectorTile(new Protobuf(buffer));
  }

  _unzipIfNeeded(buffer) {
    return new Promise((resolve, reject) => {
      if (this._isGzipped(buffer)) {
        zlib.gunzip(buffer, (err, data) => {
          if (err) reject(err);
          else resolve(data);
        });
      } else {
        resolve(buffer);
      }
    });
  }

  _isGzipped(buffer) {
    return buffer.length >= 2 && buffer[0] === 0x1f && buffer[1] === 0x8b;
  }

  _extractLabel(props) {
    const lang = config.language || 'en';
    return (
      props[`name:${lang}`] ||
      props[`name_${lang}`] ||
      props['name:en'] ||
      props.name_en ||
      props['name:latin'] ||
      props.name ||
      props.housenumber ||
      props.house_num ||
      undefined
    );
  }

  _loadLayers() {
    const layers = {};
    const colorCache = {};

    for (const name in this.tile.layers) {
      const layer = this.tile.layers[name];
      const nodes = [];

      for (let i = 0; i < layer.length; i++) {
        const feature = layer.feature(i);
        feature.properties.$type = [undefined, 'Point', 'LineString', 'Polygon'][feature.type];

        let style = null;
        if (this.styler) {
          style = this.styler.getStyleFor(name, feature);
          if (!style) continue;
        }

        let color =
          style.paint['line-color'] ||
          style.paint['fill-color'] ||
          style.paint['text-color'];

        if (color && typeof color === 'object' && Array.isArray(color.stops)) {
          color = color.stops[0][1];
        }
        if (!color) continue;

        const colorCode =
          colorCache[color] || (colorCache[color] = x256(utils.hex2rgb(color)));

        const geometries = feature.loadGeometry();
        const sort =
          feature.properties.rank ??
          feature.properties.localrank ??
          feature.properties.scalerank ??
          100;

        const label =
          style.type === 'symbol' ? this._extractLabel(feature.properties) : undefined;

        if (style.type === 'fill') {
          nodes.push(
            this._addBoundaries(true, {
              layer: name,
              style,
              label,
              sort,
              points: geometries,
              color: colorCode,
            })
          );
        } else {
          for (const points of geometries) {
            nodes.push(
              this._addBoundaries(false, {
                layer: name,
                style,
                label,
                sort,
                points,
                color: colorCode,
              })
            );
          }
        }
      }

      const tree = new RBush(18);
      tree.load(nodes);
      layers[name] = {
        extent: layer.extent,
        tree,
      };
    }

    this.layers = layers;
    return layers;
  }

  _addBoundaries(deep, data) {
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    const points = deep ? data.points[0] || [] : data.points || [];
    for (const p of points) {
      if (p.x < minX) minX = p.x;
      if (p.x > maxX) maxX = p.x;
      if (p.y < minY) minY = p.y;
      if (p.y > maxY) maxY = p.y;
    }
    data.minX = minX;
    data.maxX = maxX;
    data.minY = minY;
    data.maxY = maxY;
    return data;
  }
}

module.exports = Tile;
