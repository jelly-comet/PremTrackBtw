//! Stand-in.
/// Two channels of sound, from -1 to 1.
#[derive(Debug, Clone, Default)]
pub struct Stereo {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}
