//! The layout for a phone, in pixels of a picture 1080 wide and 1920 high:
//! large words, all of it clear of what TikTok covers.

use cs2_analysis::replay::Side;

use super::canvas::{ACCENT, Canvas, Face, INK, PAPER, RED, Words, ease, pop, shown};
use super::captions::Caption;
use super::{Board, Notice, Page, Swing, Title, ink_of};

const LEFT: f32 = 60.0;
/// Further right are TikTok's buttons.
const RIGHT: f32 = 950.0;
const MIDDLE: f32 = 540.0;
const CAPTION_Y: f32 = 1370.0;
/// Words that are still to be said.
const LATER: [u8; 3] = [146, 146, 148];

pub fn lay_out(canvas: &mut Canvas, page: &Page) {
    if let Some(board) = &page.board {
        score(canvas, board);
        if !board.quiet {
            chance(canvas, board);
        }
    }
    // The title starts where a third row would be.
    let most = if page.title.is_some() { 2 } else { 4 };
    let from = page.notices.len().saturating_sub(most);
    for (i, notice) in page.notices[from..].iter().enumerate() {
        death(canvas, notice, i, page.second);
    }
    if let Some(swing) = page.swing {
        draw_swing(canvas, swing, page.second);
    }
    if let Some(title) = page.title {
        draw_title(canvas, title, page.second);
    }
    if let Some(caption) = page.words {
        draw_caption(canvas, caption, page.second);
    }
    if let Some(since) = page.credit {
        credit(canvas, since);
    }
}

/// Who is alive, and the clock.
fn score(canvas: &mut Canvas, board: &Board) {
    let (top, bottom, alpha) = (214.0, 296.0, board.alpha);
    canvas.slab([LEFT, top, RIGHT, bottom], 16.0, INK, 0.78 * alpha);
    let (middle, y) = ((LEFT + RIGHT) / 2.0, (top + bottom) / 2.0);
    let mine = board.side.unwrap_or(Side::T);
    for (side, there, way) in [(mine, board.own, -1.0), (mine.other(), board.enemies, 1.0)] {
        for i in 0..there.max(board.team) {
            let x = middle + way * (118.0 + 30.0 * i as f32);
            let (tall, clear) = if i < there { (21.0, 1.0) } else { (7.0, 0.45) };
            canvas.slab([x - 9.0, y - tall, x + 9.0, y + tall], 6.0, ink_of(side), clear * alpha);
        }
        let name = Words::new(if way < 0.0 { "YOUR TEAM" } else { "ENEMIES" }, Face::Plain, 34.0, PAPER).alpha(0.85 * alpha);
        let x = if way < 0.0 { LEFT + 24.0 } else { RIGHT - 24.0 - canvas.width(name) };
        canvas.text(name, x, y);
    }
    let ink = if board.on_bomb { RED } else { PAPER };
    canvas.centred(Words::new(&board.clock, Face::Heavy, 66.0, ink).alpha(alpha), middle, y);
}

fn chance(canvas: &mut Canvas, board: &Board) {
    let (top, bottom, alpha) = (306.0, 324.0, board.alpha);
    let edge = LEFT + (RIGHT - LEFT) * board.bar.clamp(0.02, 1.0);
    canvas.slab([LEFT, top, RIGHT, bottom], 8.0, INK, 0.78 * alpha);
    canvas.slab([LEFT, top, edge, bottom], 8.0, if board.bar < 0.35 { RED } else { ACCENT }, alpha);
    let text = board.verdict();
    let words = Words::new(&text, Face::Heavy, 36.0, PAPER).edged().alpha(alpha);
    let width = canvas.width(words);
    canvas.text(words, (edge - width / 2.0).clamp(LEFT, RIGHT - width), 350.0);
}

fn death(canvas: &mut Canvas, notice: &Notice, row: usize, second: f32) {
    let y = 412.0 + 62.0 * row as f32;
    let x = LEFT - 26.0 * (1.0 - ease(second - notice.second, 0.2));
    let size = [40.0, 34.0];
    let width = notice.width(canvas, size);
    notice.draw(canvas, [x, y], width, 52.0, size, second);
}

