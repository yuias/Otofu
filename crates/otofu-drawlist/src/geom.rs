//! Geometry primitives shared by the layout engine and the render backends.

/// A point in staff spaces.
///
/// Otofu lays out music in a logical coordinate system whose unit is the
/// distance between two adjacent staff lines. The origin is the top-left corner
/// of the page and `y` grows downwards.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn translate(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }
}

/// An axis-aligned rectangle in staff spaces, `y` growing downwards.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    /// Whether the rectangle holds a point, its edges included.
    pub fn contains(&self, point: Point) -> bool {
        (self.left..=self.right).contains(&point.x) && (self.top..=self.bottom).contains(&point.y)
    }
}

/// Rotates a vector about the origin by `turns` counter-clockwise quarter
/// turns, `y` down as elsewhere in this crate. Only `turns % 4` matters: one
/// turn takes `(1, 0)` to `(0, -1)` — right becomes up.
///
/// Shared by every place that has to reason about a rotated [`crate::Glyph`]:
/// the render backends, which turn the outline itself, and the bounds code,
/// which turns the corners of its box.
pub fn rotate_quarter_turns(x: f32, y: f32, turns: u8) -> (f32, f32) {
    match turns % 4 {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        3 => (-y, x),
        _ => unreachable!("turns % 4 is always below 4"),
    }
}

/// A single segment of an outline or filled shape.
///
/// Points are absolute, in the same coordinate system as the enclosing
/// [`Path`]. Both quadratic and cubic segments are kept because font outlines
/// use quadratic (TrueType) or cubic (CFF) curves depending on the flavour, and
/// converting one to the other would lose precision for no gain.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PathCommand {
    MoveTo(Point),
    LineTo(Point),
    QuadTo {
        control: Point,
        to: Point,
    },
    CubicTo {
        control1: Point,
        control2: Point,
        to: Point,
    },
    Close,
}

/// A sequence of contours.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Path {
    pub commands: Vec<PathCommand>,
}

impl Path {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(PathCommand::MoveTo(Point::new(x, y)));
    }

    pub fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(PathCommand::LineTo(Point::new(x, y)));
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.commands.push(PathCommand::QuadTo {
            control: Point::new(cx, cy),
            to: Point::new(x, y),
        });
    }

    pub fn cubic_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.commands.push(PathCommand::CubicTo {
            control1: Point::new(c1x, c1y),
            control2: Point::new(c2x, c2y),
            to: Point::new(x, y),
        });
    }

    pub fn close(&mut self) {
        self.commands.push(PathCommand::Close);
    }

    /// Returns a copy with every point mapped through `f`.
    pub fn map_points(&self, mut f: impl FnMut(Point) -> Point) -> Path {
        let commands = self
            .commands
            .iter()
            .map(|command| match *command {
                PathCommand::MoveTo(p) => PathCommand::MoveTo(f(p)),
                PathCommand::LineTo(p) => PathCommand::LineTo(f(p)),
                PathCommand::QuadTo { control, to } => PathCommand::QuadTo {
                    control: f(control),
                    to: f(to),
                },
                PathCommand::CubicTo {
                    control1,
                    control2,
                    to,
                } => PathCommand::CubicTo {
                    control1: f(control1),
                    control2: f(control2),
                    to: f(to),
                },
                PathCommand::Close => PathCommand::Close,
            })
            .collect();
        Path { commands }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn_stands_a_rightward_vector_upright() {
        // Right becomes up: a visually counter-clockwise turn, `y` down.
        assert_eq!(rotate_quarter_turns(1.0, 0.0, 1), (0.0, -1.0));
    }

    #[test]
    fn four_quarter_turns_are_the_same_as_none() {
        assert_eq!(
            rotate_quarter_turns(3.0, -2.0, 0),
            rotate_quarter_turns(3.0, -2.0, 4)
        );
    }

    #[test]
    fn two_quarter_turns_reverse_the_vector() {
        assert_eq!(rotate_quarter_turns(3.0, -2.0, 2), (-3.0, 2.0));
    }
}
