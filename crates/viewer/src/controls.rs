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
    /// Turns the light around the model.
    Turn,
}

/// Counts when the button goes down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum With {
    #[default]
    Nothing,
    Alt,
    Shift,
}

/// What dragging does. With a key that is not named for a button, it is the same as without.
const DRAGS: [(Button, With, Drag); 6] = [(Left, With::Nothing, Rotate), (Left, With::Alt, Pan), (Middle, With::Nothing, Pan), (Right, With::Nothing, Fly), (Right, With::Alt, Zoom), (Right, With::Shift, Turn)];

/// Keys while flying: to the right, up and ahead.
pub const FLY: [(u8, [f32; 3]); 6] = [(b'D', [1., 0., 0.]), (b'A', [-1., 0., 0.]), (b'E', [0., 1., 0.]), (b'Q', [0., -1., 0.]), (b'W', [0., 0., 1.]), (b'S', [0., 0., -1.])];

/// A view from one side cannot be turned: there it is moved.
pub fn drag(b: Button, with: With, flat: bool) -> Drag {
    let find = |w| DRAGS.iter().find(|d| (d.0, d.1) == (b, w)).map(|d| d.2);
    match find(with).or_else(|| find(With::Nothing)).unwrap_or(Pan) {
        Rotate | Fly if flat => Pan,
        d => d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons() {
        use With::*;
        assert_eq!([Nothing, Alt, Shift].map(|w| [Left, Middle, Right].map(|b| drag(b, w, false))), [[Rotate, Pan, Fly], [Pan, Pan, Zoom], [Rotate, Pan, Turn]]);
        assert_eq!([Nothing, Alt, Shift].map(|w| [Left, Middle, Right].map(|b| drag(b, w, true))), [[Pan, Pan, Pan], [Pan, Pan, Zoom], [Pan, Pan, Turn]]);
    }
}
