//! The layout for a desktop's screen, in pixels of a picture 1920 wide and
//! 1080 high: a broadcast's, slim and at the edges, with the middle left to
//! the picture.

use cs2_analysis::replay::Side;

use super::canvas::{ACCENT, Canvas, Face, INK, PAPER, RED, Words, between, ease, shown};
use super::captions::Caption;
use super::{Board, Notice, Page, Swing, Title, ink_of};

const MIDDLE: f32 = 960.0;
/// How far everything keeps from the sides, about a TV's title-safe area.
const SIDE: f32 = 64.0;
const RIGHT: f32 = 1920.0 - SIDE;
/// The strip with the score.
const TOP: f32 = 24.0;
const STRIP: f32 = 54.0;
/// From its middle to its ends.
const HALF: f32 = 340.0;
const CAPTION_Y: f32 = 974.0;
/// Words that are still to be said.
const LATER: [u8; 3] = [184, 184, 186];

pub fn lay_out(canvas: &mut Canvas, page: &Page) {
    if let Some(title) = page.title {
        draw_title(canvas, title, page.second);
    }
    if let Some(board) = &page.board {
        strip(canvas, board);
        match page.swing {
            Some(swing) => draw_swing(canvas, swing, page.second),
            None if board.quiet => {}
            None => tab(canvas, board),
        }
    }
    let from = page.notices.len().saturating_sub(5);
    for (i, notice) in page.notices[from..].iter().enumerate() {
        death(canvas, notice, i, page.second);
    }
    if let Some(caption) = page.words {
        draw_caption(canvas, caption, page.second);
    }
    if let Some(since) = page.credit {
        credit(canvas, since);
    }
}

/// Teams, who is alive, rounds won, and the clock; the win chance runs along
/// its lower edge.
fn strip(canvas: &mut Canvas, board: &Board) {
    let (bottom, alpha) = (TOP + STRIP, board.alpha);
    let y = TOP + STRIP / 2.0;
    canvas.slab([MIDDLE - HALF, TOP, MIDDLE + HALF, bottom], 7.0, INK, 0.86 * alpha);
    let mine = board.side.unwrap_or(Side::T);
    for (side, there, won, way) in [(mine, board.own, board.score[0], -1.0), (mine.other(), board.enemies, board.score[1], 1.0)] {
        let ink = ink_of(side);
        let across = |from: f32, to: f32| if way < 0.0 { [MIDDLE - to, MIDDLE - from] } else { [MIDDLE + from, MIDDLE + to] };
        let [x0, x1] = across(66.0, 120.0);
        canvas.slab([x0, TOP, x1, bottom], 0.5, ink, alpha);
        canvas.centred(Words::new(&won.to_string(), Face::Heavy, 43.0, INK).alpha(alpha), (x0 + x1) / 2.0, y);
        for i in 0..there.max(board.team) {
            let [x0, x1] = across(136.0 + 14.0 * i as f32, 144.0 + 14.0 * i as f32);
            let (tall, clear) = if i < there { (13.0, 1.0) } else { (3.0, 0.4) };
            canvas.slab([x0, y - tall, x1, y + tall], 2.0, ink, clear * alpha);
        }
        let name = Words::new(if way < 0.0 { "YOUR TEAM" } else { "ENEMIES" }, Face::Plain, 28.0, PAPER).alpha(0.9 * alpha);
        let [x0, x1] = across(HALF - 18.0 - canvas.width(name), HALF - 18.0);
        canvas.text(name, x0.min(x1), y);
    }
    let ink = if board.on_bomb { RED } else { PAPER };
    canvas.centred(Words::new(&board.clock, Face::Heavy, 46.0, ink).alpha(alpha), MIDDLE, y);
    if board.quiet {
        return;
    }
    let end = MIDDLE - HALF + 2.0 * HALF * board.bar.clamp(0.01, 1.0);
    canvas.slab([MIDDLE - HALF, bottom + 3.0, MIDDLE + HALF, bottom + 9.0], 2.0, INK, 0.86 * alpha);
    canvas.slab([MIDDLE - HALF, bottom + 3.0, end, bottom + 9.0], 2.0, if board.bar < 0.35 { RED } else { ACCENT }, alpha);
}

/// The chance in words, hanging from the strip.
fn tab(canvas: &mut Canvas, board: &Board) {
    let text = board.verdict();
    let words = Words::new(&text, Face::Heavy, 28.0, PAPER).alpha(board.alpha);
    let (top, half) = (TOP + STRIP + 12.0, 84.0);
    canvas.slab([MIDDLE - half, top, MIDDLE + half, top + 34.0], 6.0, INK, 0.86 * board.alpha);
    canvas.centred(words, MIDDLE, top + 17.0);
}

