//! A small signed distance rasterizer. Cursors are described as shapes on a 32 unit grid and
//! rendered at exactly the size a display needs, so no scaled bitmaps have to be shipped.

/// Pixels in BGRA order with straight alpha, top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, pixels: vec![0; (width * height * 4) as usize] }
    }

    pub fn alpha(&self, x: u32, y: u32) -> u8 {
        self.pixels[((y * self.width + x) * 4 + 3) as usize]
    }

    /// The same pixels with color multiplied by alpha, as blending on the GPU expects.
    pub fn premultiplied(&self) -> Vec<u8> {
        let mut out = self.pixels.clone();
        for p in out.chunks_exact_mut(4) {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
        out
    }

    /// Encodes the image for documentation and tools.
    pub fn to_png(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        for row in self.pixels.chunks_exact(self.width as usize * 4) {
            raw.push(0);
            row.chunks_exact(4).for_each(|p| raw.extend([p[2], p[1], p[0], p[3]]));
        }
        let mut header = [self.width.to_be_bytes(), self.height.to_be_bytes()].concat();
        header.extend([8, 6, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        for (id, data) in [
            (b"IHDR", header),
            (b"IDAT", miniz_oxide::deflate::compress_to_vec_zlib(&raw, 9)),
            (b"IEND", Vec::new()),
        ] {
            out.extend((data.len() as u32).to_be_bytes());
            let body = [id.as_slice(), &data].concat();
            out.extend(&body);
            out.extend(crc32(&body).to_be_bytes());
        }
        out
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, &b| {
        (0..8).fold(crc ^ b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 })
    })
}

/// An image with the pixel that marks the pointer position.
#[derive(Clone, Debug, PartialEq)]
pub struct CursorImage {
    pub image: Image,
    pub hotspot: (u32, u32),
}

pub type Point = (f32, f32);
pub type Color = [f32; 4];

/// The side length of the design grid.
pub const GRID: f32 = 32.0;

#[derive(Clone, Debug)]
pub enum Shape {
    /// Filled polygon grown by a radius, which also rounds its corners.
    Polygon(Vec<Point>, f32),
    /// Stroked polyline with round caps. The second value is half of the stroke width.
    Line(Vec<Point>, f32),
    Circle(Point, f32),
    /// Center, radius, half stroke width, start and sweep in radians.
    Arc(Point, f32, f32, f32, f32),
}

impl Shape {
    /// Signed distance from the edge, negative inside.
    fn distance(&self, p: Point) -> f32 {
        match self {
            Shape::Polygon(points, radius) => polygon_distance(points, p) - radius,
            Shape::Line(points, half) => {
                points.windows(2).map(|s| segment_distance(p, s[0], s[1])).fold(f32::MAX, f32::min) - half
            }
            Shape::Circle(c, r) => (p.0 - c.0).hypot(p.1 - c.1) - r,
            Shape::Arc(c, radius, half, start, sweep) => {
                let (dx, dy) = (p.0 - c.0, p.1 - c.1);
                let angle = (dy.atan2(dx) - start).rem_euclid(std::f32::consts::TAU);
                if angle <= *sweep {
                    (dx.hypot(dy) - radius).abs() - half
                } else {
                    let end = |a: f32| (dx - radius * a.cos()).hypot(dy - radius * a.sin());
                    end(*start).min(end(start + sweep)) - half
                }
            }
        }
    }
}

fn segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let (abx, aby, apx, apy) = (b.0 - a.0, b.1 - a.1, p.0 - a.0, p.1 - a.1);
    let len = abx * abx + aby * aby;
    let t = if len > 0.0 { ((apx * abx + apy * aby) / len).clamp(0.0, 1.0) } else { 0.0 };
    (apx - abx * t).hypot(apy - aby * t)
}

