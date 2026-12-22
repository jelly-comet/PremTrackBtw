//! Unpacking bzip2 on several cores: Valve's demos are packed with it, and
//! one core unpacks less than a fast connection downloads.
//!
//! A bzip2 file is a row of blocks of up to 900 kB that don't depend on each
//! other. Nothing says where they start, and that can be at any bit, but each
//! starts with the same 48 bits. So the file is cut at those, and each block
//! is unpacked as a file of its own.

use std::io::{self, Read, Write};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};

use anyhow::{Context, Result, bail, ensure};
use bzip2::read::BzDecoder;

/// What a block starts with, and what follows the last block.
const BLOCK: u64 = 0x3141_5926_5359;
const END: u64 = 0x1772_4538_5090;
const MARK_BITS: usize = 48;
const CHECKSUM_BITS: usize = 32;
/// More than any packed block takes.
const MAX_PACKED_BLOCK: usize = 4 * 1024 * 1024;
/// How much is read at a time.
const CHUNK: usize = 64 * 1024;
/// Enough to keep up with a download of about 1 Gbit/s.
const MAX_THREADS: usize = 8;

/// For each value of a byte, how many bits before the end of the byte after
/// it a mark may end (a bit for each of 0 to 7), if it is a mark's second to
/// last whole byte. Rules out nearly every place at once.
const MARK_ENDS: [u8; 256] = {
    let mut ends = [0; 256];
    let mut shift = 0;
    while shift < 8 {
        ends[((BLOCK << shift) >> 8) as usize & 0xff] |= 1 << shift;
        ends[((END << shift) >> 8) as usize & 0xff] |= 1 << shift;
        shift += 1;
    }
    ends
};

/// A row of bits, the first one in the highest bit of the first byte.
#[derive(Debug, Clone, Default)]
struct Bits {
    bytes: Vec<u8>,
    len: usize,
}

impl Bits {
    /// The bits `from..to` of `bytes`.
    fn cut(bytes: &[u8], from: usize, to: usize) -> Bits {
        let (first, shift) = (from / 8, from % 8);
        let len = to - from;
        let byte = |i: usize| u16::from(bytes.get(i).copied().unwrap_or(0));
        let mut out: Vec<u8> =
            (first..first + len.div_ceil(8)).map(|i| (((byte(i) << 8 | byte(i + 1)) << shift) >> 8) as u8).collect();
        if let Some(last) = out.last_mut().filter(|_| !len.is_multiple_of(8)) {
            *last &= 0xff << (8 - len % 8);
        }
        Bits { bytes: out, len }
    }

    /// Add the lowest `count` bits of `value`, which are the only ones set.
    fn push(&mut self, value: u64, count: usize) {
        for i in (0..count).rev() {
            if self.len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.len / 8] |= ((value >> i & 1) as u8) << (7 - self.len % 8);
            self.len += 1;
        }
    }

    fn extend(&mut self, more: &Bits) {
        for i in 0..more.len.div_ceil(8) {
            let count = (more.len - i * 8).min(8);
            self.push(u64::from(more.bytes[i] >> (8 - count)), count);
        }
    }

    /// The number in the `count` bits (64 at most) from `from`, if there are that many.
    fn number(&self, from: usize, count: usize) -> Option<u64> {
        let bit = |i: usize| u64::from(self.bytes[i / 8] >> (7 - i % 8) & 1);
        (from + count <= self.len).then(|| (from..from + count).fold(0, |n, i| n << 1 | bit(i)))
    }

    /// Whether the bits from `from` on are what a bzip2 file starts with.
    fn is_header(&self, from: usize) -> bool {
        self.len == from + 32 && self.number(from, 32).is_some_and(|n| (0x425a_6831..=0x425a_6839).contains(&n))
    }
}

/// The file from one mark to the next: a block, or the end of a file and the
/// start of one that follows it. What comes before the first mark is one too.
struct Piece {
    bits: Bits,
    /// Which bit of a byte it starts at.
    offset: usize,
}

impl Piece {
    fn is_block(&self) -> bool {
        self.bits.number(0, MARK_BITS) == Some(BLOCK)
    }
}

