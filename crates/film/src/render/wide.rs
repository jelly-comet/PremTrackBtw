//! Eight numbers at a time.
//!
//! Plain arrays and loops: the compiler turns them into the processor's wide
//! instructions, and every processor gets the same picture to the last bit.

use std::ops::{Add, BitAnd, BitOr, Div, Mul, Neg, Not, Sub};

pub const LANES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(align(32))]
pub struct Wide(pub [f32; LANES]);

/// Eight yes or no answers: all bits set for yes.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(align(32))]
pub struct Mask(pub [u32; LANES]);

macro_rules! each {
    ($i:ident, $e:expr) => {{
        let mut out = [Default::default(); LANES];
        let mut $i = 0;
        while $i < LANES {
            out[$i] = $e;
            $i += 1;
        }
        out
    }};
}

macro_rules! operator {
    ($name:ident, $call:ident, $op:tt) => {
        impl $name for Wide {
            type Output = Wide;
            #[inline(always)]
            fn $call(self, o: Wide) -> Wide {
                Wide(each!(i, self.0[i] $op o.0[i]))
            }
        }
        impl $name<f32> for Wide {
            type Output = Wide;
            #[inline(always)]
            fn $call(self, o: f32) -> Wide {
                Wide(each!(i, self.0[i] $op o))
            }
        }
    };
}
operator!(Add, add, +);
operator!(Sub, sub, -);
operator!(Mul, mul, *);
operator!(Div, div, /);

impl Neg for Wide {
    type Output = Wide;
    #[inline(always)]
    fn neg(self) -> Wide {
        Wide(each!(i, -self.0[i]))
    }
}

macro_rules! compare {
    ($call:ident, $op:tt) => {
        #[inline(always)]
        pub fn $call(self, o: Wide) -> Mask {
            Mask(each!(i, if self.0[i] $op o.0[i] { u32::MAX } else { 0 }))
        }
    };
}

impl Wide {
    #[inline(always)]
    pub fn of(v: f32) -> Wide {
        Wide([v; LANES])
    }
    #[inline(always)]
    pub fn from(f: impl Fn(usize) -> f32) -> Wide {
        Wide(each!(i, f(i)))
    }
    compare!(over, >);
    compare!(at_least, >=);
    #[inline(always)]
    pub fn min(self, o: Wide) -> Wide {
        Wide(each!(i, if self.0[i] < o.0[i] { self.0[i] } else { o.0[i] }))
    }
    #[inline(always)]
    pub fn max(self, o: Wide) -> Wide {
        Wide(each!(i, if self.0[i] > o.0[i] { self.0[i] } else { o.0[i] }))
    }
    #[inline(always)]
    pub fn between(self, low: f32, high: f32) -> Wide {
        self.max(Wide::of(low)).min(Wide::of(high))
    }
    #[inline(always)]
    pub fn abs(self) -> Wide {
        Wide(each!(i, f32::from_bits(self.0[i].to_bits() & 0x7fff_ffff)))
    }
    #[inline(always)]
    pub fn sqrt(self) -> Wide {
        Wide(each!(i, self.0[i].sqrt()))
    }
    /// Rounded down; for numbers that fit an `i32`.
    #[inline(always)]
    pub fn floor(self) -> Wide {
        Wide(each!(i, {
            // SAFETY: callers keep to coordinates, far inside an i32.
            let t = unsafe { self.0[i].to_int_unchecked::<i32>() } as f32;
            if t > self.0[i] { t - 1.0 } else { t }
        }))
    }
    /// As whole numbers; for numbers that fit an `i32`.
    #[inline(always)]
    pub fn whole(self) -> [i32; LANES] {
        // SAFETY: as in `floor`.
        each!(i, unsafe { self.0[i].to_int_unchecked::<i32>() })
    }
    /// From 0 at `low` to 1 at `high`, soft at both ends.
    #[inline(always)]
    pub fn smooth(self, low: f32, high: f32) -> Wide {
        let t = ((self - low) * (1.0 / (high - low))).between(0.0, 1.0);
        t * t * (Wide::of(3.0) - t * 2.0)
    }
    /// `self` where this is 0, `o` where it is 1.
    #[inline(always)]
    pub fn mix(self, o: Wide, t: Wide) -> Wide {
        self + (o - self) * t
    }
}

