//! What every player's mouse and keyboard did, from the demo's `svc_UserCmds`
//! messages: the commands the players' games sent to the server, tick by tick.
//!
//! awpy leaves these messages alone, so this reads the file's packets itself.
//! A demo has a command in full once per player. After that, each one says
//! only what changed since the player's command before it. The changes are
//! written like a protobuf message, with two differences: wire type 7 sets a
//! field back to its default, and a list says its length and then the changes
//! of single elements by index.
//!
//! Older demos don't hold these messages (patch 13984 doesn't, 14169 does):
//! they read as no commands.

use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use awpy::io::{BitReader, ByteReader};
use awpy_proto::proto::{EDemoCommands as Dem, SvcMessages};

/// The bits of a command's buttons.
pub mod button {
    pub const ATTACK: u64 = 1;
    pub const JUMP: u64 = 1 << 1;
    pub const DUCK: u64 = 1 << 2;
    pub const FORWARD: u64 = 1 << 3;
    pub const BACK: u64 = 1 << 4;
    pub const USE: u64 = 1 << 5;
    pub const TURN_LEFT: u64 = 1 << 7;
    pub const TURN_RIGHT: u64 = 1 << 8;
    pub const LEFT: u64 = 1 << 9;
    pub const RIGHT: u64 = 1 << 10;
    pub const ATTACK2: u64 = 1 << 11;
    pub const RELOAD: u64 = 1 << 13;
    pub const WALK: u64 = 1 << 16;
}

/// One command: a tick of a player's input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Command {
    /// The demo's tick the command came in.
    pub tick: i32,
    pub number: i32,
    /// The player's own clock.
    pub client_tick: i32,
    /// Where the player looked at the end of the command, in degrees.
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    /// How the mouse moved in the command's last frame only: its counts times
    /// the sensitivity, cut to a whole number. Right and down are positive.
    /// [`crate::hand::turn`] reads the whole tick's counts from the view.
    pub mouse_dx: i32,
    pub mouse_dy: i32,
    /// The held buttons, the changed ones, and those that changed more than once.
    pub buttons: [u64; 3],
    pub forward: f32,
    pub left: f32,
    pub impulse: i32,
    pub weapon_select: i32,
    pub left_hand: bool,
    /// How often the server has turned the player itself (spawns, for example).
    pub server_turns: u32,
    /// The entity handle of the pawn that is played.
    pub pawn: u32,
    /// The entry of [`Seat::moments`] the shot was fired at, or -1.
    pub attack: i32,
    pub attack2: i32,
    steps: (u32, u32),
    moments: (u32, u32),
}

/// A key press, release or move within a command.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Step {
    pub button: u64,
    pub pressed: bool,
    /// How far into the tick, from 0 to 1.
    pub when: f32,
    pub forward: f32,
    pub left: f32,
    pub pitch: f32,
    pub yaw: f32,
}

/// Where the player looked at one of their frames.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moment {
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    pub render_tick: i32,
    pub render_fraction: f32,
    pub player_tick: i32,
    pub player_fraction: f32,
}

/// The commands of one player slot, in the order they came. The slot is the
/// index of the player's controller less one; another player can take it over.
#[derive(Debug, Clone, Default)]
pub struct Seat {
    pub slot: i32,
    pub commands: Vec<Command>,
    /// Commands that couldn't be read. The ones after them build on the last good one.
    pub unread: u32,
    steps: Vec<Step>,
    moments: Vec<Moment>,
}

impl Seat {
    /// The key presses and releases within a command.
    pub fn steps(&self, c: &Command) -> &[Step] {
        &self.steps[c.steps.0 as usize..c.steps.1 as usize]
    }

    /// Where the player looked at the frames the command covers.
    pub fn moments(&self, c: &Command) -> &[Moment] {
        &self.moments[c.moments.0 as usize..c.moments.1 as usize]
    }
}

/// Read every player's commands, by slot. Empty for a demo without them.
pub fn read(path: &Path) -> Result<Vec<Seat>> {
    let file = std::fs::File::open(path).with_context(|| format!("opening demo {}", path.display()))?;
    // SAFETY: opened read-only and only read here, as awpy maps the same file.
    let data = unsafe { memmap2::Mmap::map(&file)? };
    read_bytes(&data)
}

const HEADER: usize = 16;
/// How many bytes of the demo each round of work takes. Bounds the memory.
const BATCH: usize = 48 << 20;