/// Cut `packed` at every mark, giving `each` the pieces in order until it returns false.
fn split(mut packed: impl Read, mut each: impl FnMut(Piece) -> bool) -> io::Result<()> {
    // What was read, from the byte on that the current piece starts in, at bit `start`.
    let mut buffer: Vec<u8> = Vec::new();
    let mut start = 0;
    let mut last_bytes = 0u64;
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match packed.read(&mut chunk) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            read => read?,
        };
        let mut next = buffer.len();
        buffer.extend_from_slice(&chunk[..read]);
        if read == 0 {
            each(Piece { bits: Bits::cut(&buffer, start, buffer.len() * 8), offset: start });
            return Ok(());
        }
        while next < buffer.len() {
            last_bytes = last_bytes << 8 | u64::from(buffer[next]);
            next += 1;
            let mut ends = MARK_ENDS[(last_bytes >> 8) as usize & 0xff];
            while ends != 0 {
                let after = ends.trailing_zeros() as usize;
                ends &= ends - 1;
                let mark = last_bytes >> after & ((1 << MARK_BITS) - 1);
                if mark != BLOCK && mark != END {
                    continue;
                }
                let Some(at) = (next * 8).checked_sub(after + MARK_BITS).filter(|at| *at > start) else { continue };
                if !each(Piece { bits: Bits::cut(&buffer, start, at), offset: start }) {
                    return Ok(());
                }
                buffer.drain(..at / 8);
                next -= at / 8;
                start = at % 8;
            }
        }
        if buffer.len() > MAX_PACKED_BLOCK {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a bzip2 file, or a damaged one"));
        }
    }
}

/// Unpack one block, checking it against its checksum.
fn unpack_block(block: &Bits) -> Result<Vec<u8>> {
    let checksum = block.number(MARK_BITS, CHECKSUM_BITS).context("a block is cut off")?;
    // The 9 is for the largest blocks, and does for smaller ones. With a
    // single block, the file's checksum is the block's.
    let mut file = Bits { bytes: b"BZh9".to_vec(), len: 32 };
    file.bytes.extend_from_slice(&block.bytes);
    file.len += block.len;
    file.push(END, MARK_BITS);
    file.push(checksum, CHECKSUM_BITS);
    let mut out = Vec::with_capacity(900_000);
    BzDecoder::new(&file.bytes[..]).read_to_end(&mut out)?;
    Ok(out)
}

/// A piece, and what was in it if it is a block.
type Unpacked = (Piece, Option<Result<Vec<u8>>>);

/// Write the unpacked pieces to `out` in order, making sure that they are a
/// whole bzip2 file (or several in a row). Returns the size, `limit` at most.
fn join(pieces: Receiver<Receiver<Unpacked>>, out: &mut impl Write, limit: u64) -> Result<u64> {
    let mut size = 0;
    let mut started = false;
    // The checksum of the blocks so far, until the file's end.
    let mut open: Option<u32> = None;
    // A block that couldn't be unpacked.
    let mut broken: Option<(Bits, anyhow::Error)> = None;
    for piece in pieces {
        let (Piece { mut bits, offset }, mut data) = piece.recv().context("unpacking crashed")?;
        if !started {
            ensure!(bits.is_header(0), "not a bzip2 file");
            (started, open) = (true, Some(0));
            continue;
        }
        if let Some((mut block, error)) = broken.take() {
            // About once in 100,000 demos, a block has the bits of a mark in
            // the middle by chance, and was cut in two there.
            if block.len + bits.len > MAX_PACKED_BLOCK * 8 {
                return Err(error);
            }
            block.extend(&bits);
            data = Some(unpack_block(&block));
            bits = block;
        }
        let checksum = bits.number(MARK_BITS, CHECKSUM_BITS).context("the file is cut off")? as u32;
        let blocks = open.context("there is something else after the end")?;
        match data {
            Some(Ok(data)) => {
                open = Some(blocks.rotate_left(1) ^ checksum);
                size += data.len() as u64;
                if size > limit {
                    bail!("it is larger than {limit} bytes");
                }
                out.write_all(&data)?;
            }
            Some(Err(error)) => broken = Some((bits, error)),
            None => {
                ensure!(blocks == checksum, "the file's checksum is wrong");
                // The next file, if there is one, starts with a new byte.
                let end = (offset + MARK_BITS + CHECKSUM_BITS).next_multiple_of(8) - offset;
                open = bits.is_header(end).then_some(0);
                ensure!(open.is_some() || bits.len <= end, "there is something else after the end");
            }
        }
    }
    if let Some((_, error)) = broken {
        return Err(error);
    }
    ensure!(started && open.is_none(), "the file is cut off");
    Ok(size)
}

