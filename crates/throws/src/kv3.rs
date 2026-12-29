//! Valve's binary KeyValues3, versions 4 and 5: what compiled map and model
//! files keep their collision shapes and entities in.

use std::io::Read;

use anyhow::{Context, Result, bail, ensure};

/// A value. Whole numbers of every width are [`Value::Int`].
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value at a path of keys and list indices, such as `m_parts/0`.
    pub fn at(&self, path: &str) -> Option<&Value> {
        path.split('/').try_fold(self, |v, key| match v {
            Value::List(l) => l.get(key.parse::<usize>().ok()?),
            v => v.get(key),
        })
    }

    pub fn list(&self) -> &[Value] {
        if let Value::List(l) = self { l } else { &[] }
    }

    /// The list at a path, or an empty one.
    pub fn items(&self, path: &str) -> &[Value] {
        self.at(path).map_or(&[], Value::list)
    }

    pub fn text(&self) -> Option<&str> {
        if let Value::Text(t) = self { Some(t) } else { None }
    }

    pub fn blob(&self) -> Option<&[u8]> {
        if let Value::Blob(b) = self { Some(b) } else { None }
    }

    /// Numbers, also those written as text, as entity values often are.
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            Value::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn vector(&self) -> Option<[f64; 3]> {
        let of = |v: &[f64]| (v.len() == 3).then(|| [v[0], v[1], v[2]]);
        match self {
            Value::List(l) => of(&l.iter().map(Value::number).collect::<Option<Vec<_>>>()?),
            Value::Text(t) => of(&t.split_whitespace().map(|n| n.parse().ok()).collect::<Option<Vec<_>>>()?),
            _ => None,
        }
    }
}

/// A place in a run of values of one width.
#[derive(Clone, Copy, Default)]
struct Run {
    at: usize,
    end: usize,
}

/// One buffer: runs of 1, 2, 4 and 8 byte values.
struct Buffer {
    data: Vec<u8>,
    runs: [Run; 4],
}

impl Buffer {
    /// The buffer with its runs of `counts` values from `at`, and where they end.
    fn new(data: Vec<u8>, mut at: usize, counts: [usize; 4]) -> Result<(Self, usize)> {
        let mut runs = [Run::default(); 4];
        for (i, count) in counts.into_iter().enumerate() {
            let width = 1 << i;
            if count > 0 {
                at = at.next_multiple_of(width);
            }
            runs[i] = Run { at, end: at + count * width };
            at = runs[i].end;
        }
        ensure!(at <= data.len(), "a KV3 buffer is cut short");
        Ok((Self { data, runs }, at))
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let run = &mut self.runs[N.trailing_zeros() as usize];
        ensure!(run.at + N <= run.end, "a KV3 run is cut short");
        let mut out = [0; N];
        out.copy_from_slice(&self.data[run.at..run.at + N]);
        run.at += N;
        Ok(out)
    }

    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take()?))
    }

    fn count(&mut self) -> Result<usize> {
        let n = usize::try_from(self.int()?).context("a KV3 count is negative")?;
        ensure!(n <= 1 << 28, "a KV3 count is too large");
        Ok(n)
    }
}

struct Reader {
    /// The buffer being read and the other one.
    main: Buffer,
    other: Option<Buffer>,
    strings: Vec<String>,
    types: Vec<u8>,
    type_at: usize,
    /// Version 5 keeps the sizes of objects apart.
    sizes: Option<std::vec::IntoIter<usize>>,
    blobs: std::vec::IntoIter<Vec<u8>>,
}

const OBJECT: u8 = 9;

impl Reader {
    fn kind(&mut self) -> Result<u8> {
        let mut next = || {
            let t = self.types.get(self.type_at).copied().context("KV3 types are cut short");
            self.type_at += 1;
            t
        };
        let kind = next()?;
        if kind & 0x80 != 0 {
            next()?; // What the value stands for, such as a resource's name.
            return Ok(kind & 0x3f);
        }
        Ok(kind)
    }

    fn string(&mut self) -> Result<String> {
        let i = self.main.int()?;
        if i == -1 {
            return Ok(String::new());
        }
        usize::try_from(i).ok().and_then(|i| self.strings.get(i)).cloned().context("a KV3 string is missing")
    }

    fn values(&mut self, count: usize, kind: u8, depth: usize) -> Result<Value> {
        (0..count).map(|_| self.value(kind, depth)).collect::<Result<_>>().map(Value::List)
    }

