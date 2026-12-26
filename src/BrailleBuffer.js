/*
  MapSCII Live — Pixel to Braille & ASCII character mapper
  Based on MapSCII by Michael Strassburger <codepoet@cpan.org>
*/
'use strict';
const stringWidth = require('string-width');
const config = require('./config');
const utils = require('./utils');

const asciiMap = {
  '▀': [1 + 2 + 16 + 32],
  '▄': [4 + 8 + 64 + 128],
  '■': [2 + 4 + 32 + 64],
  '▌': [1 + 2 + 4 + 8],
  '▐': [16 + 32 + 64 + 128],
  '█': [255],
};
const termReset = '\x1B[39;49m';

class BrailleBuffer {
  constructor(width, height) {
    this.brailleMap = [
      [0x1, 0x8],
      [0x2, 0x10],
      [0x4, 0x20],
      [0x40, 0x80],
    ];

    this.width = width;
    this.height = height;
    this.globalBackground = null;

    const size = Math.max(1, Math.floor((width * height) / 8));
    this.pixelBuffer = Buffer.alloc(size);
    this.charBuffer = [];
    this.foregroundBuffer = Buffer.alloc(size);
    this.backgroundBuffer = Buffer.alloc(size);

    this.asciiToBraille = [];
    this._mapBraille();
    this.clear();
  }

  clear() {
    this.pixelBuffer.fill(0);
    this.charBuffer = [];
    this.foregroundBuffer.fill(0);
    this.backgroundBuffer.fill(0);
  }

  setGlobalBackground(background) {
    this.globalBackground = background;
  }

  setBackground(x, y, color) {
    if (0 <= x && x < this.width && 0 <= y && y < this.height) {
      const idx = this._project(x, y);
      this.backgroundBuffer[idx] = color;
    }
  }

  setPixel(x, y, color) {
    this._locate(x, y, (idx, mask) => {
      this.pixelBuffer[idx] |= mask;
      this.foregroundBuffer[idx] = color;
    });
  }

  unsetPixel(x, y) {
    this._locate(x, y, (idx, mask) => {
      this.pixelBuffer[idx] &= ~mask;
    });
  }

  _project(x, y) {
    return (x >> 1) + (this.width >> 1) * (y >> 2);
  }

  _locate(x, y, cb) {
    if (!(0 <= x && x < this.width && 0 <= y && y < this.height)) {
      return;
    }
    const idx = this._project(x, y);
    const mask = this.brailleMap[y & 3][x & 1];
    return cb(idx, mask);
  }

  _mapBraille() {
    this.asciiToBraille = [' '];
    const masks = [];
    for (const char in asciiMap) {
      const bits = asciiMap[char];
      if (!Array.isArray(bits)) continue;
      for (const mask of bits) {
        masks.push({ mask, char });
      }
    }

    for (let i = 1; i <= 255; i++) {
      const braille = (i & 7) + ((i & 56) << 1) + ((i & 64) >> 3) + (i & 128);
      this.asciiToBraille[i] = masks.reduce((best, mask) => {
        const covered = utils.population(mask.mask & braille);
        if (!best || best.covered < covered) {
          return { char: mask.char, covered };
        }
        return best;
      }, undefined).char;
    }
  }

  _termColor(foreground, background) {
    const bg = background || this.globalBackground;
    if (foreground && bg) {
      return `\x1B[38;5;${foreground};48;5;${bg}m`;
    } else if (foreground) {
      return `\x1B[49;38;5;${foreground}m`;
    } else if (bg) {
      return `\x1B[39;48;5;${bg}m`;
    }
    return termReset;
  }

  frame() {
    const output = [];
    let currentColor = null;
    const cols = this.width >> 1;
    const rows = this.height >> 2;

    for (let y = 0; y < rows; y++) {
      let skip = 0;

      for (let x = 0; x < cols; x++) {
        const idx = y * cols + x;

        if (idx && !x) {
          output.push(config.delimeter);
        }

        const colorCode = this._termColor(
          this.foregroundBuffer[idx],
          this.backgroundBuffer[idx]
        );
        if (currentColor !== colorCode) {
          output.push((currentColor = colorCode));
        }

        const char = this.charBuffer[idx];
        if (char) {
          const w = Math.max(1, stringWidth(char));
          skip += w - 1;
          if (skip + x < cols) {
            output.push(char);
          }
        } else if (!skip) {
          if (config.useBraille) {
            output.push(String.fromCharCode(0x2800 + this.pixelBuffer[idx]));
          } else {
            output.push(this.asciiToBraille[this.pixelBuffer[idx]]);
          }
        } else {
          skip--;
        }
      }
    }

    output.push(termReset + config.delimeter);
    return output.join('');
  }

  setChar(char, x, y, color, bgColor = null) {
    if (0 <= x && x < this.width && 0 <= y && y < this.height) {
      const idx = this._project(x, y);
      this.charBuffer[idx] = char;
      if (color != null) this.foregroundBuffer[idx] = color;
      if (bgColor != null) this.backgroundBuffer[idx] = bgColor;
    }
  }

  writeText(text, x, y, color, center = true, bgColor = null) {
    let startX = Math.floor(x);
    const startY = Math.floor(y);
    if (center) {
      startX -= Math.floor(text.length / 2) + 1;
    }
    const chars = Array.from(text);
    for (let i = 0; i < chars.length; i++) {
      this.setChar(chars[i], startX + i * 2, startY, color, bgColor);
    }
  }
}

module.exports = BrailleBuffer;
