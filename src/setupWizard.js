'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const readline = require('readline');
const {
  CONFIG_PATH,
  loadRawConfig,
  saveUserConfig,
  maskSecret,
} = require('./userConfig');

const C = {
  reset: '\x1B[0m',
  bold: '\x1B[1m',
  dim: '\x1B[2m',
  cyan: '\x1B[36m',
  green: '\x1B[32m',
  yellow: '\x1B[33m',
  blue: '\x1B[34m',
  white: '\x1B[37m',
};

function expandHome(p) {
  if (!p) return '';
  if (p.startsWith('~/')) {
    return path.join(os.homedir(), p.slice(2));
  }
  return p;
}

function ask(rl, prompt) {
  return new Promise((resolve) => {
    rl.question(prompt, (answer) => resolve(answer.trim()));
  });
}

/**
 * Interactive CLI setup wizard for API keys & user preferences.
 * Each user stores their own keys locally in ~/.config/mapscii-live/config.json (0600).
 */
async function runSetupWizard(options = {}) {
  const { isFirstRun = false } = options;
  const current = loadRawConfig();

  const rl = readline.createInterface({
    input: process.stdin,
    output: process.stdout,
  });

  try {
    process.stdout.write('\x1B[2J\x1B[H');
    console.log(`${C.bold}${C.cyan}╔══════════════════════════════════════════════════════════════╗${C.reset}`);
    console.log(`${C.bold}${C.cyan}║               MapSCII Live — API & Provider Setup            ║${C.reset}`);
    console.log(`${C.bold}${C.cyan}╚══════════════════════════════════════════════════════════════╝${C.reset}`);
    console.log('');
    if (isFirstRun) {
      console.log(
        `${C.white}Welcome to MapSCII Live!${C.reset} Bring your own Google Maps and/or Apple Maps`
      );
      console.log(
        `API keys for live place names, search, and route distances.`
      );
    } else {
      console.log(`${C.white}Update your local MapSCII Live API keys and preferences.${C.reset}`);
    }
    console.log(
      `${C.dim}Keys are saved privately to ${CONFIG_PATH} (chmod 600).${C.reset}`
    );
    console.log(
      `${C.dim}Press Enter at any step to keep the current value or skip.${C.reset}\n`
    );

    // --- 1. Google Maps ---
    console.log(`${C.bold}${C.yellow}1. Google Maps (Live Places, Geocoding & Route Distances)${C.reset}`);
    console.log(
      `${C.dim}   Recommended Google Cloud APIs: Places API (New), Geocoding API, Routes API${C.reset}`
    );
    console.log(
      `${C.dim}   Current key: ${maskSecret(current.google.apiKey)}${C.reset}`
    );
    const gKeyInput = await ask(
      rl,
      `   Google Maps API Key ${C.dim}(paste key, Enter to keep/skip, 'clear' to remove)${C.reset}: `
    );
    if (gKeyInput.toLowerCase() === 'clear') {
      current.google.apiKey = '';
    } else if (gKeyInput) {
      current.google.apiKey = gKeyInput;
    }
    console.log('');

    // --- 2. Apple Maps ---
    console.log(`${C.bold}${C.yellow}2. Apple Maps (Live Search, POIs & Directions)${C.reset}`);
    const isMac = process.platform === 'darwin';
    if (isMac) {
      console.log(`   ${C.green}[1]${C.reset} Native macOS MapKit ${C.dim}(zero-key — works out of the box on macOS)${C.reset}`);
      console.log(`   ${C.green}[2]${C.reset} Apple Maps Server API ${C.dim}(Team ID + Key ID + .p8 private key, or JWT token)${C.reset}`);
      console.log(`   ${C.green}[3]${C.reset} Keep current ${C.dim}(mode: ${current.apple.mode})${C.reset}`);
      const appleChoice = await ask(rl, `   Choose Apple Maps mode [1/2/3] (default 3): `);
      if (appleChoice === '1') {
        current.apple.mode = 'native-macos';
      } else if (appleChoice === '2') {
        current.apple.mode = 'server';
        await promptAppleServerCreds(rl, current);
      }
    } else {
      console.log(
        `${C.dim}   Apple Maps Server API requires an Apple Developer Maps key (.p8) or JWT token.${C.reset}`
      );
      const wantApple = await ask(
        rl,
        `   Configure Apple Maps Server API now? [y/N]: `
      );
      if (wantApple.toLowerCase() === 'y' || wantApple.toLowerCase() === 'yes') {
        current.apple.mode = 'server';
        await promptAppleServerCreds(rl, current);
      }
    }
    console.log('');

    // --- 3. Default Provider ---
    const suggestedProvider = current.google.apiKey
      ? 'google'
      : isMac || current.apple.token || current.apple.teamId
        ? 'apple'
        : 'osm';
    const providerLabelMap = { google: '1', apple: '2', osm: '3' };
    const defaultNum = providerLabelMap[suggestedProvider];

    console.log(`${C.bold}${C.yellow}3. Default Live Provider${C.reset} ${C.dim}(you can switch anytime from the top-right dropdown)${C.reset}`);
    console.log(`   ${C.green}[1]${C.reset} Google Maps (Live)${current.google.apiKey ? '' : ` ${C.dim}(no key set)${C.reset}`}`);
    console.log(`   ${C.green}[2]${C.reset} Apple Maps (Live)${isMac ? ` ${C.dim}(macOS MapKit ready)${C.reset}` : ''}`);
    console.log(`   ${C.green}[3]${C.reset} OpenStreetMap (Live — zero-key OpenFreeMap + OSRM)`);
    const provChoice = await ask(rl, `   Choose default [1/2/3] (default ${defaultNum}): `);
    if (provChoice === '1') current.defaultProvider = 'google';
    else if (provChoice === '2') current.defaultProvider = 'apple';
    else if (provChoice === '3') current.defaultProvider = 'osm';
    else current.defaultProvider = suggestedProvider;
    console.log('');

    // --- 4. Distance Units ---
    console.log(`${C.bold}${C.yellow}4. Distance Units${C.reset}`);
    console.log(`   ${C.green}[1]${C.reset} Both mi & km (auto)   ${C.green}[2]${C.reset} Miles (mi)   ${C.green}[3]${C.reset} Kilometers (km)`);
    const unitChoice = await ask(rl, `   Choose units [1/2/3] (default 1): `);
    if (unitChoice === '2') current.units = 'mi';
    else if (unitChoice === '3') current.units = 'km';
    else if (unitChoice === '1' || !current.units) current.units = 'auto';

    const saved = saveUserConfig(current);
    console.log('');
    console.log(`${C.green}✓ Saved configuration to ${CONFIG_PATH}${C.reset}`);
    console.log(`${C.dim}  Launching MapSCII Live...${C.reset}`);
    return saved;
  } finally {
    rl.close();
  }
}