fn draw_title(canvas: &mut Canvas, title: &Title, second: f32) {
    let y = 560.0;
    let [start, end] = title.times;
    let alpha = shown(second, start - 0.12, end);
    canvas.text(Words::new(&title.small, Face::Plain, 46.0, PAPER).edged().alpha(alpha), LEFT + 6.0, y);
    for (i, row) in title.rows.iter().enumerate() {
        let since = second - start - 0.1 * i as f32;
        // The longer ones are smaller.
        let size = if title.rows[1].len() > 12 { 112.0 } else { 140.0 };
        let y = y + 100.0 + size * 0.96 * i as f32;
        let words = Words::new(row, Face::Heavy, size, PAPER).edged().alpha(alpha * ease(since, 0.12));
        let x = LEFT + 6.0 - 40.0 * (1.0 - ease(since, 0.25));
        if i == 1 {
            let (width, high) = (canvas.width(words), size * 0.44);
            canvas.marked(words, [x, y], [x - 10.0, y - high, x + width + 14.0, y + high], ease(since, 0.3), title.ink());
        } else {
            canvas.text(words, x, y);
        }
    }
}

fn draw_caption(canvas: &mut Canvas, caption: &Caption, second: f32) {
    let zoom = 0.86 + 0.14 * pop(second - caption.start);
    let row_high = 128.0;
    let first = CAPTION_Y - row_high * (caption.rows.len() - 1) as f32 / 2.0;
    let current = caption.rows.iter().flatten().filter(|w| w.start <= second).map(|w| w.start).fold(0.0, f32::max);
    for (r, row) in caption.rows.iter().enumerate() {
        let size = 134.0;
        let space = 26.0;
        let wide = |canvas: &Canvas, size: f32| {
            row.iter().map(|w| canvas.width(Words::new(&w.text, Face::Heavy, size, PAPER)) + space).sum::<f32>() - space
        };
        // Long words shrink to stay clear of TikTok's buttons.
        let size = size * (800.0 / wide(canvas, size)).min(1.0);
        let whole = wide(canvas, size) * zoom;
        let y = first + row_high * r as f32;
        let mut x = (MIDDLE - whole / 2.0).min(RIGHT - whole);
        for word in row {
            let since = second - word.start;
            let said = since >= 0.0;
            let grow = if said { zoom * (0.94 + 0.06 * pop(since)) } else { zoom * 0.94 };
            let ink = match () {
                _ if !said => LATER,
                _ if word.start == current && !word.key => ACCENT,
                _ => PAPER,
            };
            let words = Words::new(&word.text, Face::Heavy, size, ink).edged().zoom(grow);
            let full = canvas.width(words.zoom(zoom));
            let left = x + (full - canvas.width(words)) / 2.0;
            let high = size * 0.45 * zoom;
            let drawn = if word.key && said { ease(since, 0.1) } else { 0.0 };
            canvas.marked(words, [left, y], [x - 11.0, y - high, x + full + 13.0, y + high], drawn, ACCENT);
            x += full + space * zoom;
        }
    }
}

/// "81% → 24%": the second number comes when it is said.
fn draw_swing(canvas: &mut Canvas, swing: &Swing, second: f32) {
    let [start, turn, end] = swing.times;
    let since = second - start;
    let alpha = shown(second, start, end);
    let zoom = 0.8 + 0.2 * pop(since);
    let left = Words::new(&swing.before, Face::Heavy, 92.0, PAPER).edged().alpha(alpha).zoom(zoom);
    let right = Words::new(&swing.after, Face::Heavy, 150.0, PAPER).edged().alpha(alpha);
    let y = 720.0;
    canvas.text(Words::new("CHANCE TO WIN THE ROUND", Face::Plain, 38.0, PAPER).edged().alpha(alpha), LEFT + 6.0, y - 104.0);
    let x = LEFT + 6.0 + canvas.text(left, LEFT + 6.0, y) + 22.0;
    canvas.arrow([x, y], 62.0 * ease(since, 0.3), 9.0, alpha);
    if second >= turn {
        let (x, width) = (x + 100.0, canvas.width(right));
        canvas.marked(right, [x, y], [x - 14.0, y - 68.0, x + width + 16.0, y + 68.0], ease(second - turn, 0.2), swing.ink());
    }
}

/// Small, at the very end, where the board was.
fn credit(canvas: &mut Canvas, since: f32) {
    let alpha = ease(since, 0.4);
    let (made, name) = (Words::new("Made with", Face::Plain, 40.0, PAPER).edged(), Words::new("PremTrackBtw", Face::Heavy, 44.0, PAPER).edged());
    let width = canvas.width(made) + 12.0 + canvas.width(name);
    let x = MIDDLE - width / 2.0;
    let after = x + canvas.text(made.alpha(alpha * 0.9), x, 262.0) + 12.0;
    canvas.text(name.alpha(alpha), after, 262.0);
}
