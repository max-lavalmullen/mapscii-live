use crate::braille::BrailleBuffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub buffer: BrailleBuffer,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        let buffer = BrailleBuffer::new(width, height);
        Self {
            width: buffer.width,
            height: buffer.height,
            buffer,
        }
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }

    pub fn set_background(&mut self, color: u8) {
        self.buffer.set_global_background(color);
    }

    pub fn frame(&self, use_braille: bool, delimiter: &str) -> String {
        self.buffer.frame(use_braille, delimiter)
    }

    pub fn text(&mut self, text: &str, x: i32, y: i32, color: u8, center: bool) {
        self.buffer.write_text(text, x, y, color, center, None);
    }

    pub fn polyline(&mut self, points: &[Point], color: u8, width: f64) {
        for win in points.windows(2) {
            self.draw_line(win[0].x, win[0].y, win[1].x, win[1].y, width, color);
        }
    }

    pub fn polygon(&mut self, rings: &[Vec<Point>], color: u8) -> bool {
        let mut vertices: Vec<f64> = Vec::new();
        let mut holes: Vec<usize> = Vec::new();

        for ring in rings {
            if !vertices.is_empty() {
                if ring.len() < 3 {
                    continue;
                }
                holes.push(vertices.len() / 2);
            } else if ring.len() < 3 {
                return false;
            }
            for pt in ring {
                vertices.push(pt.x as f64);
                vertices.push(pt.y as f64);
            }
        }

        let triangles = match earcutr::earcut(&vertices, &holes, 2) {
            Ok(t) => t,
            Err(_) => return false,
        };

        for tri in triangles.chunks_exact(3) {
            let pa = Point {
                x: vertices[tri[0] * 2] as i32,
                y: vertices[tri[0] * 2 + 1] as i32,
            };
            let pb = Point {
                x: vertices[tri[1] * 2] as i32,
                y: vertices[tri[1] * 2 + 1] as i32,
            };
            let pc = Point {
                x: vertices[tri[2] * 2] as i32,
                y: vertices[tri[2] * 2 + 1] as i32,
            };
            self.filled_triangle(pa, pb, pc, color);
        }
        true
    }

    fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, width: f64, color: u8) {
        let w_eff = (width - 1.0).max(0.0);
        if w_eff <= 0.01 {
            bresenham_cb(x0, y0, x1, y1, |x, y| {
                self.buffer.set_pixel(x, y, color);
            });
            return;
        }

        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = (y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx - dy;
        let ed = if dx + dy == 0 {
            1.0
        } else {
            ((dx as f64).hypot(dy as f64)).max(1.0)
        };
        let half_w = (w_eff + 1.0) / 2.0;

        let max_steps = (dx + dy).max(1) * 4 + 16;
        for _ in 0..max_steps {
            self.buffer.set_pixel(x0, y0, color);
            let mut e2 = err;
            let mut x2 = x0;
            if 2 * e2 >= -dx {
                e2 += dy;
                let mut y2 = y0;
                while (e2 as f64) < ed * half_w && (y1 != y2 || dx > dy) {
                    y2 += sy;
                    self.buffer.set_pixel(x0, y2, color);
                    e2 += dx;
                }
                if x0 == x1 {
                    break;
                }
                e2 = err;
                err -= dy;
                x0 += sx;
            }
            if 2 * e2 <= dy {
                e2 = dx - e2;
                while (e2 as f64) < ed * half_w && (x1 != x2 || dx < dy) {
                    x2 += sx;
                    self.buffer.set_pixel(x2, y0, color);
                    e2 += dy;
                }
                if y0 == y1 {
                    break;
                }
                err += dx;
                y0 += sy;
            }
        }
    }

    fn filled_triangle(&mut self, a: Point, b: Point, c: Point, color: u8) {
        // Fast scanline triangle fill clipped to canvas height
        let mut pts = [a, b, c];
        pts.sort_by_key(|p| p.y);
        let (p0, p1, p2) = (pts[0], pts[1], pts[2]);

        let min_y = p0.y.max(0);
        let max_y = p2.y.min(self.height as i32 - 1);
        if min_y > max_y {
            return;
        }

        let max_x_bound = self.width as i32 - 1;
        let total_h = (p2.y - p0.y) as f64;
        if total_h <= 0.0 {
            let left = p0.x.min(p1.x).min(p2.x).max(0);
            let right = p0.x.max(p1.x).max(p2.x).min(max_x_bound);
            for x in left..=right {
                self.buffer.set_pixel(x, p0.y, color);
            }
            return;
        }

        let seg1_h = (p1.y - p0.y) as f64;
        let seg2_h = (p2.y - p1.y) as f64;

        for y in min_y..=max_y {
            let alpha = (y - p0.y) as f64 / total_h;
            let ax = p0.x as f64 + (p2.x - p0.x) as f64 * alpha;

            let bx = if y < p1.y || seg2_h <= 0.0 {
                if seg1_h > 0.0 {
                    let beta = (y - p0.y) as f64 / seg1_h;
                    p0.x as f64 + (p1.x - p0.x) as f64 * beta
                } else {
                    p1.x as f64
                }
            } else {
                let beta = (y - p1.y) as f64 / seg2_h;
                p1.x as f64 + (p2.x - p1.x) as f64 * beta
            };

            let left = (ax.min(bx).floor() as i32).max(0);
            let right = (ax.max(bx).ceil() as i32).min(max_x_bound);
            for x in left..=right {
                self.buffer.set_pixel(x, y, color);
            }
        }
    }
}

fn bresenham_cb<F: FnMut(i32, i32)>(mut x0: i32, mut y0: i32, x1: i32, y1: i32, mut cb: F) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        cb(x0, y0);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            if x0 == x1 {
                break;
            }
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            if y0 == y1 {
                break;
            }
            err += dx;
            y0 += sy;
        }
    }
}
