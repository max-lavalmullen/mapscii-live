/*
  MapSCII Live — Canvas painting abstraction for BrailleBuffer
  Based on MapSCII by Michael Strassburger <codepoet@cpan.org>
*/
'use strict';
const bresenham = require('bresenham');
const earcut = require('earcut');
const BrailleBuffer = require('./BrailleBuffer');

class Canvas {
  constructor(width, height) {
    this.width = width;
    this.height = height;
    this.buffer = new BrailleBuffer(width, height);
  }

  frame() {
    return this.buffer.frame();
  }

  clear() {
    this.buffer.clear();
  }

  text(text, x, y, color, center = false, bgColor = null) {
    this.buffer.writeText(text, x, y, color, center, bgColor);
  }

  line(from, to, color, width = 1) {
    this._line(from.x, from.y, to.x, to.y, width, color);
  }

  polyline(points, color, width = 1) {
    for (let i = 1; i < points.length; i++) {
      this._line(
        points[i - 1].x,
        points[i - 1].y,
        points[i].x,
        points[i].y,
        width,
        color
      );
    }
  }

  setBackground(color) {
    this.buffer.setGlobalBackground(color);
  }

  background(x, y, color) {
    this.buffer.setBackground(x, y, color);
  }

  polygon(rings, color) {
    const vertices = [];
    const holes = [];
    for (const ring of rings) {
      if (vertices.length) {
        if (ring.length < 3) continue;
        holes.push(vertices.length / 2);
      } else if (ring.length < 3) {
        return false;
      }
      for (const point of ring) {
        vertices.push(point.x);
        vertices.push(point.y);
      }
    }

    let triangles;
    try {
      triangles = earcut(vertices, holes);
    } catch {
      return false;
    }

    for (let i = 0; i < triangles.length; i += 3) {
      const pa = this._polygonExtract(vertices, triangles[i]);
      const pb = this._polygonExtract(vertices, triangles[i + 1]);
      const pc = this._polygonExtract(vertices, triangles[i + 2]);
      this._filledTriangle(pa, pb, pc, color);
    }
    return true;
  }

  _polygonExtract(vertices, pointId) {
    return [vertices[pointId * 2], vertices[pointId * 2 + 1]];
  }

  _line(x0, y0, x1, y1, width, color) {
    x0 = Math.round(x0);
    y0 = Math.round(y0);
    x1 = Math.round(x1);
    y1 = Math.round(y1);

    let w = Math.max(0, width - 1);
    if (!w) {
      return bresenham(x0, y0, x1, y1, (x, y) => {
        this.buffer.setPixel(x, y, color);
      });
    }

    const dx = Math.abs(x1 - x0);
    const sx = x0 < x1 ? 1 : -1;
    const dy = Math.abs(y1 - y0);
    const sy = y0 < y1 ? 1 : -1;

    let err = dx - dy;
    const ed = dx + dy === 0 ? 1 : Math.sqrt(dx * dx + dy * dy);
    w = (w + 1) / 2;

    let guard = 0;
    const maxSteps = Math.max(dx + dy, 1) * 4 + 16;
    while (guard++ < maxSteps) {
      this.buffer.setPixel(x0, y0, color);
      let e2 = err;
      let x2 = x0;
      if (2 * e2 >= -dx) {
        e2 += dy;
        let y2 = y0;
        while (e2 < ed * w && (y1 !== y2 || dx > dy)) {
          this.buffer.setPixel(x0, (y2 += sy), color);
          e2 += dx;
        }
        if (x0 === x1) break;
        e2 = err;
        err -= dy;
        x0 += sx;
      }
      if (2 * e2 <= dy) {
        e2 = dx - e2;
        while (e2 < ed * w && (x1 !== x2 || dx < dy)) {
          this.buffer.setPixel((x2 += sx), y0, color);
          e2 += dy;
        }
        if (y0 === y1) break;
        err += dx;
        y0 += sy;
      }
    }
  }

  _bresenham(pointA, pointB) {
    return bresenham(
      Math.round(pointA[0]),
      Math.round(pointA[1]),
      Math.round(pointB[0]),
      Math.round(pointB[1])
    );
  }

  _filledTriangle(pointA, pointB, pointC, color) {
    const a = this._bresenham(pointB, pointC);
    const b = this._bresenham(pointA, pointC);
    const c = this._bresenham(pointA, pointB);

    const points = a
      .concat(b)
      .concat(c)
      .filter((point) => 0 <= point.y && point.y < this.height)
      .sort((p1, p2) => (p1.y === p2.y ? p1.x - p2.x : p1.y - p2.y));

    for (let i = 0; i < points.length; i++) {
      const point = points[i];
      const next = points[i + 1];

      if (next && point.y === next.y) {
        const left = Math.max(0, point.x);
        const right = Math.min(this.width - 1, next.x);
        for (let x = left; x <= right; x++) {
          this.buffer.setPixel(x, point.y, color);
        }
      } else {
        this.buffer.setPixel(point.x, point.y, color);
      }
      if (!next) break;
    }
  }
}

module.exports = Canvas;
