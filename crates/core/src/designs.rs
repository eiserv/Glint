//! Built-in cursor designs. All of them share one set of shapes and differ in style.

use crate::config::Rgb;
use crate::raster::{render, Color, CursorImage, Layer, Outline, Paint, Point, Shadow, Shape, GRID};
use crate::role::CursorRole;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Frames of the busy animation and their duration in 1/60 s.
pub const BUSY_FRAMES: usize = 24;
pub const BUSY_JIFFIES: u32 = 2;

#[derive(Clone, Copy, PartialEq)]
enum Arrow {
    Kite,
    Classic,
    Dot,
    /// The kite with a crease, one side catches the light.
    Folded,
}

#[derive(Clone, Copy)]
enum Fill {
    Solid(u32),
    Gradient(u32, u32),
    Accent,
}

/// Themes that group the designs in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collection {
    Essentials,
    Colors,
    Characters,
}

impl Collection {
    pub const ALL: [(Collection, &'static str); 3] =
        [(Self::Essentials, "Essentials"), (Self::Colors, "Colors"), (Self::Characters, "Characters")];
}

pub struct Design {
    pub id: &'static str,
    pub name: &'static str,
    pub collection: Collection,
    arrow: Arrow,
    fill: Fill,
    fill_alpha: f32,
    outline: u32,
    /// The lower end of an outline that changes its color.
    outline_end: Option<u32>,
    outline_width: f32,
    /// Extra corner radius of the arrow.
    round: f32,
    shadow: f32,
    /// A colored light instead of the shadow.
    halo: Option<u32>,
    /// Visible square pixels.
    pixelated: bool,
}

/// Center of a round pointer that shares the image with a badge in the upper right corner.
const BESIDE_BADGE: Point = (11.0, 19.0);

const BASE: Design = Design {
    id: "glint",
    name: "Glint",
    collection: Collection::Essentials,
    arrow: Arrow::Kite,
    fill: Fill::Solid(0x15171C),
    fill_alpha: 1.0,
    outline: 0xFFFFFF,
    outline_end: None,
    outline_width: 1.15,
    round: 0.7,
    shadow: 0.32,
    halo: None,
    pixelated: false,
};

const COLORFUL: Design = Design { collection: Collection::Colors, round: 1.1, ..BASE };
const CHARACTER: Design = Design { collection: Collection::Characters, ..BASE };

pub const DESIGNS: [Design; 16] = [
    BASE,
    Design {
        id: "glint-light",
        name: "Glint Light",
        fill: Fill::Solid(0xFFFFFF),
        outline: 0x1B1D22,
        outline_width: 0.95,
        ..BASE
    },
    Design { id: "accent", name: "Accent", fill: Fill::Accent, ..BASE },
    Design {
        id: "classic",
        name: "Classic",
        arrow: Arrow::Classic,
        fill: Fill::Solid(0xFFFFFF),
        outline: 0x000000,
        outline_width: 0.9,
        round: 0.15,
        shadow: 0.25,
        ..BASE
    },
    Design {
        id: "glass",
        name: "Glass",
        fill: Fill::Solid(0xF4F7FF),
        fill_alpha: 0.45,
        outline: 0x20242C,
        outline_width: 1.0,
        round: 1.1,
        shadow: 0.2,
        ..BASE
    },
    Design { id: "dot", name: "Dot", arrow: Arrow::Dot, outline_width: 1.3, ..BASE },
    Design { id: "aurora", name: "Aurora", fill: Fill::Gradient(0x7C5CFF, 0x18C7D8), ..COLORFUL },
    Design { id: "sunset", name: "Sunset", fill: Fill::Gradient(0xFF9A3D, 0xE8367F), ..COLORFUL },
    Design { id: "mint", name: "Mint", fill: Fill::Gradient(0x5FE3A1, 0x0E8F8A), ..COLORFUL },
    Design { id: "berry", name: "Berry", fill: Fill::Gradient(0xE0407B, 0x5B2A9D), ..COLORFUL },
    Design {
        id: "candy",
        name: "Candy",
        fill: Fill::Gradient(0xFFB3D1, 0xB9A7FF),
        outline: 0x6A4C93,
        outline_width: 0.95,
        round: 1.7,
        shadow: 0.2,
        ..COLORFUL
    },
    Design {
        id: "neon",
        name: "Neon",
        fill: Fill::Solid(0x0D0B1A),
        outline: 0x2DE2FF,
        outline_end: Some(0xFF3DC8),
        outline_width: 1.0,
        halo: Some(0x9A5CFF),
        ..CHARACTER
    },
    Design {
        id: "origami",
        name: "Origami",
        arrow: Arrow::Folded,
        fill: Fill::Gradient(0xF7744F, 0xC93A5B),
        round: 0.25,
        ..CHARACTER
    },
    Design {
        id: "royal",
        name: "Royal",
        arrow: Arrow::Folded,
        fill: Fill::Solid(0x14213D),
        outline: 0xF7D774,
        outline_end: Some(0xC98A1B),
        outline_width: 1.0,
        round: 0.4,
        ..CHARACTER
    },
    Design {
        id: "pixel",
        name: "Pixel",
        arrow: Arrow::Classic,
        fill: Fill::Solid(0xFFFFFF),
        outline: 0x000000,
        outline_width: 1.0,
        round: 0.0,
        shadow: 0.0,
        pixelated: true,
        ..CHARACTER
    },
    Design {
        id: "signal",
        name: "Signal",
        fill: Fill::Solid(0xFFE14A),
        outline: 0x000000,
        outline_width: 1.7,
        round: 1.0,
        shadow: 0.35,
        ..CHARACTER
    },
];

pub fn find(id: &str) -> Option<&'static Design> {
    DESIGNS.iter().find(|d| d.id == id)
}

fn color(rgb: u32) -> Color {
    let c = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
    [c(16), c(8), c(0), 1.0]
}

impl Design {
    pub fn is_animated(&self, role: CursorRole) -> bool {
        matches!(role, CursorRole::Wait | CursorRole::AppStarting)
    }

