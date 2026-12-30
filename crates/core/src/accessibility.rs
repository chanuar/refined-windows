use crate::scene::{Action, Area, Font, Scene, Shape};

const AVERAGE_GLYPH_WIDTH: f32 = 0.55;
const LINE_HEIGHT: f32 = 1.35;

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub area: Area,
    pub text: String,
    pub checked: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Button,
    Link,
    Switch {
        on: bool,
    },
    Slider {
        percent: u8,
    },
    Text,
    /// A field to write in. What it shows is in `Element::value`.
    Field {
        is_password: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub role: Role,
    pub area: Area,
    pub action: Option<Action>,
    pub hit: Option<usize>,
    pub tile: Option<String>,
    pub value: Option<String>,
}

impl Element {
    /// What a dock icon does changes with its windows, but it is still the same icon.
    pub fn is_same_control(&self, other: &Self) -> bool {
        self.tile == other.tile && (self.tile.is_some() || self.action == other.action)
    }
}

pub fn elements(scene: &Scene) -> Vec<Element> {
    let texts = texts_of(scene);
    let mut elements: Vec<Element> = scene
        .hits
        .iter()
        .enumerate()
        .map(|(index, hit)| {
            let label = scene.labels.iter().find(|label| label.area == hit.area);
            Element {
                name: label.map_or_else(
                    || joined_texts_in(hit.area, &texts),
                    |label| label.text.clone(),
                ),
                role: role_of(scene, &hit.action, label),
                area: hit.area,
                action: Some(hit.action.clone()),
                hit: Some(index),
                tile: scene
                    .tiles
                    .iter()
                    .find(|tile| tile.area == hit.area)
                    .map(|tile| tile.id.clone()),
                value: scene.typed.clone().filter(|_| hit.action.is_field()),
            }
        })
        .collect();
    elements.extend(
        texts
            .into_iter()
            .filter(|(area, _)| !scene.hits.iter().any(|hit| is_inside(*area, hit.area)))
            .map(|(area, text)| Element {
                name: text.to_owned(),
                role: Role::Text,
                area,
                action: None,
                hit: None,
                tile: None,
                value: None,
            }),
    );
    elements.sort_by(|first, second| in_reading_order(first.area, second.area));
    elements
}

fn role_of(scene: &Scene, action: &Action, label: Option<&Label>) -> Role {
    if let Action::Slide(level) = action
        && let Some(slider) = scene.slider(level)
    {
        return Role::Slider {
            percent: slider.percent,
        };
    }
    match (action, label.and_then(|label| label.checked)) {
        (_, Some(on)) => Role::Switch { on },
        (Action::OpenUrl(_), None) => Role::Link,
        (action, None) if action.is_field() => Role::Field {
            is_password: scene.hides_text,
        },
        _ => Role::Button,
    }
}

fn texts_of(scene: &Scene) -> Vec<(Area, &str)> {
    let mut texts = texts_among(&scene.shapes);
    texts.sort_by(|(first, _), (second, _)| in_reading_order(*first, *second));
    texts
}