struct Packet {
    tick: i32,
    body: Range<usize>,
    compressed: bool,
}

/// The commands messages of one part of the demo: their bytes, and where each is.
#[derive(Default)]
struct Raw {
    bytes: Vec<u8>,
    messages: Vec<(i32, Range<usize>)>,
}

/// One player's reader: their last command, and what was read so far.
struct Hand {
    last: State,
    next: State,
    begun: bool,
    seat: Seat,
}

fn read_bytes(data: &[u8]) -> Result<Vec<Seat>> {
    ensure!(data.len() > HEADER && data.starts_with(b"PBDEMS2\0"), "not a CS2 demo");
    let packets = packets(data)?;
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut hands: Vec<Hand> = Vec::new();
    let mut rest = &packets[..];
    while !rest.is_empty() {
        let start = rest[0].body.start;
        let n = rest.partition_point(|p| p.body.start < start + BATCH);
        let (batch, later) = rest.split_at(n);
        rest = later;
        let raws: Vec<Raw> = std::thread::scope(|scope| {
            let parts: Vec<_> = batch.chunks(batch.len().div_ceil(workers)).map(|part| scope.spawn(move || extract(data, part))).collect();
            parts.into_iter().map(|p| p.join().map_err(|_| anyhow::anyhow!("input pass panicked"))?).collect::<Result<_>>()
        })?;
        // The players' commands don't depend on each other's.
        let mut by_slot: Vec<Vec<(i32, Envelope)>> = Vec::new();
        for raw in &raws {
            for (tick, range) in &raw.messages {
                for command in envelopes(&raw.bytes[range.clone()])? {
                    let Ok(slot) = usize::try_from(command.slot) else { continue };
                    ensure!(slot < 256, "a command from player slot {slot}");
                    if by_slot.len() <= slot {
                        by_slot.resize_with(slot + 1, Vec::new);
                    }
                    by_slot[slot].push((*tick, command));
                }
            }
        }
        while hands.len() < by_slot.len() {
            let seat = Seat { slot: hands.len() as i32, ..Default::default() };
            hands.push(Hand { last: State::default(), next: State::default(), begun: false, seat });
        }
        let jobs = std::sync::Mutex::new(hands.iter_mut().zip(&by_slot).collect::<Vec<_>>());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some((hand, commands)) = { jobs.lock().unwrap_or_else(|e| e.into_inner()).pop() } {
                        for (tick, command) in commands {
                            hand.take(*tick, command);
                        }
                    }
                });
            }
        });
    }
    Ok(hands.into_iter().map(|h| h.seat).filter(|s| !s.commands.is_empty()).collect())
}

/// Every packet of the demo. The full packets that come once a minute are
/// left out: they repeat commands, from later than the packets around them.
fn packets(data: &[u8]) -> Result<Vec<Packet>> {
    let mut reader = ByteReader::new(data);
    reader.skip(HEADER)?;
    let mut packets = Vec::new();
    while reader.remaining() > 0 {
        let kind = reader.read_uvarint32()?;
        let tick = reader.read_uvarint32()? as i32;
        let size = reader.read_uvarint32()? as usize;
        let compressed = kind & Dem::DemIsCompressed as u32 != 0;
        let kind = (kind & !(Dem::DemIsCompressed as u32)) as i32;
        if kind == Dem::DemStop as i32 {
            break;
        }
        let start = reader.position();
        reader.skip(size)?;
        if kind == Dem::DemPacket as i32 || kind == Dem::DemSignonPacket as i32 {
            packets.push(Packet { tick, body: start..start + size, compressed });
        }
    }
    Ok(packets)
}

fn extract(data: &[u8], packets: &[Packet]) -> Result<Raw> {
    let mut raw = Raw::default();
    let mut body = Vec::new();
    let mut decoder = snap::raw::Decoder::new();
    for packet in packets {
        let bytes = &data[packet.body.clone()];
        let bytes = if packet.compressed {
            body.resize(snap::raw::decompress_len(bytes)?, 0);
            decoder.decompress(bytes, &mut body)?;
            &body[..]
        } else {
            bytes
        };
        // CDemoPacket: its only field is the packet's data.
        for field in Fields(bytes) {
            let Field { number: 3, value: Value::Bytes(data) } = field? else { continue };
            let mut bits = BitReader::new(data);
            while bits.bits_remaining() > 8 {
                let kind = bits.read_ubitvar()?;
                let size = bits.read_uvarint32()? as usize;
                if kind != SvcMessages::SvcUserCmds as u32 {
                    bits.skip_bits(size * 8)?;
                    continue;
                }
                ensure!(size * 8 <= bits.bits_remaining(), "a message longer than its packet");
                let start = raw.bytes.len();
                raw.bytes.resize(start + size, 0);
                bits.read_bytes(&mut raw.bytes[start..])?;
                raw.messages.push((packet.tick, start..start + size));
            }
        }
    }
    Ok(raw)
}

