//! The panel's picture and state as the page's frames: the model itself is
//! kodedot-board's ([`kodedot_board::panel`]).

pub use kodedot_board::panel::Shown;

use crate::proto;

/// The frame a [`Shown`] goes to the page as.
pub fn frame(s: &Shown) -> (u8, Vec<u8>) {
    match s {
        Shown::Rect(p) => (proto::FB_RECT, p.clone()),
        Shown::Panel(p) => (proto::PANEL, p.to_vec()),
    }
}

