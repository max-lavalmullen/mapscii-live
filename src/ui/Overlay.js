'use strict';
const stringWidth = require('string-width');
const utils = require('../utils');

const RESET = '\x1B[0m';
const BOLD = '\x1B[1m';
const DIM = '\x1B[2m';

function moveTo(row, col) {
  return `\x1B[${Math.max(1, Math.floor(row))};${Math.max(1, Math.floor(col))}H`;
}

function padRight(str, width) {
  const w = stringWidth(str);
  if (w >= width) return str;
  return str + ' '.repeat(width - w);
}

function truncateText(str, maxWidth) {
  if (!str) return '';
  if (stringWidth(str) <= maxWidth) return str;
  let out = '';
  let w = 0;
  for (const ch of Array.from(str)) {
    const cw = stringWidth(ch);
    if (w + cw + 1 > maxWidth) break;
    out += ch;
    w += cw;
  }
  return out + '…';
}

const MODE_META = {
  driving: { icon: 'Drive', label: 'Driving' },
  walking: { icon: 'Walk', label: 'Walking' },
  transit: { icon: 'Transit', label: 'Transit' },
  cycling: { icon: 'Bike', label: 'Cycling' },
};

/**
 * Renders interactive terminal UI overlays directly on top of the MapSCII canvas:
 *  - Top-right clickable Provider Dropdown pill + open menu
 *  - Top-left Distance / Route banner (Google Maps style)
 *  - Floating Search modal (`/`)
 *  - Floating Distance & Directions modal (`d`)
 *  - Help cheatsheet modal (`?`)
 */
class Overlay {
  constructor() {
    this.hitTargets = [];
  }

  /**
   * Render all active HUD overlays and record clickable hit-test regions.
   * Coordinates in term-mouse are 1-based (x = col, y = row).
   */
  render(state) {
    this.hitTargets = [];
    const { cols, rows } = state;
    if (!cols || !rows || cols < 20 || rows < 8) return '';

    let out = '';
    out += this._renderProviderPill(state);
    if (state.dropdownOpen) {
      out += this._renderProviderDropdown(state);
    }
    if (state.route && !state.modal) {
      out += this._renderRouteBanner(state);
    }
    if (state.modal) {
      if (state.modal.type === 'search') {
        out += this._renderSearchModal(state);
      } else if (state.modal.type === 'directions') {
        out += this._renderDirectionsModal(state);
      } else if (state.modal.type === 'help') {
        out += this._renderHelpModal(state);
      }
    }
    out += RESET;
    return out;
  }

  /**
   * Check if a 1-based terminal click (x=col, y=row) hits an interactive UI target.
   */
  hitTest(x, y) {
    // Check in reverse order so open dropdown/modal items win over background elements
    for (let i = this.hitTargets.length - 1; i >= 0; i--) {
      const t = this.hitTargets[i];
      if (y >= t.top && y <= t.bottom && x >= t.left && x <= t.right) {
        return t;
      }
    }
    return null;
  }

  _renderProviderPill(state) {
    const { cols, activeProvider, liveStatus, dropdownOpen } = state;
    const status = activeProvider.getStatus();
    const dot = status.ready ? '\x1B[38;5;46m●\x1B[38;5;255m' : '\x1B[38;5;214m○\x1B[38;5;255m';
    const arrow = dropdownOpen ? '▴' : '▾';
    const liveTag =
      liveStatus === 'loading'
        ? ' …'
        : activeProvider.id !== 'osm' && status.ready
          ? ' LIVE'
          : '';
    const plainText = ` ● ${activeProvider.shortBadge}${liveTag} ${arrow} `;
    const pillWidth = stringWidth(plainText);
    const startCol = Math.max(1, cols - pillWidth);

    const bg = dropdownOpen ? '\x1B[48;5;25m' : '\x1B[48;5;236m';
    const fg = '\x1B[38;5;255m';
    const styled = `${bg}${fg}${BOLD} ${dot} ${activeProvider.shortBadge}\x1B[38;5;81m${liveTag}${fg} ${arrow} ${RESET}`;

    this.hitTargets.push({
      action: 'toggle-dropdown',
      left: startCol,
      right: startCol + pillWidth - 1,
      top: 1,
      bottom: 1,
    });

    return moveTo(1, startCol) + styled;
  }