/// `CMsgServerUserCmd`: a command as the server recorded it.
struct Envelope<'a> {
    slot: i32,
    number: i32,
    full: &'a [u8],
    changes: &'a [u8],
}

fn envelopes(message: &[u8]) -> Result<Vec<Envelope<'_>>> {
    let mut out = Vec::new();
    for field in Fields(message) {
        let Field { number: 1, value: Value::Bytes(bytes) } = field? else { continue };
        let mut e = Envelope { slot: -1, number: 0, full: &[], changes: &[] };
        for field in Fields(bytes) {
            match field? {
                Field { number: 1, value: Value::Bytes(b) } => e.full = b,
                Field { number: 6, value: Value::Bytes(b) } => e.changes = b,
                Field { number: 2, value: Value::Int(v) } => e.number = v as i32,
                Field { number: 3, value: Value::Int(v) } => e.slot = v as i32,
                _ => {}
            }
        }
        out.push(e);
    }
    Ok(out)
}

impl Hand {
    fn take(&mut self, tick: i32, command: &Envelope) {
        if command.full.is_empty() && command.changes.is_empty() {
            return;
        }
        if command.full.is_empty() && !self.begun {
            self.seat.unread += 1;
            return;
        }
        // Into a copy, so that a command that breaks off changes nothing.
        let read = if command.full.is_empty() {
            self.next.clone_from(&self.last);
            Ok(())
        } else {
            self.next.reset();
            self.next.command(command.full, false)
        };
        if read.and_then(|()| self.next.command(command.changes, true)).is_err() {
            self.seat.unread += 1;
            return;
        }
        std::mem::swap(&mut self.last, &mut self.next);
        self.begun = true;
        let (s, seat) = (&self.last, &mut self.seat);
        let from = (seat.steps.len() as u32, seat.moments.len() as u32);
        seat.steps.extend_from_slice(&s.steps);
        seat.moments.extend_from_slice(&s.moments);
        seat.commands.push(Command {
            tick,
            number: command.number,
            steps: (from.0, seat.steps.len() as u32),
            moments: (from.1, seat.moments.len() as u32),
            ..s.command
        });
    }
}

#[derive(Debug)]
struct State {
    command: Command,
    steps: Vec<Step>,
    moments: Vec<Moment>,
}

impl Clone for State {
    fn clone(&self) -> Self {
        State { command: self.command, steps: self.steps.clone(), moments: self.moments.clone() }
    }

    /// Keeps the lists' memory.
    fn clone_from(&mut self, other: &Self) {
        self.command = other.command;
        self.steps.clone_from(&other.steps);
        self.moments.clone_from(&other.moments);
    }
}

const NO_PAWN: u32 = 0x00ff_ffff;

impl Default for State {
    fn default() -> Self {
        let command = Command {
            tick: 0,
            number: 0,
            client_tick: 0,
            pitch: 0.0,
            yaw: 0.0,
            roll: 0.0,
            mouse_dx: 0,
            mouse_dy: 0,
            buttons: [0; 3],
            forward: 0.0,
            left: 0.0,
            impulse: 0,
            weapon_select: 0,
            left_hand: false,
            server_turns: 0,
            pawn: NO_PAWN,
            attack: -1,
            attack2: -1,
            steps: (0, 0),
            moments: (0, 0),
        };
        State { command, steps: Vec::new(), moments: Vec::new() }
    }
}

impl State {
    fn reset(&mut self) {
        self.command = State::default().command;
        self.steps.clear();
        self.moments.clear();
    }

