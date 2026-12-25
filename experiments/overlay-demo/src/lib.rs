//! JustMute floating-badge renderer prototype.
//!
//! * [`render`] is the copy-ready rendering core (native Direct2D + DirectWrite + WIC).
//! * [`preview`] contains PNG encoding / compositing helpers used only by the demo CLI.

pub mod preview;
pub mod render;
pub mod window_demo;

pub use render::{
    BadgeRenderer, BadgeState, LevelVisualization, OverlayTheme, RenderError, RenderResult,
};