  _renderProviderDropdown(state) {
    const { cols, providers, dropdownIndex } = state;
    const menuWidth = Math.min(38, Math.max(28, cols - 2));
    const innerWidth = menuWidth - 2;
    const startCol = Math.max(1, cols - menuWidth);
    let row = 2;
    let out = '';

    const borderBg = '\x1B[48;5;235m';
    const borderFg = '\x1B[38;5;245m';

    out +=
      moveTo(row++, startCol) +
      `${borderBg}${borderFg}┌${'─'.repeat(innerWidth)}┐${RESET}`;

    // Provider rows
    providers.forEach((p, idx) => {
      const selected = idx === dropdownIndex;
      const rowBg = selected ? '\x1B[48;5;25m' : '\x1B[48;5;235m';
      const rowFg = selected ? '\x1B[38;5;255m' : '\x1B[38;5;252m';
      const radio = p.active ? '●' : '○';
      const radioColor = p.active ? '\x1B[38;5;46m' : '\x1B[38;5;244m';
      const badge = p.status.ready
        ? p.id === 'apple' && p.status.mode.includes('macOS')
          ? 'MapKit'
          : 'Live'
        : 'Key?';
      const badgeColor = p.status.ready ? '\x1B[38;5;81m' : '\x1B[38;5;214m';

      const leftPart = ` ${radio} ${p.name}`;
      const rightPart = `[${badge}] `;
      const gap = Math.max(1, innerWidth - stringWidth(leftPart) - stringWidth(rightPart));

      out +=
        moveTo(row, startCol) +
        `${borderBg}${borderFg}│${rowBg}${radioColor} ${radio} ${rowFg}${selected ? BOLD : ''}${p.name}${RESET}${rowBg}${' '.repeat(gap)}${badgeColor}${rightPart}${borderBg}${borderFg}│${RESET}`;

      this.hitTargets.push({
        action: 'select-provider',
        providerId: p.id,
        left: startCol,
        right: startCol + menuWidth - 1,
        top: row,
        bottom: row,
      });
      row++;
    });

    // Divider
    out +=
      moveTo(row++, startCol) +
      `${borderBg}${borderFg}├${'─'.repeat(innerWidth)}┤${RESET}`;

    // Configure Keys action row
    const keysSelected = dropdownIndex === providers.length;
    const keysBg = keysSelected ? '\x1B[48;5;25m' : '\x1B[48;5;235m';
    const keysFg = keysSelected ? '\x1B[38;5;255m' : '\x1B[38;5;250m';
    const leftKeys = ' ⚙ Configure API Keys';
    const rightKeys = '[K] ';
    const keysGap = Math.max(1, innerWidth - stringWidth(leftKeys) - stringWidth(rightKeys));

    out +=
      moveTo(row, startCol) +
      `${borderBg}${borderFg}│${keysBg}${keysFg}${leftKeys}${' '.repeat(keysGap)}${DIM}${rightKeys}${RESET}${borderBg}${borderFg}│${RESET}`;

    this.hitTargets.push({
      action: 'open-setup',
      left: startCol,
      right: startCol + menuWidth - 1,
      top: row,
      bottom: row,
    });
    row++;

    out +=
      moveTo(row, startCol) +
      `${borderBg}${borderFg}└${'─'.repeat(innerWidth)}┘${RESET}`;

    return out;
  }

  _renderRouteBanner(state) {
    const { cols, route, units } = state;
    // Leave space on the right for the provider pill
    const maxWidth = Math.max(24, cols - 28);
    const modeInfo = MODE_META[route.mode] || MODE_META.driving;
    const distStr = utils.formatDistance(route.distanceMeters, units);
    const durStr = route.durationSeconds ? ` • ${utils.formatDuration(route.durationSeconds)}` : '';
    const straightStr =
      !route.isStraightLineFallback && route.straightLineMeters != null
        ? ` | Direct ${utils.formatDistance(route.straightLineMeters, units)}`
        : ' (direct)';

    const orig = truncateText(route.originName || 'Origin', 16);
    const dest = truncateText(route.destinationName || 'Destination', 16);

    const content = ` A ${orig} → B ${dest} | ${modeInfo.icon}: ${distStr}${durStr}${straightStr} | [m] mode [x] clear `;
    const clipped = truncateText(content, maxWidth);

    return (
      moveTo(1, 1) +
      `\x1B[48;5;24m\x1B[38;5;255m${BOLD}${clipped}${RESET}`
    );
  }