async function promptAppleServerCreds(rl, current) {
  console.log(`${C.dim}   Option A: Paste an Apple Maps Server API JWT token directly${C.reset}`);
  console.log(`${C.dim}   Option B: Leave token blank and provide Team ID + Key ID + .p8 key path${C.reset}`);
  const tok = await ask(
    rl,
    `   Apple Maps JWT Token ${C.dim}(current: ${maskSecret(current.apple.token)}, Enter to skip, 'clear' to remove)${C.reset}: `
  );
  if (tok.toLowerCase() === 'clear') {
    current.apple.token = '';
  } else if (tok) {
    current.apple.token = tok;
    return;
  }

  const teamId = await ask(
    rl,
    `   Apple Developer Team ID ${C.dim}(current: ${current.apple.teamId || 'none'})${C.reset}: `
  );
  if (teamId) current.apple.teamId = teamId;

  const keyId = await ask(
    rl,
    `   Apple Maps Key ID ${C.dim}(current: ${current.apple.keyId || 'none'})${C.reset}: `
  );
  if (keyId) current.apple.keyId = keyId;

  const keyPath = await ask(
    rl,
    `   Path to .p8 Private Key ${C.dim}(current: ${current.apple.privateKeyPath || 'none'})${C.reset}: `
  );
  if (keyPath) {
    const expanded = expandHome(keyPath);
    if (!fs.existsSync(expanded)) {
      console.log(`   ${C.yellow}⚠ Note: File not found at ${expanded} (saved path anyway)${C.reset}`);
    }
    current.apple.privateKeyPath = expanded;
  }
}

module.exports = {
  runSetupWizard,
};
