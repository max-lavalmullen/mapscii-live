use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy)]
struct Box2D {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl Box2D {
    fn intersects(&self, other: &Box2D) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }
}

/// Fast 2D bounding-box index preventing overlapping map labels.
pub struct LabelBuffer {
    boxes: Vec<Box2D>,
    default_margin: f64,
}

impl LabelBuffer {
    pub fn new() -> Self {
        Self {
            boxes: Vec::with_capacity(256),
            default_margin: 5.0,
        }
    }

    pub fn clear(&mut self) {
        self.boxes.clear();
    }

    pub fn write_if_possible(&mut self, text: &str, x: i32, y: i32, margin: Option<f64>) -> bool {
        let m = margin.unwrap_or(self.default_margin);
        let px = (x as f64 / 2.0).floor();
        let py = (y as f64 / 4.0).floor();
        let w = text.width() as f64;

        let test_box = Box2D {
            min_x: px,
            min_y: py,
            max_x: px + w,
            max_y: py,
        };

        if self.boxes.iter().any(|b| b.intersects(&test_box)) {
            return false;
        }

        self.boxes.push(Box2D {
            min_x: px - m,
            min_y: py - m / 2.0,
            max_x: px + m + w,
            max_y: py + m / 2.0,
        });
        true
    }
}