  _renderSearchModal(state) {
    const { cols, rows, modal, activeProvider } = state;
    const boxWidth = Math.min(68, cols - 4);
    const innerWidth = boxWidth - 2;
    const startCol = Math.max(1, Math.floor((cols - boxWidth) / 2) + 1);

    const results = modal.results || [];
    const totalLines = 4 + (results.length > 0 ? results.length + 1 : modal.message ? 1 : 0);
    const startRow = Math.max(2, rows - totalLines - 2);

    const bg = '\x1B[48;5;235m';
    const border = '\x1B[38;5;81m';
    let r = startRow;
    let out = '';

    const title = ` Search (${activeProvider.name}) `;
    const topLine = '─' + title + '─'.repeat(Math.max(0, innerWidth - stringWidth(title) - 1));
    out += moveTo(r++, startCol) + `${bg}${border}┌${topLine}┐${RESET}`;

    const promptPrefix = ' ⌕ ';
    const inputMax = innerWidth - 5;
    const shownQuery =
      modal.query.length > inputMax
        ? modal.query.slice(modal.query.length - inputMax)
        : modal.query;
    const inputLine = padRight(`${promptPrefix}${shownQuery}█`, innerWidth);
    out +=
      moveTo(r++, startCol) +
      `${bg}${border}│\x1B[38;5;255m${BOLD}${inputLine}${RESET}${bg}${border}│${RESET}`;

    if (modal.message) {
      const msg = padRight(` ${truncateText(modal.message, innerWidth - 2)}`, innerWidth);
      out +=
        moveTo(r++, startCol) +
        `${bg}${border}│\x1B[38;5;222m${msg}${border}│${RESET}`;
    } else if (results.length > 0) {
      out +=
        moveTo(r++, startCol) +
        `${bg}${border}├${'─'.repeat(innerWidth)}┤${RESET}`;
      results.forEach((item, idx) => {
        const isSel = idx === modal.selectedIndex;
        const rowBg = isSel ? '\x1B[48;5;25m' : bg;
        const rowFg = isSel ? '\x1B[38;5;255m' : '\x1B[38;5;250m';
        const label = item.address
          ? `${idx + 1}. ${item.name} — ${item.address}`
          : `${idx + 1}. ${item.name}`;
        const text = padRight(` ${truncateText(label, innerWidth - 2)}`, innerWidth);
        out +=
          moveTo(r, startCol) +
          `${bg}${border}│${rowBg}${rowFg}${isSel ? BOLD : ''}${text}${RESET}${bg}${border}│${RESET}`;

        this.hitTargets.push({
          action: 'pick-search-result',
          index: idx,
          left: startCol,
          right: startCol + boxWidth - 1,
          top: r,
          bottom: r,
        });
        r++;
      });
    }

    const hint = padRight(
      ` ${truncateText('Enter: Search / Jump  •  ↑↓: Pick  •  Esc: Close', innerWidth - 2)}`,
      innerWidth
    );
    out +=
      moveTo(r++, startCol) +
      `${bg}${border}│\x1B[38;5;244m${hint}${border}│${RESET}`;
    out +=
      moveTo(r, startCol) +
      `${bg}${border}└${'─'.repeat(innerWidth)}┘${RESET}`;

    return out;
  }

