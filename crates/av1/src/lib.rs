//! AV1 video with SVT-AV1, which is built into the program.
//!
//! SVT-AV1 (BSD-3-Clause-Clear, parts BSD-2-Clause) comes with the patent
//! licence of the Alliance for Open Media, which is free for any use.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Once;

mod c {
    use std::ffi::c_void;

    unsafe extern "C" {
        pub fn cs2_av1_hush();
        pub fn cs2_av1_open(
            encoder: *mut *mut c_void,
            width: u32,
            height: u32,
            fps: u32,
            preset: i32,
            quality: u32,
            key_every: u32,
            parallel: u32,
        ) -> i32;
        pub fn cs2_av1_send(encoder: *mut c_void, y: *const u8, u: *const u8, v: *const u8, width: u32, height: u32, number: i64) -> i32;
        pub fn cs2_av1_receive(
            encoder: *mut c_void,
            all_sent: u8,
            packet: *mut *mut c_void,
            data: *mut *const u8,
            length: *mut u32,
            number: *mut i64,
            key: *mut u8,
        ) -> i32;
        pub fn cs2_av1_release(packet: *mut c_void);
        pub fn cs2_av1_close(encoder: *mut c_void, started: u8);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// Both even.
    pub width: usize,
    pub height: usize,
    pub fps: u32,
    /// From 0, slow and small, to 13.
    pub preset: i32,
    /// From 1, the best, to 63: the same look whatever the picture needs for it.
    pub quality: u32,
    /// Pictures from one that stands on its own to the next. One more than a
    /// multiple of 32 wastes the least.
    pub key_every: u32,
    /// From 1 to 6: threads, and with them memory. 0 goes by the processor.
    pub parallel: u32,
}

/// A failure inside SVT-AV1, by its own number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(i32);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self.0 as u32 {
            0x8000_1000 => write!(f, "there isn't enough memory to encode the film"),
            code => write!(f, "the AV1 encoder failed (0x{code:08x})"),
        }
    }
}

impl std::error::Error for Error {}

fn check(code: i32) -> Result<(), Error> {
    if code == 0 { Ok(()) } else { Err(Error(code)) }
}

/// One picture, encoded.
pub struct Packet {
    /// A temporal unit: the OBUs of one shown picture.
    pub data: Vec<u8>,
    /// Which picture it is, from 0.
    pub number: i64,
    /// It stands on its own.
    pub key: bool,
}

pub struct Encoder {
    encoder: *mut c_void,
    settings: Settings,
    sent: i64,
    closed: bool,
}

// SAFETY: SVT-AV1 has no ties to the thread that made an encoder, and only the
// one that has `&mut Encoder` calls it.
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new(settings: Settings) -> Result<Encoder, Error> {
        static HUSH: Once = Once::new();
        // SAFETY: sets a function that lives as long as the program.
        HUSH.call_once(|| unsafe { c::cs2_av1_hush() });
        let Settings { width, height, fps, preset, quality, key_every, parallel } = settings;
        assert!(width.is_multiple_of(2) && height.is_multiple_of(2), "a video's sides must be even");
        let mut encoder = null_mut();
        // SAFETY: `encoder` is a valid place for the handle.
        let opened = unsafe { c::cs2_av1_open(&mut encoder, width as u32, height as u32, fps, preset, quality, key_every, parallel) };
        if opened != 0 && !encoder.is_null() {
            // SAFETY: the handle was made, and nothing uses it after this.
            unsafe { c::cs2_av1_close(encoder, 0) };
        }
        check(opened)?;
        Ok(Encoder { encoder, settings, sent: 0, closed: false })
    }

    /// Hands over the next picture, in 4:2:0. Waits while the encoder is full.
    pub fn send(&mut self, y: &[u8], u: &[u8], v: &[u8]) -> Result<(), Error> {
        let Settings { width, height, .. } = self.settings;
        assert!(!self.closed, "a picture after the last one");
        assert!(y.len() == width * height && u.len() == y.len() / 4 && v.len() == u.len(), "a picture of another size than the video");
        // SAFETY: the planes are as large as the encoder was told, and it copies them.
        check(unsafe { c::cs2_av1_send(self.encoder, y.as_ptr(), u.as_ptr(), v.as_ptr(), width as u32, height as u32, self.sent) })?;
        self.sent += 1;
        Ok(())
    }

    /// Says that there are no more pictures.
    pub fn close(&mut self) -> Result<(), Error> {
        if !self.closed {
            self.closed = true;
            // SAFETY: no planes stands for the end.
            check(unsafe { c::cs2_av1_send(self.encoder, null(), null(), null(), 0, 0, self.sent) })?;
        }
        Ok(())
    }

    /// The next picture that is done. Before [`Encoder::close`], `None` means
    /// none for now, and after it that there are no more; it waits for them.
    pub fn receive(&mut self) -> Result<Option<Packet>, Error> {
        let (mut packet, mut data, mut length, mut number, mut key) = (null_mut(), null(), 0, 0, 0);
        // SAFETY: every pointer is to a place of the right type.
        let code = unsafe {
            c::cs2_av1_receive(self.encoder, u8::from(self.closed), &mut packet, &mut data, &mut length, &mut number, &mut key)
        };
        if matches!(code, 1 | 2) {
            return Ok(None);
        }
        check(code)?;
        // SAFETY: a packet's data lasts until it is released, right after the copy.
        let data = unsafe {
            let copy = std::slice::from_raw_parts(data, length as usize).to_vec();
            c::cs2_av1_release(packet);
            copy
        };
        Ok(Some(Packet { data, number, key: key == 1 }))
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // It waits for what it was sent, and wants to hear that this is the end.
        let _ = self.close();
        // SAFETY: nothing uses the handle after this.
        unsafe { c::cs2_av1_close(self.encoder, 1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Settings = Settings { width: 320, height: 180, fps: 30, preset: 10, quality: 35, key_every: 33, parallel: 2 };

    fn picture(i: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let y = (0..320 * 180).map(|p| (16 + (p % 320 + p / 320 + 3 * i) % 200) as u8).collect();
        (y, vec![128; 160 * 90], vec![110; 160 * 90])
    }

    #[test]
    fn every_picture_comes_out_once_and_in_order() {
        let mut encoder = Encoder::new(SMALL).unwrap();
        let mut packets = Vec::new();
        for i in 0..70 {
            let (y, u, v) = picture(i);
            encoder.send(&y, &u, &v).unwrap();
            while let Some(packet) = encoder.receive().unwrap() {
                packets.push(packet);
            }
        }
        encoder.close().unwrap();
        while let Some(packet) = encoder.receive().unwrap() {
            packets.push(packet);
        }
        assert_eq!(packets.iter().map(|p| p.number).collect::<Vec<_>>(), (0..70).collect::<Vec<_>>());
        assert_eq!(packets.iter().filter(|p| p.key).map(|p| p.number).collect::<Vec<_>>(), [0, 33, 66]);
    }

    #[test]
    fn a_film_given_up_halfway_ends_the_encoder() {
        let mut encoder = Encoder::new(SMALL).unwrap();
        for i in 0..40 {
            let (y, u, v) = picture(i);
            encoder.send(&y, &u, &v).unwrap();
        }
        drop(encoder);
        drop(Encoder::new(SMALL).unwrap());
    }

    #[test]
    fn a_setting_it_does_not_know_is_an_error() {
        assert!(Encoder::new(Settings { quality: 99, ..SMALL }).is_err());
    }
}
