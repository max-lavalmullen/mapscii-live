/*
  MapSCII Live — 2D spatial index for non-overlapping labels
  Based on MapSCII by Michael Strassburger <codepoet@cpan.org>
*/
'use strict';
const RBush = require('rbush');
const stringWidth = require('string-width');

class LabelBuffer {
  constructor() {
    this.tree = new RBush();
    this.margin = 5;
  }

  clear() {
    this.tree.clear();
  }

  project(x, y) {
    return [Math.floor(x / 2), Math.floor(y / 4)];
  }

  writeIfPossible(text, x, y, feature, margin) {
    const m = margin != null ? margin : this.margin;
    const point = this.project(x, y);

    if (this._hasSpace(text, point[0], point[1])) {
      const data = this._calculateArea(text, point[0], point[1], m);
      data.feature = feature;
      this.tree.insert(data);
      return true;
    }
    return false;
  }

  featuresAt(x, y) {
    return this.tree.search({ minX: x, maxX: x, minY: y, maxY: y });
  }

  _hasSpace(text, x, y) {
    return !this.tree.collides(this._calculateArea(text, x, y, 0));
  }

  _calculateArea(text, x, y, margin = 0) {
    return {
      minX: x - margin,
      minY: y - margin / 2,
      maxX: x + margin + stringWidth(text),
      maxY: y + margin / 2,
    };
  }
}

module.exports = LabelBuffer;