/// Unpack `packed` into `out`, on up to [`MAX_THREADS`] cores. Returns the
/// unpacked size; more than `limit` bytes is an error.
pub fn unpack(packed: impl Read, out: &mut (impl Write + Send), limit: u64) -> Result<u64> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_THREADS);
    let (jobs, queue) = mpsc::channel::<(Piece, Sender<Unpacked>)>();
    let queue = Mutex::new(queue);
    // Each piece in order, as a place its worker puts the result. That there
    // is only room for so many keeps a fast download from filling the memory.
    let (in_order, pieces) = mpsc::sync_channel(threads * 2);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let job = queue.lock().expect("no worker panics holding the queue").recv();
                    let Ok((piece, done)) = job else { break };
                    let data = piece.is_block().then(|| unpack_block(&piece.bits));
                    // Nobody waits for it any more after an error.
                    let _ = done.send((piece, data));
                }
            });
        }
        let written = scope.spawn(move || join(pieces, out, limit));
        let read = split(packed, |piece| {
            let (done, result) = mpsc::channel();
            in_order.send(result).is_ok() && jobs.send((piece, done)).is_ok()
        });
        drop((in_order, jobs));
        let written = written.join().map_err(|_| anyhow::anyhow!("unpacking crashed"))?;
        // A download that broke off is the reason for a file cut off.
        read?;
        written
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bzip2::Compression;
    use bzip2::write::BzEncoder;

    /// Bytes that pack about as well as a demo's.
    fn sample(len: usize) -> Vec<u8> {
        let mut x = 1u32;
        let mut next = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        };
        (0..len).map(|i| if i % 3 == 0 { b'a' } else { next() & 0x3f }).collect()
    }

    /// Blocks are `level` times 100 kB.
    fn pack(data: &[u8], level: u32) -> Vec<u8> {
        let mut packer = BzEncoder::new(Vec::new(), Compression::new(level));
        packer.write_all(data).unwrap();
        packer.finish().unwrap()
    }

    fn unpacked(packed: impl Read) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let size = unpack(packed, &mut out, 10_000_000)?;
        assert_eq!(size, out.len() as u64);
        Ok(out)
    }

    #[test]
    fn unpacks_what_was_packed() {
        let data = sample(1_000_000);
        for (len, level) in [(0, 9), (1, 9), (1000, 1), (1_000_000, 1), (1_000_000, 9)] {
            assert!(unpacked(&pack(&data[..len], level)[..]).unwrap() == data[..len], "{len} bytes at level {level}");
        }
        let zeros = vec![0; 3_000_000];
        assert!(unpacked(&pack(&zeros, 9)[..]).unwrap() == zeros, "a lot from a little");
    }

    #[test]
    fn unpacks_files_in_a_row() {
        let data = sample(400_000);
        let packed = [pack(&data[..250_000], 1), pack(&[], 9), pack(&data[250_000..], 2)].concat();
        assert!(unpacked(&packed[..]).unwrap() == data);
    }

    #[test]
    fn reads_a_slow_download() {
        /// Gives a few bytes at a time.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
                let len = to.len().min(7);
                self.0.read(&mut to[..len])
            }
        }
        let data = sample(250_000);
        assert!(unpacked(Slow(&pack(&data, 1))).unwrap() == data);
    }

    #[test]
    fn a_cut_off_or_damaged_file_is_an_error() {
        let packed = pack(&sample(120_000), 1);
        let len = packed.len();
        for cut in [0, 3, 4, 9, 14, 1000, len / 2, len - 11, len - 10, len - 4, len - 1] {
            assert!(unpacked(&packed[..cut]).is_err(), "{cut} of {len} bytes");
        }
        for at in [0, 3, 5, 12, 1000, len / 2, len - 8, len - 2] {
            let mut damaged = packed.clone();
            damaged[at] ^= 0x10;
            assert!(unpacked(&damaged[..]).is_err(), "byte {at} of {len}");
        }
        assert!(unpacked(&[&packed[..], b"more"].concat()[..]).is_err());
        assert!(unpacked(&b"<html>not found</html>"[..]).is_err());
        assert!(unpacked(&vec![b'x'; MAX_PACKED_BLOCK + 2 * CHUNK][..]).is_err());
    }

    #[test]
    fn a_download_that_breaks_off_says_so() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "connection reset"))
            }
        }
        let packed = pack(&sample(250_000), 1);
        let error = unpacked(packed[..packed.len() / 2].chain(Broken)).unwrap_err();
        assert_eq!(error.to_string(), "connection reset");
    }

    #[test]
    fn stops_at_the_limit() {
        let packed = pack(&sample(250_000), 1);
        assert!(unpack(&packed[..], &mut Vec::new(), 250_000).is_ok());
        assert!(unpack(&packed[..], &mut Vec::new(), 249_999).is_err());
    }

    #[test]
    fn a_block_with_a_mark_in_it_is_put_back_together() {
        let data = sample(250_000);
        let mut pieces = Vec::new();
        split(&pack(&data, 1)[..], |piece| {
            pieces.push(piece);
            true
        })
        .unwrap();
        assert_eq!(pieces.len(), 5, "the header, three blocks and the end");
        // Cut the second block in three, as marks in it would.
        let Piece { bits, offset } = pieces.remove(2);
        for (from, to) in [(100_003, bits.len), (5001, 100_003), (0, 5001)] {
            pieces.insert(2, Piece { bits: Bits::cut(&bits.bytes, from, to), offset: (offset + from) % 8 });
        }
        let (in_order, results) = mpsc::channel();
        for piece in pieces {
            let (done, result) = mpsc::channel();
            let unpacked = piece.is_block().then(|| unpack_block(&piece.bits));
            done.send((piece, unpacked)).unwrap();
            in_order.send(result).unwrap();
        }
        drop(in_order);
        let mut out = Vec::new();
        join(results, &mut out, 1_000_000).unwrap();
        assert!(out == data);
    }
}
