//! What a player did well in a round, and what their death could have been
//! avoided by: what the match film and the explanation of a round are told
//! from. [`take`] reads a round tick by tick, [`world`] knows the map's walls,
//! [`pick`] judges, and [`advice`] and [`words`] put it into words.

pub mod advice;
pub mod pick;
pub mod take;
pub mod words;
pub mod world;

/// Game units in a metre.
pub const UNITS_PER_METRE: f32 = 52.5;
