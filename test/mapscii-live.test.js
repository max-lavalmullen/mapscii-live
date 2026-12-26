'use strict';
const { describe, it } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');

const utils = require('../src/utils');
const Styler = require('../src/Styler');
const Overlay = require('../src/ui/Overlay');
const ProviderManager = require('../src/providers/ProviderManager');
const GoogleMapsProvider = require('../src/providers/GoogleMapsProvider');
const AppleMapsProvider = require('../src/providers/AppleMapsProvider');
const OsmProvider = require('../src/providers/OsmProvider');
const { maskSecret } = require('../src/userConfig');

describe('utils — geo, distance, and polyline helpers', () => {
  it('computes accurate Haversine distance between NYC and London', () => {
    const meters = utils.haversineDistanceMeters(40.7128, -74.006, 51.5074, -0.1278);
    const km = meters / 1000;
    assert.ok(km > 5550 && km < 5600, `Expected ~5570 km, got ${km}`);
  });

  it('formats distances for auto, mi, and km units', () => {
    assert.equal(utils.formatDistance(1609.344, 'mi'), '1.0 mi');
    assert.equal(utils.formatDistance(2500, 'km'), '2.5 km');
    assert.match(utils.formatDistance(10000, 'auto'), /mi.*km/);
    assert.equal(utils.formatDistance(450, 'km'), '450 m');
  });

  it('formats travel durations cleanly', () => {
    assert.equal(utils.formatDuration(45), '1 min');
    assert.equal(utils.formatDuration(2460), '41 min');
    assert.equal(utils.formatDuration(5400), '1 hr 30 min');
    assert.equal(utils.formatDuration(7200), '2 hr');
  });

  it('decodes standard Google encoded polylines', () => {
    // Classic Google Encoded Polyline Algorithm example:
    // (38.5, -120.2), (40.7, -120.95), (43.252, -126.453)
    const pts = utils.decodePolyline('_p~iF~ps|U_ulLnnqC_mqNvxq`@');
    assert.equal(pts.length, 3);
    assert.ok(Math.abs(pts[0].lat - 38.5) < 0.001);
    assert.ok(Math.abs(pts[0].lon - -120.2) < 0.001);
    assert.ok(Math.abs(pts[2].lat - 43.252) < 0.001);
    assert.ok(Math.abs(pts[2].lon - -126.453) < 0.001);
  });

  it('round-trips lat/lon <-> tile coordinates', () => {
    const tile = utils.ll2tile(-73.9857, 40.7484, 12);
    const ll = utils.tile2ll(tile.x, tile.y, 12);
    assert.ok(Math.abs(ll.lat - 40.7484) < 0.0001);
    assert.ok(Math.abs(ll.lon - -73.9857) < 0.0001);
  });
});

describe('Styler — OpenMapTiles v3 styles & fixed filter compiler', () => {
  it('evaluates all/any/none filters accurately', () => {
    const darkStyle = JSON.parse(
      fs.readFileSync(path.join(__dirname, '..', 'styles', 'dark.json'), 'utf8')
    );
    const styler = new Styler(darkStyle);

    // Should match boundary_country (admin_level === 2 && maritime !== 1)
    const countryBorder = styler.getStyleFor('boundary', {
      properties: { admin_level: 2, maritime: 0 },
    });
    assert.equal(countryBorder.id, 'boundary_country');

    // Maritime boundary should match boundary_country_maritime, NOT boundary_country
    const maritimeBorder = styler.getStyleFor('boundary', {
      properties: { admin_level: 2, maritime: 1 },
    });
    assert.equal(maritimeBorder.id, 'boundary_country_maritime');

    // OpenMapTiles v3 place city
    const cityStyle = styler.getStyleFor('place', {
      properties: { class: 'city', name: 'New York' },
    });
    assert.equal(cityStyle.id, 'place_city');
  });
});

describe('Overlay — provider dropdown & hit testing', () => {
  it('renders provider dropdown and detects clicks on pill and menu items', () => {
    const pm = new ProviderManager({ defaultProvider: 'google', google: { apiKey: '' }, apple: {} });
    const overlay = new Overlay();
    const rendered = overlay.render({
      cols: 100,
      rows: 30,
      activeProvider: pm.getActive(),
      providers: pm.list(),
      dropdownOpen: true,
      dropdownIndex: 0,
      liveStatus: 'idle',
      modal: null,
      route: null,
      units: 'auto',
    });

    assert.ok(rendered.includes('Google Maps'));
    assert.ok(rendered.includes('Apple Maps'));
    assert.ok(rendered.includes('OpenStreetMap'));
    assert.ok(rendered.includes('Configure API Keys'));

    // Pill click on row 1 near right edge
    const pillHit = overlay.hitTest(95, 1);
    assert.equal(pillHit && pillHit.action, 'toggle-dropdown');

    // First provider row on row 3
    const googleHit = overlay.hitTest(85, 3);
    assert.equal(googleHit && googleHit.action, 'select-provider');
    assert.equal(googleHit && googleHit.providerId, 'google');

    // Second provider row on row 4
    const appleHit = overlay.hitTest(85, 4);
    assert.equal(appleHit && appleHit.action, 'select-provider');
    assert.equal(appleHit && appleHit.providerId, 'apple');

    // Setup row on row 7
    const setupHit = overlay.hitTest(85, 7);
    assert.equal(setupHit && setupHit.action, 'open-setup');
  });

  it('renders Google Maps-style route banner with distance and ETA', () => {
    const pm = new ProviderManager({ defaultProvider: 'osm' });
    const overlay = new Overlay();
    const out = overlay.render({
      cols: 120,
      rows: 30,
      activeProvider: pm.getActive(),
      providers: pm.list(),
      dropdownOpen: false,
      dropdownIndex: 0,
      liveStatus: 'idle',
      modal: null,
      route: {
        originName: 'Central Park',
        destinationName: 'JFK Airport',
        mode: 'driving',
        distanceMeters: 27400,
        durationSeconds: 2460,
        straightLineMeters: 20600,
        isStraightLineFallback: false,
      },
      units: 'auto',
    });

    assert.ok(out.includes('Central Park'));
    assert.ok(out.includes('JFK Airport'));
    assert.ok(out.includes('41 min'));
    assert.ok(out.includes('mi'));
    assert.ok(out.includes('km'));
  });
});

describe('Providers & User Config', () => {
  it('masks API keys safely', () => {
    assert.equal(maskSecret(''), '(not set)');
    assert.equal(maskSecret('short'), '****');
    assert.equal(maskSecret('AIzaSyD-1234567890-ABCD'), 'AIza…ABCD');
  });

  it('reports accurate readiness for Google, Apple, and OSM', () => {
    const gEmpty = new GoogleMapsProvider({ google: { apiKey: '' } });
    assert.equal(gEmpty.getStatus().ready, false);

    const gKeyed = new GoogleMapsProvider({ google: { apiKey: 'test-key' } });
    assert.equal(gKeyed.getStatus().ready, true);

    const osm = new OsmProvider();
    assert.equal(osm.getStatus().ready, true);

    const apple = new AppleMapsProvider({ apple: { mode: 'auto' } });
    if (process.platform === 'darwin') {
      assert.equal(apple.getStatus().ready, true);
    }
  });
});
