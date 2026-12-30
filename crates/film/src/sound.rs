//! Stand-in.
/// Two channels of sound, from -1 to 1.
#[derive(Debug, Clone, Default)]
pub struct Stereo {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

pub fn mix(plan: &crate::plan::Plan, _: &[crate::take::Take], _: &[crate::plan::Camera], speeches: &[crate::plan::Mono]) -> Stereo {
    let said: Vec<_> = plan.lines.iter().map(|l| l.start).zip(speeches.iter().cloned()).collect();
    crate::rough::mix(plan, &said)
}
