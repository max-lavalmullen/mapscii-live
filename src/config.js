'use strict';
const path = require('path');

module.exports = {
  language: 'en',

  // Live weekly-updated OpenMapTiles v3 vector tiles via OpenFreeMap TileJSON
  source: 'https://tiles.openfreemap.org/planet',

  styleFile: path.join(__dirname, '..', 'styles', 'dark.json'),
  stylesDir: path.join(__dirname, '..', 'styles'),

  initialZoom: null,
  maxZoom: 18,
  zoomStep: 0.25,

  // Classic MapSCII initial center (gives the iconic world map on launch)
  initialLat: 52.51298,
  initialLon: 13.42012,

  simplifyPolylines: false,
  useBraille: true,

  // Persisted per-snapshot in ~/.cache/mapscii-live
  persistDownloadedTiles: true,

  tileRange: 14,
  projectSize: 256,

  labelMargin: 5,

  layers: {
    housenumber: { margin: 4 },
    housenum_label: { margin: 4 },
    poi: { cluster: true, margin: 5 },
    poi_label: { cluster: true, margin: 5 },
    place: { cluster: true },
    place_label: { cluster: true },
    state_label: { cluster: true },
    aerodrome_label: { margin: 4 },
    transportation_name: { margin: 6 },
    water_name: { margin: 5 },
  },

  input: process.stdin,
  output: process.stdout,

  headless: false,
  delimeter: '\n\r',
  poiMarker: '◉',
};