    fn paint(&self, accent: Rgb) -> Paint {
        let alpha = |mut c: Color| {
            c[3] = self.fill_alpha;
            c
        };
        match self.fill {
            Fill::Solid(rgb) => Paint::Solid(alpha(color(rgb))),
            Fill::Gradient(a, b) => {
                Paint::Vertical { top: alpha(color(a)), bottom: alpha(color(b)), from: 4.0, to: 24.0 }
            }
            Fill::Accent => {
                let [r, g, b] = accent.map(|v| v as f32 / 255.0);
                Paint::Solid(alpha([r, g, b, 1.0]))
            }
        }
    }

    /// Renders one cursor at an exact pixel size. `frame` selects a step of the busy animation.
    pub fn render(&self, role: CursorRole, size: u32, accent: Rgb, frame: usize) -> CursorImage {
        let size = size.clamp(8, 256);
        let paint = self.paint(accent);
        let main = |shapes| Layer { shapes, paint, outlined: true };
        let accent_paint = {
            let [r, g, b] = accent.map(|v| v as f32 / 255.0);
            Paint::Solid([r, g, b, 1.0])
        };
        let turn = frame as f32 / BUSY_FRAMES as f32 * TAU - FRAC_PI_2;
        let c = GRID / 2.0;
        let mut layers = Vec::new();
        let hotspot = match role {
            CursorRole::Arrow => self.pointer(&mut layers, paint, (c, c)),
            CursorRole::Help => {
                let at = self.pointer(&mut layers, paint, BESIDE_BADGE);
                layers.push(main(vec![
                    Shape::Arc((23.0, 8.0), 2.9, 0.95, PI, PI + FRAC_PI_2),
                    Shape::Line(vec![(23.0, 10.9), (23.0, 12.9)], 0.95),
                    Shape::Circle((23.0, 16.4), 1.2),
                ]));
                at
            }
            CursorRole::AppStarting => {
                let at = self.pointer(&mut layers, paint, BESIDE_BADGE);
                let ring = (23.0, 9.0);
                layers.push(main(vec![Shape::Arc(ring, 4.2, 1.05, 0.0, TAU)]));
                layers.push(Layer {
                    shapes: vec![Shape::Arc(ring, 4.2, 1.05, turn, PI * 0.75)],
                    paint: self.spinner(accent_paint),
                    outlined: false,
                });
                at
            }
            CursorRole::Wait => {
                layers.push(main(vec![Shape::Arc((c, c), 8.0, 1.7, 0.0, TAU)]));
                layers.push(Layer {
                    shapes: vec![Shape::Arc((c, c), 8.0, 1.7, turn, PI * 0.75)],
                    paint: self.spinner(accent_paint),
                    outlined: false,
                });
                (c, c)
            }
            CursorRole::Crosshair => {
                let arm = |a: Point, b: Point| Shape::Line(vec![a, b], 0.55);
                layers.push(main(vec![
                    arm((c, 5.5), (c, 13.0)),
                    arm((c, 19.0), (c, 26.5)),
                    arm((5.5, c), (13.0, c)),
                    arm((19.0, c), (26.5, c)),
                    Shape::Circle((c, c), 0.75),
                ]));
                (c, c)
            }
            CursorRole::Text => {
                let half = 0.6;
                layers.push(main(vec![
                    Shape::Line(vec![(c, 8.0), (c, 24.0)], half),
                    Shape::Line(vec![(12.9, 6.6), (14.6, 6.8), (c, 8.0), (17.4, 6.8), (19.1, 6.6)], half),
                    Shape::Line(
                        vec![(12.9, 25.4), (14.6, 25.2), (c, 24.0), (17.4, 25.2), (19.1, 25.4)],
                        half,
                    ),
                ]));
                (c, c)
            }
            CursorRole::Handwriting => {
                layers.push(main(vec![
                    Shape::Polygon(vec![(5.4, 5.4), (7.2, 10.8), (10.8, 7.2)], 0.5),
                    Shape::Polygon(vec![(8.2, 11.6), (11.6, 8.2), (24.0, 20.6), (20.6, 24.0)], 0.7),
                ]));
                (4.8, 4.8)
            }
            CursorRole::Unavailable => {
                let d = 7.4 * std::f32::consts::FRAC_1_SQRT_2;
                layers.push(main(vec![
                    Shape::Arc((c, c), 7.4, 1.35, 0.0, TAU),
                    Shape::Line(vec![(c - d, c - d), (c + d, c + d)], 1.35),
                ]));
                (c, c)
            }
            CursorRole::SizeNs => {
                layers.push(main(double_arrow(FRAC_PI_2)));
                (c, c)
            }
            CursorRole::SizeWe => {
                layers.push(main(double_arrow(0.0)));
                (c, c)
            }
            CursorRole::SizeNwse => {
                layers.push(main(double_arrow(PI / 4.0)));
                (c, c)
            }
            CursorRole::SizeNesw => {
                layers.push(main(double_arrow(-PI / 4.0)));
                (c, c)
            }
            CursorRole::Move => {
                let mut shapes = double_arrow(0.0);
                shapes.extend(double_arrow(FRAC_PI_2));
                layers.push(main(shapes));
                (c, c)
            }
            CursorRole::UpArrow => {
                layers.push(main(vec![
                    Shape::Polygon(vec![(c, 5.2), (10.6, 12.2), (21.4, 12.2)], 0.7),
                    Shape::Line(vec![(c, 12.0), (c, 24.5)], 1.7),
                ]));
                (c, 4.0)
            }
            CursorRole::Link => {
                let finger = |x: f32, top: f32| Shape::Line(vec![(x, top), (x, 19.5)], 1.65);
                layers.push(main(vec![
                    finger(12.6, 6.4),
                    finger(15.9, 12.6),
                    finger(19.1, 13.3),
                    finger(22.2, 14.8),
                    Shape::Line(vec![(8.0, 16.4), (12.0, 21.8)], 1.6),
                    Shape::Polygon(
                        vec![
                            (12.0, 18.0),
                            (22.8, 18.0),
                            (22.8, 21.5),
                            (20.8, 25.6),
                            (14.4, 25.6),
                            (11.6, 21.8),
                        ],
                        1.0,
                    ),
                ]));
                let gap = |x: f32, top: f32| Shape::Line(vec![(x, top), (x, 18.0)], 0.3);
                layers.push(Layer {
                    shapes: vec![gap(14.25, 13.2), gap(17.5, 13.6), gap(20.65, 14.8)],
                    paint: Paint::Solid(color(self.outline)),
                    outlined: false,
                });
                (12.6, 4.8)
            }
            CursorRole::Pin => {
                let at = self.pointer(&mut layers, paint, BESIDE_BADGE);
                layers.push(main(vec![
                    Shape::Circle((23.0, 8.2), 3.4),
                    Shape::Polygon(vec![(20.2, 9.8), (25.8, 9.8), (23.0, 14.6)], 0.3),
                ]));
                layers.push(Layer {
                    shapes: vec![Shape::Circle((23.0, 8.2), 1.2)],
                    paint: Paint::Solid(color(self.outline)),
                    outlined: false,
                });
                at
            }
            CursorRole::Person => {
                let at = self.pointer(&mut layers, paint, BESIDE_BADGE);
                layers.push(main(vec![
                    Shape::Circle((23.0, 6.6), 2.3),
                    Shape::Polygon(vec![(20.4, 14.2), (20.9, 12.2), (25.1, 12.2), (25.6, 14.2)], 1.0),
                ]));
                at
            }
        };
        // Whole pixels of the display, so all squares have the same size.
        let block = self.pixelated.then(|| ((size as f32 / 24.0).round() as u32).max(1));
        let outline = Outline {
            paint: match self.outline_end {
                Some(end) => {
                    Paint::Vertical { top: color(self.outline), bottom: color(end), from: 4.0, to: 24.0 }
                }
                None => Paint::Solid(color(self.outline)),
            },
            // Exactly one visible pixel, a fixed width would leave gaps at some sizes.
            width: block.map_or(self.outline_width, |b| b as f32 * GRID / size as f32),
            hollow: self.fill_alpha < 1.0,
        };
        let shadow = match self.halo {
            Some(rgb) => {
                let [r, g, b, _] = color(rgb);
                Shadow::Halo([r, g, b, 0.6])
            }
            None if self.shadow > 0.0 => Shadow::Drop(self.shadow),
            None => Shadow::None,
        };
        let at = |v: f32| ((v / GRID * size as f32) as u32).min(size - 1);
        CursorImage {
            image: render(&layers, outline, shadow, size, block),
            hotspot: (at(hotspot.0), at(hotspot.1)),
        }
    }