    /// `CSGOUserCmdPB`, whole or its changes.
    fn command(&mut self, bytes: &[u8], changes: bool) -> Result<()> {
        for field in Fields(bytes) {
            let Field { number, value } = field?;
            let c = &mut self.command;
            match number {
                1 if matches!(value, Value::Default) => {
                    let State { command: d, .. } = State::default();
                    *c = Command { attack: c.attack, attack2: c.attack2, left_hand: c.left_hand, ..d };
                    self.steps.clear();
                }
                1 => self.base(value.bytes()?, changes)?,
                2 => list(&mut self.moments, value, changes, Moment::apply)?,
                6 => c.attack = value.int_or(u64::MAX)? as i32,
                7 => c.attack2 = value.int_or(u64::MAX)? as i32,
                9 => c.left_hand = value.int()? != 0,
                _ => {}
            }
        }
        Ok(())
    }

    /// `CBaseUserCmdPB`.
    fn base(&mut self, bytes: &[u8], changes: bool) -> Result<()> {
        for field in Fields(bytes) {
            let Field { number, value } = field?;
            let c = &mut self.command;
            match number {
                2 => c.client_tick = value.int()? as i32,
                3 if matches!(value, Value::Default) => c.buttons = [0; 3],
                3 => {
                    for field in Fields(value.bytes()?) {
                        let Field { number, value } = field?;
                        if let 1..=3 = number {
                            c.buttons[number as usize - 1] = value.int()?;
                        }
                    }
                }
                4 => angles(value, [&mut c.pitch, &mut c.yaw, &mut c.roll])?,
                5 => c.forward = value.float()?,
                6 => c.left = value.float()?,
                8 => c.impulse = value.int()? as i32,
                9 => c.weapon_select = value.int()? as i32,
                11 => c.mouse_dx = value.int()? as i32,
                12 => c.mouse_dy = value.int()? as i32,
                14 => c.pawn = value.int_or(NO_PAWN.into())? as u32,
                18 => list(&mut self.steps, value, changes, Step::apply)?,
                20 => c.server_turns = value.int()? as u32,
                _ => {}
            }
        }
        Ok(())
    }
}

impl Step {
    /// `CSubtickMoveStep`.
    fn apply(&mut self, bytes: &[u8]) -> Result<()> {
        for field in Fields(bytes) {
            let Field { number, value } = field?;
            match number {
                1 => self.button = value.int()?,
                2 => self.pressed = value.int()? != 0,
                3 => self.when = value.float()?,
                4 => self.forward = value.float()?,
                5 => self.left = value.float()?,
                8 => self.pitch = value.float()?,
                9 => self.yaw = value.float()?,
                _ => {}
            }
        }
        Ok(())
    }
}

impl Moment {
    /// `CSGOInputHistoryEntryPB`, without the shot's target and the
    /// interpolation of the other players.
    fn apply(&mut self, bytes: &[u8]) -> Result<()> {
        for field in Fields(bytes) {
            let Field { number, value } = field?;
            match number {
                2 => angles(value, [&mut self.pitch, &mut self.yaw, &mut self.roll])?,
                4 => self.render_tick = value.int()? as i32,
                5 => self.render_fraction = value.float()?,
                6 => self.player_tick = value.int()? as i32,
                7 => self.player_fraction = value.float()?,
                _ => {}
            }
        }
        Ok(())
    }
}

/// `CMsgQAngle`.
fn angles(value: Value, [x, y, z]: [&mut f32; 3]) -> Result<()> {
    if matches!(value, Value::Default) {
        (*x, *y, *z) = (0.0, 0.0, 0.0);
        return Ok(());
    }
    for field in Fields(value.bytes()?) {
        let Field { number, value } = field?;
        match number {
            1 => *x = value.float()?,
            2 => *y = value.float()?,
            3 => *z = value.float()?,
            _ => {}
        }
    }
    Ok(())
}

/// A repeated message: one element of a whole command, or the list's new
/// length and the elements that changed.
fn list<T: Default + Clone>(items: &mut Vec<T>, value: Value, changes: bool, apply: impl Fn(&mut T, &[u8]) -> Result<()>) -> Result<()> {
    if !changes {
        let mut item = T::default();
        apply(&mut item, value.bytes()?)?;
        items.push(item);
        return Ok(());
    }
    if matches!(value, Value::Default) {
        items.clear();
        return Ok(());
    }
    let mut bytes = value.bytes()?;
    let mut rest = bytes;
    if !bytes.is_empty() {
        let first = varint(&mut rest)?;
        if first & 7 == 7 {
            ensure!(first >> 3 <= 1 << 12, "a list of {} elements", first >> 3);
            items.resize((first >> 3) as usize, T::default());
            bytes = rest;
        }
    }
    while !bytes.is_empty() {
        let key = varint(&mut bytes)?;
        ensure!(key & 7 == 2, "a list element of wire type {}", key & 7);
        let element = take(&mut bytes)?;
        apply(items.get_mut((key >> 3) as usize).context("a list element past its end")?, element)?;
    }
    Ok(())
}