fn polygon_distance(points: &[Point], p: Point) -> f32 {
    let mut distance = f32::MAX;
    let mut inside = false;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        distance = distance.min(segment_distance(p, a, b));
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    if inside {
        -distance
    } else {
        distance
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Paint {
    Solid(Color),
    /// Vertical gradient between two grid rows.
    Vertical {
        top: Color,
        bottom: Color,
        from: f32,
        to: f32,
    },
}

impl Paint {
    fn at(&self, y: f32) -> Color {
        match *self {
            Paint::Solid(c) => c,
            Paint::Vertical { top, bottom, from, to } => {
                let t = ((y - from) / (to - from)).clamp(0.0, 1.0);
                std::array::from_fn(|i| top[i] + (bottom[i] - top[i]) * t)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub shapes: Vec<Shape>,
    pub paint: Paint,
    /// Whether the shared outline and shadow surround this layer.
    pub outlined: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Outline {
    pub paint: Paint,
    pub width: f32,
    /// Keeps the outline from showing through a translucent fill.
    pub hollow: bool,
}

/// The soft edge around the outline.
#[derive(Clone, Copy, Debug)]
pub enum Shadow {
    None,
    /// Black, slightly below the shape, with the given strength.
    Drop(f32),
    /// A colored light on all sides.
    Halo(Color),
}

/// Renders layers back to front on top of one outline and one soft shadow for all of them. `block`
/// is the edge length of the visible pixels. More than one gives the look of old computers, for
/// which even a single one has no smooth edges.
pub fn render(layers: &[Layer], outline: Outline, shadow: Shadow, size: u32, block: Option<u32>) -> Image {
    let mut image = Image::new(size, size);
    let unit = GRID / size as f32;
    let coverage = |d: f32| match block {
        // A little more than the shape, otherwise thin lines fall between the middles of two pixels.
        Some(block) => (d <= 0.2 * block as f32 * unit) as u32 as f32,
        None => (0.5 - d / unit).clamp(0.0, 1.0),
    };
    let block = block.unwrap_or(1).max(1);
    let middle = |pixel: u32| ((pixel / block * block) as f32 + block as f32 / 2.0) * unit;
    let union = |p: Point| {
        let shapes = layers.iter().filter(|l| l.outlined).flat_map(|l| &l.shapes);
        shapes.map(|s| s.distance(p)).fold(f32::MAX, f32::min)
    };
    for (i, pixel) in image.pixels.chunks_exact_mut(4).enumerate() {
        let p = (middle(i as u32 % size), middle(i as u32 / size));
        let mut out = [0.0f32; 4]; // premultiplied
        match shadow {
            Shadow::None => {}
            Shadow::Drop(strength) => {
                let d = union((p.0 - 0.5, p.1 - 1.0)) - outline.width;
                let soft = (1.0 - (d + 0.8) / 2.6).clamp(0.0, 1.0);
                out[3] = soft * soft * strength;
            }
            Shadow::Halo(color) => {
                let soft = (1.0 - (union(p) - outline.width) / 3.4).clamp(0.0, 1.0);
                over(&mut out, color, soft * soft);
            }
        }
        let d = union(p);
        let inside = if outline.hollow { coverage(d) } else { 0.0 };
        out.iter_mut().for_each(|v| *v *= 1.0 - inside);
        over(&mut out, outline.paint.at(p.1), coverage(d - outline.width) - inside);
        for layer in layers {
            let d = layer.shapes.iter().map(|s| s.distance(p)).fold(f32::MAX, f32::min);
            over(&mut out, layer.paint.at(p.1), coverage(d));
        }
        if out[3] > 0.0 {
            for c in 0..3 {
                pixel[2 - c] = (out[c] / out[3] * 255.0 + 0.5) as u8;
            }
            pixel[3] = (out[3] * 255.0 + 0.5) as u8;
        }
    }
    image
}

fn over(dst: &mut Color, src: Color, coverage: f32) {
    let a = src[3] * coverage;
    for c in 0..3 {
        dst[c] = src[c] * a + dst[c] * (1.0 - a);
    }
    dst[3] = a + dst[3] * (1.0 - a);
}
