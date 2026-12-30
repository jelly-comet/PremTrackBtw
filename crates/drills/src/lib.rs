//! The trainer's drills, without the engine that draws them: what there is to
//! aim at, how the mouse turns the view, where bullets go, and how a run went.
//!
//! Angles and lengths are the game's: the view turns by the player's own
//! sensitivity, distances are in game units, and a run is measured with the
//! code that reads the same numbers from a match ([`cs2_analysis::hand`]).

pub mod finder;
mod outcome;
pub mod peek;
mod runner;
mod session;
mod setup;
mod view;

pub use cs2_throws::away;
pub use outcome::{Number, Outcome, text, trimmed};
pub use session::{EYE, Figure, HEAD_RADIUS, Kind, Mark, SPRAYS, Session, TARGET};
pub use setup::{Drill, GUNS, Graphics, Playlist, Setup, Volume};
pub use view::{Point, View};
