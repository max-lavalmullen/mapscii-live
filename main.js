/*
  MapSCII Live — Terminal Map Viewer
  Classic MapSCII look & feel hooked up to live Google Maps, Apple Maps & OpenStreetMap data.
  Original MapSCII by Michael Strassburger <codepoet@cpan.org>
*/
'use strict';
const path = require('path');
const yargs = require('yargs/yargs');
const { hideBin } = require('yargs/helpers');

const config = require('./src/config');
const Mapscii = require('./src/Mapscii');
const { configExists } = require('./src/userConfig');
const { runSetupWizard } = require('./src/setupWizard');

const argv = yargs(hideBin(process.argv))
  .scriptName('mapscii-live')
  .usage('$0 [options]')
  .option('latitude', {
    alias: 'lat',
    description: 'Latitude of initial center',
    default: config.initialLat,
    type: 'number',
  })
  .option('longitude', {
    alias: 'lon',
    description: 'Longitude of initial center',
    default: config.initialLon,
    type: 'number',
  })
  .option('zoom', {
    alias: 'z',
    description: 'Initial zoom level',
    default: config.initialZoom,
    type: 'number',
  })
  .option('width', {
    alias: 'w',
    description: 'Fixed width of rendering (columns)',
    type: 'number',
  })
  .option('height', {
    alias: 'h',
    description: 'Fixed height of rendering (rows)',
    type: 'number',
  })
  .option('braille', {
    alias: 'b',
    description: 'Activate Braille rendering',
    default: config.useBraille,
    type: 'boolean',
  })
  .option('headless', {
    alias: 'H',
    description: 'Render once without interactive keyboard/mouse',
    default: config.headless,
    type: 'boolean',
  })
  .option('provider', {
    alias: 'p',
    description: 'Live map data provider (google, apple, osm)',
    choices: ['google', 'apple', 'osm'],
    type: 'string',
  })
  .option('theme', {
    alias: 't',
    description: 'Color theme (dark, bright)',
    choices: ['dark', 'bright'],
    type: 'string',
  })
  .option('units', {
    alias: 'u',
    description: 'Distance units (auto, mi, km)',
    choices: ['auto', 'mi', 'km'],
    type: 'string',
  })
  .option('tile_source', {
    alias: 'tileSource',
    description: 'URL (TileJSON or {z}/{x}/{y}.pbf) or path to .mbtiles',
    default: config.source,
    type: 'string',
  })
  .option('style_file', {
    alias: 'style',
    description: 'Path to custom Mapbox style JSON file',
    type: 'string',
  })
  .option('setup', {
    description: 'Run the interactive API keys & preferences setup wizard',
    default: false,
    type: 'boolean',
  })
  .option('no-setup', {
    description: 'Skip the first-run setup wizard',
    default: false,
    type: 'boolean',
  })
  .strict()
  .help()
  .argv;

async function main() {
  const isTTY = Boolean(process.stdin.isTTY && process.stdout.isTTY);

  // First-run CLI setup interface so each user configures their own API keys locally
  if (argv.setup || (!configExists() && !argv.noSetup && !argv.headless && isTTY)) {
    await runSetupWizard({ isFirstRun: !configExists() });
  }

  let styleFile = argv.style_file;
  if (!styleFile && argv.theme) {
    styleFile = path.join(config.stylesDir, `${argv.theme}.json`);
  }

  const options = {
    initialLat: argv.latitude,
    initialLon: argv.longitude,
    initialZoom: argv.zoom,
    size: {
      width: argv.width,
      height: argv.height,
    },
    useBraille: argv.braille,
    headless: argv.headless,
    source: argv.tile_source,
    styleFile: styleFile || config.styleFile,
    provider: argv.provider,
    theme: argv.theme,
    units: argv.units,
  };

  const mapscii = new Mapscii(options);

  const onSignal = () => {
    mapscii.cleanup();
    process.exit(0);
  };
  process.on('SIGINT', onSignal);
  process.on('SIGTERM', onSignal);

  await mapscii.init();
}

main().catch((err) => {
  process.stdout.write('\x1B[0m\x1B[?25h\n');
  console.error('Failed to start MapSCII Live.');
  console.error(err);
  process.exit(1);
});