/// The fields of a protobuf message, with wire type 7 for a default.
struct Fields<'a>(&'a [u8]);

struct Field<'a> {
    number: u64,
    value: Value<'a>,
}

enum Value<'a> {
    Int(u64),
    Float(f32),
    Bytes(&'a [u8]),
    Fixed64,
    Default,
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<Field<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let field = self.field();
        if field.is_err() {
            self.0 = &[];
        }
        Some(field)
    }
}

impl<'a> Fields<'a> {
    fn field(&mut self) -> Result<Field<'a>> {
        let key = varint(&mut self.0)?;
        let mut fixed = |n: usize| {
            let (value, rest) = self.0.split_at_checked(n).context("a field that breaks off")?;
            self.0 = rest;
            anyhow::Ok(value)
        };
        let value = match key & 7 {
            0 => Value::Int(varint(&mut self.0)?),
            1 => fixed(8).map(|_| Value::Fixed64)?,
            2 => Value::Bytes(take(&mut self.0)?),
            5 => Value::Float(f32::from_le_bytes(fixed(4)?.try_into()?)),
            7 => Value::Default,
            other => bail!("a field of wire type {other}"),
        };
        Ok(Field { number: key >> 3, value })
    }
}

impl<'a> Value<'a> {
    fn int_or(&self, default: u64) -> Result<u64> {
        match self {
            Value::Int(v) => Ok(*v),
            Value::Default => Ok(default),
            _ => bail!("a field that should be a whole number"),
        }
    }

    fn int(&self) -> Result<u64> {
        self.int_or(0)
    }

    fn float(&self) -> Result<f32> {
        match self {
            Value::Float(v) => Ok(*v),
            Value::Default => Ok(0.0),
            _ => bail!("a field that should be a number"),
        }
    }

    fn bytes(&self) -> Result<&'a [u8]> {
        match self {
            Value::Bytes(b) => Ok(b),
            _ => bail!("a field that should be a message"),
        }
    }
}

fn varint(bytes: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for (i, &byte) in bytes.iter().take(10).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            *bytes = &bytes[i + 1..];
            return Ok(value);
        }
    }
    bail!("a number that breaks off")
}

