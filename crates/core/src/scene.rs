use crate::dock::DockCommand;
use crate::media::{Artwork, MediaCommand};
use crate::preferences::Preference;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub const fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }

    pub fn contains(self, point: Point) -> bool {
        point.x >= self.left
            && point.x < self.left + self.width
            && point.y >= self.top
            && point.y < self.top + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

impl Color {
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 255,
        }
    }

    pub const fn white(alpha: u8) -> Self {
        Self {
            red: 255,
            green: 255,
            blue: 255,
            alpha,
        }
    }

    pub const fn black(alpha: u8) -> Self {
        Self {
            red: 0,
            green: 0,
            blue: 0,
            alpha,
        }
    }

    #[must_use]
    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self { alpha, ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Semibold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Font {
    #[default]
    Interface,
    Icons,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
    pub color: Color,
    pub font: Font,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Text {
        origin: Point,
        text: String,
        style: TextStyle,
        max_width: Option<f32>,
    },
    Ring {
        center: Point,
        radius: f32,
        stroke: f32,
        fraction: f32,
        color: Color,
        track: Color,
        dashed_track: bool,
    },
    Circle {
        center: Point,
        radius: f32,
        fill: Color,
    },
    CircleOutline {
        center: Point,
        radius: f32,
        stroke: f32,
        color: Color,
    },
    Line {
        from: Point,
        to: Point,
        stroke: f32,
        color: Color,
    },
    Box {
        area: Area,
        radius: f32,
        fill: Color,
    },
    Polygon {
        points: Vec<Point>,
        fill: Color,
    },
    Image {
        area: Area,
        radius: f32,
        artwork: Artwork,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    OpenUrl(String),
    Toggle(Preference),
    RecordHotkey,
    OpenSettings,
    Quit,
    Media(MediaCommand),
    Dock(DockCommand),
}

#[derive(Debug, Clone, PartialEq)]
pub struct HitArea {
    pub area: Area,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub size: Size,
    pub shapes: Vec<Shape>,
    pub hits: Vec<HitArea>,
}

impl Scene {
    pub const fn new(size: Size) -> Self {
        Self {
            size,
            shapes: Vec::new(),
            hits: Vec::new(),
        }
    }

    pub fn hit(&self, point: Point) -> Option<&HitArea> {
        self.hits.iter().find(|hit| hit.area.contains(point))
    }
}

pub trait TextMetrics {
    fn measure(&self, text: &str, style: TextStyle) -> Size;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_contains_its_top_left_but_not_its_far_edges() {
        let area = Area::new(10.0, 20.0, 30.0, 40.0);
        assert!(area.contains(Point { x: 10.0, y: 20.0 }));
        assert!(area.contains(Point { x: 39.9, y: 59.9 }));
        assert!(!area.contains(Point { x: 40.0, y: 30.0 }));
        assert!(!area.contains(Point { x: 20.0, y: 60.0 }));
    }

    #[test]
    fn hit_finds_the_first_area_under_the_point() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        scene.hits.push(HitArea {
            area: Area::new(0.0, 0.0, 50.0, 50.0),
            action: Action::OpenUrl("https://example.com/a".to_owned()),
        });
        scene.hits.push(HitArea {
            area: Area::new(0.0, 0.0, 100.0, 100.0),
            action: Action::OpenUrl("https://example.com/b".to_owned()),
        });
        let hit = scene.hit(Point { x: 10.0, y: 10.0 }).map(|hit| &hit.action);
        assert_eq!(
            hit,
            Some(&Action::OpenUrl("https://example.com/a".to_owned()))
        );
        assert_eq!(scene.hit(Point { x: 150.0, y: 10.0 }), None);
    }

    #[test]
    fn with_alpha_keeps_the_color() {
        assert_eq!(
            Color::rgb(1, 2, 3).with_alpha(4),
            Color {
                red: 1,
                green: 2,
                blue: 3,
                alpha: 4
            }
        );
    }
}