fn texts_among(shapes: &[Shape]) -> Vec<(Area, &str)> {
    shapes
        .iter()
        .flat_map(|shape| match shape {
            Shape::Text {
                origin,
                text,
                style,
                max_width,
            } if style.font != Font::Icons && !text.trim().is_empty() => {
                let characters = u16::try_from(text.chars().count()).unwrap_or(u16::MAX);
                let width = f32::from(characters) * style.size * AVERAGE_GLYPH_WIDTH;
                let area = Area::new(
                    origin.x,
                    origin.y,
                    max_width.map_or(width, |most| width.min(most)),
                    style.size * LINE_HEIGHT,
                );
                vec![(area, text.as_str())]
            }
            Shape::Reacting { still, .. } => texts_among(still),
            Shape::Clipped { area, shapes } => texts_among(shapes)
                .into_iter()
                .filter(|(text, _)| is_inside(*text, *area))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn joined_texts_in(area: Area, texts: &[(Area, &str)]) -> String {
    texts
        .iter()
        .filter(|(text, _)| is_inside(*text, area))
        .map(|(_, text)| *text)
        .collect::<Vec<_>>()
        .join(", ")
}

fn is_inside(text: Area, area: Area) -> bool {
    area.contains(crate::scene::Point {
        x: text.left,
        y: text.top + text.height / 2.0,
    })
}

fn in_reading_order(first: Area, second: Area) -> std::cmp::Ordering {
    first
        .top
        .total_cmp(&second.top)
        .then(first.left.total_cmp(&second.left))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::Shortcut;
    use crate::scene::{Color, HitArea, Point, Size, TextStyle, Weight};

    fn text(content: &str, x: f32, y: f32, font: Font) -> Shape {
        Shape::Text {
            origin: Point { x, y },
            text: content.to_owned(),
            style: TextStyle {
                size: 10.0,
                weight: Weight::Regular,
                color: Color::white(255),
                font,
            },
            max_width: None,
        }
    }

    fn scene(shapes: Vec<Shape>, hits: Vec<HitArea>) -> Scene {
        let mut scene = Scene::new(Size {
            width: 200.0,
            height: 200.0,
        });
        scene.shapes = shapes;
        scene.hits = hits;
        scene
    }

    fn row(top: f32, action: Action) -> HitArea {
        HitArea {
            area: Area::new(0.0, top, 200.0, 30.0),
            action,
        }
    }

    #[test]
    fn text_scrolled_out_of_its_list_is_not_read() {
        let list = Shape::Clipped {
            area: Area::new(0.0, 50.0, 200.0, 40.0),
            shapes: vec![
                text("above", 0.0, 20.0, Font::Interface),
                text("inside", 0.0, 60.0, Font::Interface),
                text("below", 0.0, 120.0, Font::Interface),
            ],
        };
        assert_eq!(
            summary(&scene(vec![list], Vec::new())),
            vec![("inside".to_owned(), Role::Text)]
        );
    }

    fn summary(scene: &Scene) -> Vec<(String, Role)> {
        elements(scene)
            .into_iter()
            .map(|element| (element.name, element.role))
            .collect()
    }

    #[test]
    fn a_row_is_named_by_the_texts_on_it_and_the_rest_is_plain_text() {
        let scene = scene(
            vec![
                text("22:13", 150.0, 35.0, Font::Interface),
                text("Mensaje nuevo", 10.0, 34.0, Font::Interface),
                text("Avisos", 10.0, 5.0, Font::Interface),
                text("\u{E70E}", 80.0, 35.0, Font::Icons),
            ],
            vec![row(30.0, Action::ShowNotifications)],
        );
        assert_eq!(
            summary(&scene),
            [
                ("Avisos".to_owned(), Role::Text),
                ("Mensaje nuevo, 22:13".to_owned(), Role::Button),
            ]
        );
    }

    #[test]
    fn a_label_names_the_area_and_tells_whether_it_is_on() {
        let mut scene = scene(
            vec![text("Avisar", 10.0, 5.0, Font::Interface)],
            vec![
                row(0.0, Action::RecordHotkey(Shortcut::FirstPanel)),
                row(40.0, Action::Quit),
            ],
        );
        scene.labels.push(Label {
            area: Area::new(0.0, 0.0, 200.0, 30.0),
            text: "Avisar siempre".to_owned(),
            checked: Some(true),
        });
        scene.labels.push(Label {
            area: Area::new(0.0, 40.0, 200.0, 30.0),
            text: "Salir".to_owned(),
            checked: None,
        });
        assert_eq!(
            summary(&scene),
            [
                ("Avisar siempre".to_owned(), Role::Switch { on: true }),
                ("Salir".to_owned(), Role::Button),
            ]
        );
    }

    #[test]
    fn a_dock_icon_stays_the_same_control_when_its_action_changes() {
        let icon = |tile: Option<&str>, action| Element {
            value: None,
            name: String::new(),
            role: Role::Button,
            area: Area::new(0.0, 0.0, 44.0, 36.0),
            action: Some(action),
            hit: Some(0),
            tile: tile.map(str::to_owned),
        };
        let editor = icon(Some("editor"), Action::ShowTray);
        assert!(editor.is_same_control(&icon(Some("editor"), Action::Quit)));
        assert!(!editor.is_same_control(&icon(Some("browser"), Action::ShowTray)));
        assert!(!icon(None, Action::ShowTray).is_same_control(&icon(None, Action::Quit)));
    }

    #[test]
    fn a_page_opens_from_a_link() {
        let scene = scene(
            vec![text("Repositorio", 10.0, 5.0, Font::Interface)],
            vec![row(0.0, Action::OpenUrl("https://example.com".to_owned()))],
        );
        assert_eq!(summary(&scene), [("Repositorio".to_owned(), Role::Link)]);
    }
}