  _renderDirectionsModal(state) {
    const { cols, rows, modal, activeProvider } = state;
    const boxWidth = Math.min(72, cols - 4);
    const innerWidth = boxWidth - 2;
    const startCol = Math.max(1, Math.floor((cols - boxWidth) / 2) + 1);
    const startRow = Math.max(2, rows - 9);

    const bg = '\x1B[48;5;235m';
    const border = '\x1B[38;5;39m';
    let r = startRow;
    let out = '';

    const title = ` Distance & Directions (${activeProvider.name}) `;
    const topLine = '─' + title + '─'.repeat(Math.max(0, innerWidth - stringWidth(title) - 1));
    out += moveTo(r++, startCol) + `${bg}${border}┌${topLine}┐${RESET}`;

    // Field 0: Origin
    const originActive = modal.field === 0;
    const originDisplay = modal.originText
      ? modal.originText + (originActive ? '█' : '')
      : originActive
        ? '█ (Enter for current center)'
        : '(Current map center)';
    const originRow = padRight(
      ` From [A]: ${truncateText(originDisplay, innerWidth - 12)}`,
      innerWidth
    );
    out +=
      moveTo(r++, startCol) +
      `${bg}${border}│${originActive ? '\x1B[48;5;24m\x1B[38;5;255m' + BOLD : '\x1B[38;5;250m'}${originRow}${RESET}${bg}${border}│${RESET}`;

    // Field 1: Destination
    const destActive = modal.field === 1;
    const destDisplay = modal.destText
      ? modal.destText + (destActive ? '█' : '')
      : destActive
        ? '█ (e.g. JFK Airport, Eiffel Tower)'
        : '(Destination)';
    const destRow = padRight(
      ` To   [B]: ${truncateText(destDisplay, innerWidth - 12)}`,
      innerWidth
    );
    out +=
      moveTo(r++, startCol) +
      `${bg}${border}│${destActive ? '\x1B[48;5;24m\x1B[38;5;255m' + BOLD : '\x1B[38;5;250m'}${destRow}${RESET}${bg}${border}│${RESET}`;

    // Travel mode row
    const modes = ['driving', 'walking', 'transit', 'cycling'];
    const modePills = modes
      .map((m) => {
        const label = MODE_META[m].label;
        return m === modal.mode ? `[● ${label}]` : `  ${label} `;
      })
      .join(' ');
    const modeRow = padRight(` Mode: ${truncateText(modePills, innerWidth - 8)}`, innerWidth);
    out +=
      moveTo(r++, startCol) +
      `${bg}${border}│\x1B[38;5;81m${modeRow}${border}│${RESET}`;

    if (modal.message) {
      const msg = padRight(` ${truncateText(modal.message, innerWidth - 2)}`, innerWidth);
      out +=
        moveTo(r++, startCol) +
        `${bg}${border}│\x1B[38;5;222m${msg}${border}│${RESET}`;
    }

    const hint = padRight(
      ` ${truncateText('Enter: Next / Route  •  ↑↓: Field  •  Tab: Mode  •  Esc: Close', innerWidth - 2)}`,
      innerWidth
    );
    out +=
      moveTo(r++, startCol) +
      `${bg}${border}│\x1B[38;5;244m${hint}${border}│${RESET}`;
    out +=
      moveTo(r, startCol) +
      `${bg}${border}└${'─'.repeat(innerWidth)}┘${RESET}`;

    return out;
  }

  _renderHelpModal(state) {
    const { cols, rows } = state;
    const lines = [
      'Navigation (Classic MapSCII)',
      '  Arrows / h j k l / Drag    Pan the map',
      '  a / z  or  + / - / Scroll  Zoom in / out',
      '  Click                      Center map at cursor',
      '  c                          Toggle Braille / ASCII mode',
      '  t                          Toggle Dark / Bright theme',
      '',
      'MapSCII Live Features',
      '  p / Tab / Click top-right  Provider dropdown (Google / Apple / OSM)',
      '  /                          Search places live & jump',
      '  d                          Distance & route directions (A → B)',
      '  m                          Cycle travel mode (drive/walk/transit/bike)',
      '  u                          Toggle distance units (mi+km / mi / km)',
      '  x                          Clear active route / pin',
      '  K (Shift+K)                Configure your own API keys',
      '  ?                          Toggle this help',
      '  q / Ctrl+C                 Quit',
    ];

    const boxWidth = Math.min(76, cols - 4);
    const innerWidth = boxWidth - 2;
    const startCol = Math.max(1, Math.floor((cols - boxWidth) / 2) + 1);
    const startRow = Math.max(2, Math.floor((rows - (lines.length + 3)) / 2));

    const bg = '\x1B[48;5;235m';
    const border = '\x1B[38;5;81m';
    let r = startRow;
    let out = '';

    const title = ' MapSCII Live — Controls ';
    const topLine = '─' + title + '─'.repeat(Math.max(0, innerWidth - stringWidth(title) - 1));
    out += moveTo(r++, startCol) + `${bg}${border}┌${topLine}┐${RESET}`;

    for (const line of lines) {
      const isHeading = line && !line.startsWith('  ');
      const color = isHeading ? '\x1B[38;5;226m' + BOLD : '\x1B[38;5;252m';
      const padded = padRight(` ${truncateText(line, innerWidth - 2)}`, innerWidth);
      out += moveTo(r++, startCol) + `${bg}${border}│${color}${padded}${RESET}${bg}${border}│${RESET}`;
    }

    const foot = padRight(' Press any key or Esc to close', innerWidth);
    out += moveTo(r++, startCol) + `${bg}${border}│\x1B[38;5;244m${foot}${border}│${RESET}`;
    out += moveTo(r, startCol) + `${bg}${border}└${'─'.repeat(innerWidth)}┘${RESET}`;
    return out;
  }
}

module.exports = Overlay;
