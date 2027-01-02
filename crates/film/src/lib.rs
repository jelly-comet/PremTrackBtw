//! Turns a match into a one-minute vertical film: the player's best round and
//! their most costly mistake, shown in 3D and talked through by a coach's
//! voice. Made on this computer, without the game.
//!
//! The parts, in the order they run:
//! [`take`] reads a round tick by tick, [`pick`] chooses the two moments,
//! [`script`] writes what is said (each sentence with the [`claim`]s it makes),
//! [`voice`] speaks it, [`edit`] fits the round's time to the words, [`camera`]
//! films it, [`render`] draws the pictures, [`overlay`] the text on them,
//! [`sound`] mixes voice, shots and music, and [`encode`] writes the WebM.

pub mod camera;
pub mod claim;
pub mod edit;
pub mod encode;
pub mod make;
pub mod overlay;
pub mod pick;
pub mod plan;
pub mod render;
pub mod script;
pub mod sound;
pub mod take;
pub mod timely;
pub mod voice;
pub mod words;
pub mod world;