fn take<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8]> {
    let size = usize::try_from(varint(bytes)?)?;
    let (value, rest) = bytes.split_at_checked(size).context("a field that breaks off")?;
    *bytes = rest;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    /// A field with a whole number, a decimal one or a message, or set back to its default.
    fn int(field: u64, v: i64) -> Vec<u8> {
        let mut out = Vec::new();
        number(field << 3, &mut out);
        number(v as u64, &mut out);
        out
    }

    fn float(field: u64, v: f32) -> Vec<u8> {
        let mut out = Vec::new();
        number(field << 3 | 5, &mut out);
        out.extend(v.to_le_bytes());
        out
    }

    fn message(field: u64, parts: &[Vec<u8>]) -> Vec<u8> {
        let (body, mut out) = (parts.concat(), Vec::new());
        number(field << 3 | 2, &mut out);
        number(body.len() as u64, &mut out);
        out.extend(body);
        out
    }

    fn default(field: u64) -> Vec<u8> {
        let mut out = Vec::new();
        number(field << 3 | 7, &mut out);
        out
    }

    /// A demo of one packet per message, each with the commands of slot 3.
    fn demo(commands: &[(u64, Vec<u8>)]) -> Vec<u8> {
        let mut out = b"PBDEMS2\0".to_vec();
        out.resize(HEADER, 0);
        for (i, (field, bytes)) in commands.iter().enumerate() {
            let mut envelope = message(*field, std::slice::from_ref(bytes));
            envelope.extend([int(2, 100 + i as i64), int(3, 3)].concat());
            let commands = message(1, &[envelope]);
            // The message type takes 6 bits (4 low ones, and 4 more follow) and its size the next 8 each.
            let mut bits: Vec<bool> = Vec::new();
            let mut put = |v: u64, n: usize| bits.extend((0..n).map(|b| v >> b & 1 == 1));
            put(76 & 15 | 1 << 4, 6);
            put(76 >> 4, 4);
            let mut size = Vec::new();
            number(commands.len() as u64, &mut size);
            size.iter().chain(&commands).for_each(|b| put((*b).into(), 8));
            put(0, 8);
            let data = bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |byte, (b, on)| byte | u8::from(*on) << b)).collect();
            let body = message(3, &[data]);
            number(Dem::DemPacket as u64, &mut out);
            number(10 + i as u64, &mut out);
            number(body.len() as u64, &mut out);
            out.extend(body);
        }
        out.extend([0, 0, 0]);
        out
    }

    const FULL: u64 = 1;
    const CHANGES: u64 = 6;

    fn whole() -> Vec<u8> {
        let step = message(18, &[int(1, button::LEFT as i64), int(2, 1), float(3, 0.25)]);
        let base = [int(2, 7), message(3, &[int(1, 513), int(2, 512)]), message(4, &[float(1, 1.5), float(2, 90.0)]), int(11, -4), int(12, 9), step];
        [message(1, &base), message(2, &[message(2, &[float(2, 89.0)]), float(7, 0.5)])].concat()
    }

    #[test]
    fn changes_build_on_the_command_before() {
        let changes = [message(1, &[int(2, 8), message(4, &[float(2, 91.0)]), int(11, -6), default(12)])].concat();
        let seats = read_bytes(&demo(&[(FULL, whole()), (CHANGES, changes)])).unwrap();
        assert_eq!((seats.len(), seats[0].slot, seats[0].unread), (1, 3, 0));
        let [a, b] = seats[0].commands[..] else { panic!("two commands") };
        assert_eq!((a.tick, a.number, a.pitch, a.yaw, a.mouse_dx, a.mouse_dy), (10, 100, 1.5, 90.0, -4, 9));
        assert_eq!((a.buttons, a.attack), ([513, 512, 0], -1));
        assert_eq!((b.tick, b.client_tick, b.pitch, b.yaw, b.mouse_dx, b.mouse_dy), (11, 8, 1.5, 91.0, -6, 0));
        assert_eq!(b.buttons, a.buttons, "what isn't named stays");
        let step = Step { button: button::LEFT, pressed: true, when: 0.25, ..Default::default() };
        assert_eq!((seats[0].steps(&a), seats[0].steps(&b)), (&[step][..], &[step][..]));
        assert_eq!(seats[0].moments(&a), [Moment { yaw: 89.0, player_fraction: 0.5, ..Default::default() }]);
    }

    #[test]
    fn a_list_is_cleared_or_changed_by_element() {
        let list = |parts: &[u8]| message(1, &[message(18, &[parts.to_vec()])]);
        // Two elements, the second one changed: button 1024 at half a tick.
        let two = [default(2), message(1, &[int(1, 1024), float(3, 0.5)])].concat();
        let commands = [(FULL, whole()), (CHANGES, list(&two)), (CHANGES, message(1, &[default(18)])), (CHANGES, list(&default(1)))];
        let seats = read_bytes(&demo(&commands)).unwrap();
        let steps: Vec<Vec<(u64, f32)>> = seats[0].commands.iter().map(|c| seats[0].steps(c).iter().map(|s| (s.button, s.when)).collect()).collect();
        assert_eq!(steps, [vec![(512, 0.25)], vec![(512, 0.25), (1024, 0.5)], vec![], vec![(0, 0.0)]]);
    }

    #[test]
    fn a_broken_command_changes_nothing() {
        let broken = message(1, &[int(11, 50), vec![11 << 3]]);
        let after = message(1, &[int(12, 1)]);
        let seats = read_bytes(&demo(&[(CHANGES, after.clone()), (FULL, whole()), (CHANGES, broken), (CHANGES, after)])).unwrap();
        assert_eq!((seats[0].unread, seats[0].commands.len()), (2, 2), "one before any full command, one broken");
        assert_eq!((seats[0].commands[1].mouse_dx, seats[0].commands[1].mouse_dy), (-4, 1));
    }

    #[test]
    fn a_demo_without_commands_has_no_seats() {
        assert!(read_bytes(&demo(&[])).unwrap().is_empty());
        assert!(read_bytes(b"not a demo at all").is_err());
    }
}
