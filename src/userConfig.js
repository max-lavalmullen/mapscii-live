'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');

const CONFIG_DIR =
  process.platform === 'win32'
    ? path.join(process.env.APPDATA || path.join(os.homedir(), 'AppData', 'Roaming'), 'mapscii-live')
    : path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config'), 'mapscii-live');

const CONFIG_PATH = path.join(CONFIG_DIR, 'config.json');

const DEFAULT_CONFIG = {
  setupCompleted: false,
  defaultProvider: process.platform === 'darwin' ? 'apple' : 'osm',
  units: 'auto', // 'auto' (mi + km), 'mi', or 'km'
  theme: 'dark', // 'dark' | 'bright'
  google: {
    apiKey: '',
  },
  apple: {
    mode: process.platform === 'darwin' ? 'auto' : 'server', // 'auto' | 'server' | 'native-macos'
    teamId: '',
    keyId: '',
    privateKeyPath: '',
    token: '',
  },
};

function deepClone(obj) {
  return JSON.parse(JSON.stringify(obj));
}

function configExists() {
  return fs.existsSync(CONFIG_PATH);
}

function loadRawConfig() {
  const base = deepClone(DEFAULT_CONFIG);
  if (!fs.existsSync(CONFIG_PATH)) {
    return base;
  }
  try {
    const parsed = JSON.parse(fs.readFileSync(CONFIG_PATH, 'utf8'));
    return {
      ...base,
      ...parsed,
      google: { ...base.google, ...(parsed.google || {}) },
      apple: { ...base.apple, ...(parsed.apple || {}) },
    };
  } catch {
    return base;
  }
}

/**
 * Load effective user config, applying environment variable overrides
 * without persisting env secrets to disk.
 */
function loadUserConfig() {
  const cfg = loadRawConfig();

  if (process.env.GOOGLE_MAPS_API_KEY) {
    cfg.google.apiKey = process.env.GOOGLE_MAPS_API_KEY.trim();
  }
  if (process.env.APPLE_MAPS_TOKEN) {
    cfg.apple.token = process.env.APPLE_MAPS_TOKEN.trim();
  }
  if (process.env.APPLE_MAPS_TEAM_ID) {
    cfg.apple.teamId = process.env.APPLE_MAPS_TEAM_ID.trim();
  }
  if (process.env.APPLE_MAPS_KEY_ID) {
    cfg.apple.keyId = process.env.APPLE_MAPS_KEY_ID.trim();
  }
  if (process.env.APPLE_MAPS_PRIVATE_KEY_PATH) {
    cfg.apple.privateKeyPath = process.env.APPLE_MAPS_PRIVATE_KEY_PATH.trim();
  }

  return cfg;
}

function saveUserConfig(cfg) {
  fs.mkdirSync(CONFIG_DIR, { recursive: true, mode: 0o700 });
  const toSave = {
    setupCompleted: true,
    defaultProvider: cfg.defaultProvider || 'osm',
    units: cfg.units || 'auto',
    theme: cfg.theme || 'dark',
    google: {
      apiKey: (cfg.google && cfg.google.apiKey) || '',
    },
    apple: {
      mode: (cfg.apple && cfg.apple.mode) || (process.platform === 'darwin' ? 'auto' : 'server'),
      teamId: (cfg.apple && cfg.apple.teamId) || '',
      keyId: (cfg.apple && cfg.apple.keyId) || '',
      privateKeyPath: (cfg.apple && cfg.apple.privateKeyPath) || '',
      token: (cfg.apple && cfg.apple.token) || '',
    },
  };
  fs.writeFileSync(CONFIG_PATH, JSON.stringify(toSave, null, 2) + '\n', {
    encoding: 'utf8',
    mode: 0o600,
  });
  try {
    fs.chmodSync(CONFIG_PATH, 0o600);
  } catch {
    // Ignore on platforms that don't support chmod
  }
  return toSave;
}

function maskSecret(secret) {
  if (!secret) return '(not set)';
  const trimmed = String(secret).trim();
  if (trimmed.length <= 8) return '****';
  return `${trimmed.slice(0, 4)}…${trimmed.slice(-4)}`;
}

module.exports = {
  CONFIG_DIR,
  CONFIG_PATH,
  DEFAULT_CONFIG,
  configExists,
  loadRawConfig,
  loadUserConfig,
  saveUserConfig,
  maskSecret,
};