/// "CHANCE TO WIN 81% → 24%" in the tab's place: the second number comes when
/// it is said.
fn draw_swing(canvas: &mut Canvas, swing: &Swing, second: f32) {
    let [start, turn, end] = swing.times;
    let alpha = shown(second, start, end);
    let open = ease(second - start, 0.25);
    let name = Words::new("CHANCE TO WIN", Face::Plain, 28.0, PAPER).alpha(alpha * 0.9 * open);
    let before = Words::new(&swing.before, Face::Heavy, 46.0, PAPER).alpha(alpha * open);
    let after = Words::new(&swing.after, Face::Heavy, 60.0, PAPER).alpha(alpha);
    let widths = [name, before, after].map(|w| canvas.width(w));
    let (arrow, gap) = (40.0, 20.0);
    // The box grows for the second number when that comes.
    let grown = ease(second - turn + 0.15, 0.25);
    let whole = widths[0] + gap + widths[1] + (gap + arrow + gap + 16.0 + widths[2]) * grown;
    let (top, high) = (TOP + STRIP + 12.0, 64.0);
    let (half, y) = ((whole / 2.0 + 14.0) * (0.4 + 0.6 * open), top + high / 2.0);
    canvas.slab([MIDDLE - half, top, MIDDLE + half, top + high], 8.0, INK, 0.9 * alpha);
    let mut x = MIDDLE - whole / 2.0;
    x += canvas.text(name, x, y) + gap;
    x += canvas.text(before, x, y) + gap;
    if grown > 0.0 {
        canvas.arrow([x, y], arrow * grown, 5.0, alpha * grown);
    }
    x += arrow + gap + 6.0;
    if second >= turn {
        let area = [x - 10.0, y - 25.0, x + widths[2] + 11.0, y + 25.0];
        canvas.marked(after, [x, y], area, ease(second - turn, 0.2), swing.ink());
    }
}

fn death(canvas: &mut Canvas, notice: &Notice, row: usize, second: f32) {
    let y = TOP + 21.0 + 50.0 * row as f32;
    let size = [30.0, 26.0];
    let width = notice.width(canvas, size);
    let x = RIGHT - width + 20.0 * (1.0 - ease(second - notice.second, 0.2));
    notice.draw(canvas, [x, y], width, 42.0, size, second);
}

/// Low on the left, over a shade that comes and goes with it.
fn draw_title(canvas: &mut Canvas, title: &Title, second: f32) {
    let [start, end] = title.times;
    let alpha = shown(second, start - 0.12, end);
    canvas.shade(1000.0, 0.62 * alpha);
    let (x, size) = (SIDE + 32.0, 108.0);
    let bottom = 800.0;
    let first = bottom - size * 0.92;
    let since = second - start;
    canvas.slab([x, first - 150.0, x + 6.0, first - 118.0], 1.0, title.ink(), alpha);
    canvas.text(Words::new(&title.small, Face::Plain, 38.0, PAPER).alpha(alpha), x + 20.0, first - 134.0);
    for (i, row) in title.rows.iter().enumerate() {
        let since = since - 0.1 * i as f32;
        let y = first + size * 0.92 * i as f32 - 40.0;
        let words = Words::new(row, Face::Heavy, size, PAPER).alpha(alpha * ease(since, 0.15));
        let x = x - 30.0 * (1.0 - ease(since, 0.3));
        if i == 1 {
            let (width, high) = (canvas.width(words), size * 0.42);
            let area = [x - 4.0, y - high, x + width + 14.0, y + high];
            canvas.marked(words, [x + 4.0, y], area, ease(since, 0.3), title.ink());
        } else {
            canvas.text(words, x, y);
        }
    }
}

/// One row, as subtitles are: what is said is bright, and the word that
/// matters gets a line under it.
fn draw_caption(canvas: &mut Canvas, caption: &Caption, second: f32) {
    let size = 60.0;
    let space = 14.0;
    let words = |text| Words::new(text, Face::Heavy, size, PAPER);
    let row = || caption.rows.iter().flatten();
    let whole = row().map(|w| canvas.width(words(&w.text)) + space).sum::<f32>() - space;
    let alpha = ease(second - caption.start, 0.1);
    let mut x = MIDDLE - whole / 2.0;
    for word in row() {
        let since = second - word.start;
        let said = ease(since, 0.12);
        let full = canvas.width(words(&word.text));
        let ink = if word.key && since >= 0.0 { ACCENT } else { PAPER };
        let ink = between(LATER, ink, said);
        if word.key && since >= 0.0 {
            canvas.underline([x, CAPTION_Y + 33.0], full * ease(since, 0.25), ACCENT, alpha);
        }
        canvas.text(Words::new(&word.text, Face::Heavy, size, ink).outlined(3.0).alpha(alpha), x, CAPTION_Y);
        x += full + space;
    }
}

/// At the very end, where the score was.
fn credit(canvas: &mut Canvas, since: f32) {
    let alpha = ease(since, 0.4);
    let (made, name) = (Words::new("Made with", Face::Plain, 32.0, PAPER).outlined(2.0), Words::new("PremTrackBtw", Face::Heavy, 36.0, PAPER).outlined(2.0));
    let width = canvas.width(made) + 10.0 + canvas.width(name);
    let x = MIDDLE - width / 2.0;
    let after = x + canvas.text(made.alpha(alpha * 0.9), x, 56.0) + 10.0;
    canvas.text(name.alpha(alpha), after, 56.0);
}