    fn value(&mut self, kind: u8, depth: usize) -> Result<Value> {
        ensure!(depth < 100, "KV3 values are nested too deeply");
        Ok(match kind {
            1 => Value::Null,
            2 => Value::Bool(self.main.take::<1>()?[0] != 0),
            3 | 4 => Value::Int(i64::from_le_bytes(self.main.take()?)),
            5 => Value::Float(f64::from_le_bytes(self.main.take()?)),
            6 => Value::Text(self.string()?),
            7 => Value::Blob(self.blobs.next().context("a KV3 blob is missing")?),
            8 => {
                let count = self.main.count()?;
                let mut list = Vec::new();
                for _ in 0..count {
                    let kind = self.kind()?;
                    list.push(self.value(kind, depth + 1)?);
                }
                Value::List(list)
            }
            OBJECT => {
                let count = match &mut self.sizes {
                    Some(sizes) => sizes.next().context("a KV3 object is missing")?,
                    None => self.main.count()?,
                };
                let mut fields = Vec::new();
                for _ in 0..count {
                    let key = self.string()?;
                    let kind = self.kind()?;
                    fields.push((key, self.value(kind, depth + 1)?));
                }
                Value::Object(fields)
            }
            10 | 24 => {
                let count = if kind == 10 { self.main.count()? } else { self.main.take::<1>()?[0].into() };
                let kind = self.kind()?;
                self.values(count, kind, depth + 1)?
            }
            25 => {
                let count = self.main.take::<1>()?[0].into();
                let kind = self.kind()?;
                std::mem::swap(&mut self.main, self.other.as_mut().context("KV3 has no second buffer")?);
                let list = self.values(count, kind, depth + 1);
                std::mem::swap(&mut self.main, self.other.as_mut().context("KV3 has no second buffer")?);
                list?
            }
            11 => Value::Int(self.main.int()?.into()),
            12 => Value::Int(u32::from_le_bytes(self.main.take()?).into()),
            13 => Value::Bool(true),
            14 => Value::Bool(false),
            // 26 and 27 were found where a 32-bit number is 0 or 1.
            15 | 26 => Value::Int(0),
            16 | 27 => Value::Int(1),
            17 => Value::Float(0.0),
            18 => Value::Float(1.0),
            19 => Value::Float(f32::from_le_bytes(self.main.take()?).into()),
            20 => Value::Int(i16::from_le_bytes(self.main.take()?).into()),
            21 => Value::Int(u16::from_le_bytes(self.main.take()?).into()),
            22 => Value::Int(i8::from_le_bytes(self.main.take()?).into()),
            23 => Value::Int(self.main.take::<1>()?[0].into()),
            k => bail!("KV3 type {k} isn't known"),
        })
    }
}

fn unzstd(data: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(size.min(1 << 28));
    let decoder = ruzstd::decoding::StreamingDecoder::new(data).map_err(|e| anyhow::anyhow!("zstd: {e}"))?;
    decoder.take(size as u64 + 1).read_to_end(&mut out)?;
    ensure!(out.len() == size, "a zstd block has another size");
    Ok(out)
}

fn unpack(method: u32, data: &[u8], size: usize) -> Result<Vec<u8>> {
    match method {
        0 => Ok(data.to_vec()),
        1 => {
            let out = lz4_flex::block::decompress(data, size)?;
            ensure!(out.len() == size, "an LZ4 block has another size");
            Ok(out)
        }
        2 => unzstd(data, size),
        m => bail!("KV3 compression {m} isn't known"),
    }
}