impl Mask {
    #[inline(always)]
    pub fn from(f: impl Fn(usize) -> bool) -> Mask {
        Mask(each!(i, if f(i) { u32::MAX } else { 0 }))
    }
    #[inline(always)]
    pub fn any(self) -> bool {
        let mut any = 0;
        for m in self.0 {
            any |= m;
        }
        any != 0
    }
    #[inline(always)]
    pub fn pick(self, yes: Wide, no: Wide) -> Wide {
        Wide(each!(i, f32::from_bits((self.0[i] & yes.0[i].to_bits()) | (!self.0[i] & no.0[i].to_bits()))))
    }
    #[inline(always)]
    pub fn pick_id(self, yes: u32, no: [u32; LANES]) -> [u32; LANES] {
        each!(i, (self.0[i] & yes) | (!self.0[i] & no[i]))
    }
}
impl BitAnd for Mask {
    type Output = Mask;
    #[inline(always)]
    fn bitand(self, o: Mask) -> Mask {
        Mask(each!(i, self.0[i] & o.0[i]))
    }
}
impl BitOr for Mask {
    type Output = Mask;
    #[inline(always)]
    fn bitor(self, o: Mask) -> Mask {
        Mask(each!(i, self.0[i] | o.0[i]))
    }
}
impl Not for Mask {
    type Output = Mask;
    #[inline(always)]
    fn not(self) -> Mask {
        Mask(each!(i, !self.0[i]))
    }
}

/// Eight whole numbers.
pub type Whole = [u32; LANES];

/// One byte of each number, as a fraction-free float.
#[inline(always)]
pub fn byte(v: &Whole, shift: u32) -> Wide {
    Wide(each!(i, (v[i] >> shift & 255) as i32 as f32))
}
/// The lower or upper 16 bits of each number.
#[inline(always)]
pub fn half(v: &Whole, shift: u32) -> Wide {
    Wide(each!(i, (v[i] >> shift & 0xffff) as i32 as f32))
}
/// Works something out for each of eight.
#[inline(always)]
pub fn whole(f: impl Fn(usize) -> u32) -> Whole {
    each!(i, f(i))
}

/// Three directions of eight points.
#[derive(Clone, Copy)]
pub struct Wide3(pub Wide, pub Wide, pub Wide);

impl Wide3 {
    #[inline(always)]
    pub fn of(v: [f32; 3]) -> Wide3 {
        Wide3(Wide::of(v[0]), Wide::of(v[1]), Wide::of(v[2]))
    }
    #[inline(always)]
    pub fn from(f: impl Fn(usize) -> [f32; 3]) -> Wide3 {
        let v: [[f32; 3]; LANES] = each!(i, f(i));
        Wide3(Wide(each!(i, v[i][0])), Wide(each!(i, v[i][1])), Wide(each!(i, v[i][2])))
    }
    #[inline(always)]
    pub fn add(self, o: Wide3) -> Wide3 {
        Wide3(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
    #[inline(always)]
    pub fn times(self, k: Wide) -> Wide3 {
        Wide3(self.0 * k, self.1 * k, self.2 * k)
    }
    #[inline(always)]
    pub fn by(self, o: Wide3) -> Wide3 {
        Wide3(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
    #[inline(always)]
    pub fn dot(self, o: Wide3) -> Wide {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    #[inline(always)]
    pub fn mix(self, o: Wide3, t: Wide) -> Wide3 {
        Wide3(self.0.mix(o.0, t), self.1.mix(o.1, t), self.2.mix(o.2, t))
    }
    #[inline(always)]
    pub fn lane(self, i: usize) -> [f32; 3] {
        [self.0.0[i], self.1.0[i], self.2.0[i]]
    }
}