    /// The spinning segment has to differ from the ring it runs on.
    fn spinner(&self, accent: Paint) -> Paint {
        match self.fill {
            Fill::Accent => Paint::Solid(color(self.outline)),
            _ => accent,
        }
    }

    fn pointer(&self, layers: &mut Vec<Layer>, paint: Paint, dot: Point) -> Point {
        let r = self.round;
        let (shape, hotspot) = match self.arrow {
            // The outline surrounds the shape, so the visible tip sits outside of the polygon.
            Arrow::Kite | Arrow::Folded => (
                Shape::Polygon(vec![(5.6, 5.0), (5.6, 20.6), (9.9, 16.6), (17.0, 16.3)], r),
                (5.6 - r, 5.0 - r - 0.3),
            ),
            Arrow::Classic => (
                Shape::Polygon(
                    vec![
                        (5.4, 4.6),
                        (5.4, 20.8),
                        (9.2, 17.2),
                        (11.8, 23.0),
                        (14.0, 22.0),
                        (11.5, 16.4),
                        (16.8, 16.2),
                    ],
                    r,
                ),
                (5.4, 4.6),
            ),
            Arrow::Dot => (Shape::Circle(dot, 3.6), dot),
        };
        layers.push(Layer { shapes: vec![shape], paint, outlined: true });
        if self.arrow == Arrow::Folded {
            layers.push(Layer {
                shapes: vec![Shape::Polygon(vec![(5.6, 5.0), (9.9, 16.6), (17.0, 16.3)], r)],
                paint: Paint::Solid([1.0, 1.0, 1.0, 0.3]),
                outlined: false,
            });
        }
        hotspot
    }
}

fn double_arrow(angle: f32) -> Vec<Shape> {
    let c = GRID / 2.0;
    let rotate =
        |x: f32, y: f32| (c + x * angle.cos() - y * angle.sin(), c + x * angle.sin() + y * angle.cos());
    let head =
        |s: f32| Shape::Polygon(vec![rotate(9.6 * s, 0.0), rotate(5.8 * s, -3.4), rotate(5.8 * s, 3.4)], 0.6);
    vec![head(1.0), head(-1.0), Shape::Line(vec![rotate(-6.0, 0.0), rotate(6.0, 0.0)], 1.05)]
}

/// The application icon: the arrow of the default design with the blur Glint is about.
pub fn app_icon(size: u32, paused: bool) -> crate::raster::Image {
    let arrow = |dx: f32, dy: f32| {
        let p = |x: f32, y: f32| (x + dx, y + dy);
        Shape::Polygon(vec![p(6.0, 5.5), p(6.0, 24.0), p(11.6, 18.9), p(20.4, 18.4)], 1.4)
    };
    let (ghost, top, bottom) = if paused {
        ([0.55, 0.57, 0.60], [0.68, 0.70, 0.73, 1.0], [0.48, 0.50, 0.53, 1.0])
    } else {
        ([0.36, 0.56, 1.0], [0.47, 0.70, 1.0, 1.0], [0.20, 0.40, 0.95, 1.0])
    };
    let mut layers: Vec<_> = [(8.4, 0.16), (6.4, 0.24), (4.4, 0.34), (2.4, 0.5)]
        .map(|(offset, alpha)| Layer {
            shapes: vec![arrow(offset, offset * 0.62)],
            paint: Paint::Solid([ghost[0], ghost[1], ghost[2], alpha]),
            outlined: false,
        })
        .into();
    layers.push(Layer {
        shapes: vec![arrow(0.0, 0.0)],
        paint: Paint::Vertical { top, bottom, from: 5.0, to: 24.0 },
        outlined: false,
    });
    let outline = Outline { paint: Paint::Solid([0.0; 4]), width: 0.0, hollow: false };
    render(&layers, outline, Shadow::None, size, None)
}

/// Encodes a design as a native cursor file for one pixel size.
pub fn to_file(design: &Design, role: CursorRole, size: u32, accent: Rgb) -> Vec<u8> {
    if design.is_animated(role) {
        let frames: Vec<_> = (0..BUSY_FRAMES).map(|f| design.render(role, size, accent, f)).collect();
        crate::curfile::write_ani(&frames, BUSY_JIFFIES)
    } else {
        crate::curfile::write_cur(&[design.render(role, size, accent, 0)], false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotspots_touch_the_visible_shape() {
        for design in &DESIGNS {
            for role in CursorRole::ALL {
                for size in [32, 48, 96] {
                    let cursor = design.render(role, size, [0, 120, 215], 0);
                    let (hx, hy) = cursor.hotspot;
                    // Rings are hollow around their center, everything else must be close to a pixel.
                    if matches!(role, CursorRole::Wait) {
                        continue;
                    }
                    let reach = size / 12;
                    let near = (hy.saturating_sub(reach)..=hy + reach)
                        .flat_map(|y| (hx.saturating_sub(reach)..=hx + reach).map(move |x| (x, y)))
                        .any(|(x, y)| cursor.image.alpha(x, y) > 128);
                    assert!(near, "{} {role:?} at {size}", design.id);
                }
            }
        }
    }

    #[test]
    fn ids_are_unique_and_collections_stay_together() {
        for (i, design) in DESIGNS.iter().enumerate() {
            assert_eq!(DESIGNS.iter().position(|d| d.id == design.id), Some(i), "{}", design.id);
        }
        let order: Vec<_> = DESIGNS.iter().map(|d| d.collection as usize).collect();
        assert!(order.is_sorted(), "{order:?}");
    }

    #[test]
    fn pixels_have_hard_edges_and_one_size() {
        for (size, block) in [(32, 1), (48, 2), (96, 4)] {
            let image = find("pixel").unwrap().render(CursorRole::Arrow, size, [0; 3], 0).image;
            for y in 0..size {
                for x in 0..size {
                    let a = image.alpha(x, y);
                    assert!(a == 0 || a == 255);
                    assert_eq!(a, image.alpha(x / block * block, y / block * block), "{size}: {x}, {y}");
                }
            }
        }
    }

    #[test]
    fn files_are_valid_native_cursors() {
        for role in CursorRole::ALL {
            let info = crate::curfile::inspect(&to_file(&DESIGNS[0], role, 32, [0; 3])).unwrap();
            assert_eq!(info.size, 32);
            assert_eq!(info.frames > 1, DESIGNS[0].is_animated(role));
        }
    }
}
