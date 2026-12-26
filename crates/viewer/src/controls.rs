//! What the mouse does in the viewer window. This table is the only place that says so.
use Button::*;
use Drag::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Rotate,
    Pan,
    Zoom,
    /// Looks around; the keys below move.
    Fly,
}

/// Button, with Alt, and what dragging does.
const DRAGS: [(Button, bool, Drag); 6] = [(Left, false, Rotate), (Left, true, Pan), (Middle, false, Pan), (Middle, true, Pan), (Right, false, Fly), (Right, true, Zoom)];

/// Keys while flying: to the right, up and ahead.
pub const FLY: [(u8, [f32; 3]); 6] = [(b'D', [1., 0., 0.]), (b'A', [-1., 0., 0.]), (b'E', [0., 1., 0.]), (b'Q', [0., -1., 0.]), (b'W', [0., 0., 1.]), (b'S', [0., 0., -1.])];

/// A view from one side cannot be turned: there it is moved.
pub fn drag(b: Button, alt: bool, flat: bool) -> Drag {
    match DRAGS.iter().find(|d| (d.0, d.1) == (b, alt)).map_or(Pan, |d| d.2) {
        Rotate | Fly if flat => Pan,
        d => d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons() {
        assert_eq!([drag(Left, false, false), drag(Left, true, false), drag(Middle, false, false), drag(Middle, true, false), drag(Right, true, false), drag(Right, false, false)], [Rotate, Pan, Pan, Pan, Zoom, Fly]);
        assert_eq!([drag(Left, false, true), drag(Right, false, true), drag(Right, true, true)], [Pan, Pan, Zoom]);
    }
}