/// Reads a block of binary KV3.
pub fn parse(block: &[u8]) -> Result<Value> {
    ensure!(block.get(1..4) == Some(b"3VK"), "no binary KV3");
    let version = block[0];
    ensure!(matches!(version, 4 | 5), "KV3 version {version} isn't known");
    // After the version comes the format's id, 16 bytes.
    let mut at = 20;
    let mut word = || -> Result<usize> {
        let b = block.get(at..at + 4).context("KV3 is cut short")?;
        at += 4;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let method = word()? as u32;
    let frame = word()? >> 16;
    let (n1, n4, n8, types) = (word()?, word()?, word()?, word()?);
    let _objects_and_arrays = word()?;
    let (unpacked, packed, blobs, blob_bytes) = (word()?, word()?, word()?, word()?);
    let (n2, _frame_sizes) = (word()?, word()?);
    let mut part = [0usize; 12];
    if version == 5 {
        for p in &mut part {
            *p = word()?;
        }
    }
    let mut take = |size: usize| -> Result<&[u8]> {
        let out = block.get(at..at + size).context("KV3 is cut short")?;
        at += size;
        Ok(out)
    };
    let stored = |packed: usize, unpacked: usize| if method == 0 { unpacked } else { packed };
    let (reader, tail) = if version == 5 {
        let [u1, c1, u2, c2, m1, m2, m4, m8, _, objects, ..] = part;
        let first = unpack(method, take(stored(c1, u1))?, u1)?;
        let second = unpack(method, take(stored(c2, u2))?, u2)?;
        let (mut other, _) = Buffer::new(first, 0, [n1, n2, n4, n8])?;
        let count = other.count()?;
        let run = &mut other.runs[0];
        let strings = strings(&other.data[run.at..run.end], count, &mut run.at)?;
        let sizes: Vec<usize> = words(&second, 0, objects)?;
        let (main, end) = Buffer::new(second, objects * 4, [m1, m2, m4, m8])?;
        let kinds = main.data.get(end..end + types).context("KV3 is cut short")?.to_vec();
        (Reader { main, other: Some(other), strings, types: kinds, type_at: 0, sizes: Some(sizes.into_iter()), blobs: Vec::new().into_iter() }, end + types)
    } else {
        // Packed with zstd, the blobs follow in the same stream.
        let whole = if method == 2 { unpacked + blob_bytes } else { unpacked };
        let size = if method == 1 && blobs > 0 { packed } else { stored(packed, unpacked) };
        let data = unpack(method, take(size)?, whole)?;
        let (mut main, end) = Buffer::new(data, 0, [n1, n2, n4, n8])?;
        let count = main.count()?;
        let mut from = end;
        let strings = strings(main.data.get(end..end + types).context("KV3 is cut short")?, count, &mut from)?;
        let kinds = main.data[from..end + types].to_vec();
        (Reader { main, other: None, strings, types: kinds, type_at: 0, sizes: None, blobs: Vec::new().into_iter() }, end + types)
    };
    let mut reader = reader;
    if blobs > 0 {
        let data = &reader.main.data;
        let sizes = words(data, tail, blobs)?;
        let mut end = tail + 4 * blobs;
        ensure!(words(data, end, 1)? == [0xffee_dd00], "the KV3 blobs aren't where they should be");
        end += 4;
        ensure!(sizes.iter().sum::<usize>() == blob_bytes, "the KV3 blobs have another size");
        let all = match (method, version) {
            (0, _) => take(blob_bytes)?.to_vec(),
            (2, 5) => unzstd(take(packed - part[1] - part[3])?, blob_bytes)?,
            (2, _) => data.get(end..end + blob_bytes).context("KV3 is cut short")?.to_vec(),
            _ => {
                // LZ4 in frames, each building on those before it.
                // Their packed sizes are the rest of the buffer.
                let lengths = data.get(end..).context("KV3 is cut short")?;
                let mut lengths = lengths.as_chunks::<2>().0.iter().map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
                let mut all: Vec<u8> = Vec::with_capacity(blob_bytes);
                for size in &sizes {
                    let until = all.len() + size;
                    while all.len() < until {
                        let n = frame.min(until - all.len());
                        let data = take(lengths.next().context("a KV3 frame is missing")?)?;
                        let before = all.len().saturating_sub(1 << 16);
                        let out = lz4_flex::block::decompress_with_dict(data, n, &all[before..])?;
                        ensure!(out.len() == n, "a KV3 frame has another size");
                        all.extend(out);
                    }
                }
                all
            }
        };
        let mut from = 0;
        let split = sizes.iter().map(|n| {
            from += n;
            all[from - n..from].to_vec()
        });
        reader.blobs = split.collect::<Vec<_>>().into_iter();
    }
    let kind = reader.kind()?;
    let out = reader.value(kind, 0)?;
    ensure!(reader.type_at == reader.types.len(), "KV3 has {} values left over", reader.types.len() - reader.type_at);
    Ok(out)
}

fn words(data: &[u8], at: usize, count: usize) -> Result<Vec<usize>> {
    let bytes = data.get(at..at + 4 * count).context("KV3 is cut short")?;
    Ok(bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).collect())
}

/// `count` strings, each ending in a zero byte. Moves `at` past them.
fn strings(data: &[u8], count: usize, at: &mut usize) -> Result<Vec<String>> {
    let mut from = 0;
    let mut out = Vec::new();
    for _ in 0..count {
        let end = data[from..].iter().position(|b| *b == 0).context("KV3 strings are cut short")?;
        out.push(String::from_utf8_lossy(&data[from..from + end]).into_owned());
        from += end + 1;
    }
    *at += from;
    Ok(out)
}
