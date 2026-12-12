use core::fmt::Write;

use crate::state::menu::{MenuItemTone, MenuScreen};
use crate::ui::paint::{Align, Rect, Run, RunWidths, Surface};
use crate::ui::theme::{Palette, Rgb, SAFE_BOTTOM, SCREEN_W, STATUS_ROW};
use crate::ui::widgets::{Kit, Text, CURSOR_PAD};

/// S1 menu on MAIN: a title row (path, position, back hint) and up to
/// `ROWS` item rows, all inside the label safe band in `MIN_LABEL_FONT`.
/// Every row has one shape: label left, value right, `>` on groups.
pub struct MenuView;

impl MenuView {
    pub const TITLE: Rect = Rect::new(6, STATUS_ROW[0], SCREEN_W - 6, STATUS_ROW[1]);
    pub const ROW_H: i32 = 22;
    pub const ROW_GAP: i32 = 2;
    pub const FIRST_ROW: i32 = 31;
    pub const ROWS: usize = 4;
    const X0: i32 = 6;
    const X1: i32 = SCREEN_W - 6;
    pub const BACK_HINT: &'static str = "HOLD=BACK";

    pub fn row_rect(row: usize) -> Rect {
        let y = Self::FIRST_ROW + row as i32 * (Self::ROW_H + Self::ROW_GAP);
        Rect::new(Self::X0, y, Self::X1, y + Self::ROW_H)
    }

    /// First item shown so the cursor row stays visible.
    pub fn scroll(cursor: u8, count: usize) -> usize {
        let cursor = cursor as usize;
        if count <= Self::ROWS || cursor < Self::ROWS {
            0
        } else {
            (cursor + 1 - Self::ROWS).min(count - Self::ROWS)
        }
    }

    fn tone(p: &Palette, tone: MenuItemTone) -> Option<Rgb> {
        match tone {
            MenuItemTone::Normal => None,
            MenuItemTone::Warn => Some(p.edit),
            MenuItemTone::Error | MenuItemTone::Bsod => Some(p.over),
        }
    }
}

pub fn render<S: Surface>(s: &mut S, p: &Palette, screen: &MenuScreen) {
    {
        let mut kit = Kit::new(s, p, Rect::SCREEN);
        kit.background();
        let title = MenuView::TITLE;
        kit.well(title, 4.0);
        kit.pen
            .label(title, Align::Left(8), &[Run::caption(screen.title, p.accent)]);
        let mut pos = Text::new();
        if !screen.items.is_empty() {
            write!(pos, "{}/{}", screen.cursor as usize + 1, screen.items.len()).ok();
        }
        let hint = [Run::caption(&pos, p.dim), Run::caption(MenuView::BACK_HINT, p.dim)];
        kit.pen.label(title, Align::Right(8), &hint);
    }

    let first = MenuView::scroll(screen.cursor, screen.items.len());
    for (row, (i, item)) in screen
        .items
        .iter()
        .enumerate()
        .skip(first)
        .take(MenuView::ROWS)
        .enumerate()
    {
        let r = MenuView::row_rect(row);
        let selected = i == screen.cursor as usize;
        {
            let mut kit = Kit::new(s, p, r.grow(CURSOR_PAD));
            kit.pill(r, p.accent, None);
            if selected {
                kit.cursor(r);
            }
        }
        let tone = MenuView::tone(p, item.tone);
        let label_fg = tone.unwrap_or(if selected { p.text } else { p.dim });
        let value_fg = tone.unwrap_or(p.text);
        let mut kit = Kit::new(s, p, r.grow(-2));
        if item.label.is_empty() {
            // A glyph mask holds 128 px, so a long line goes out in 14-char pieces.
            const CHUNK: usize = 14;
            let mut rest = item.value.as_str();
            let mut x = r.x0 + 8;
            while !rest.is_empty() {
                let cut = rest.char_indices().nth(CHUNK).map_or(rest.len(), |(i, _)| i);
                let (piece, tail) = rest.split_at(cut);
                rest = tail;
                let run = [Run::caption(piece, value_fg)];
                kit.pen
                    .label(Rect::new(x, r.y0, r.x1, r.y1), Align::Left(0), &run);
                x += RunWidths::total(&run);
            }
            continue;
        }
        let label = [Run::caption(item.label, label_fg)];
        kit.pen.label(r, Align::Left(8), &label);
        let mut right: heapless::Vec<Run, 2> = heapless::Vec::new();
        if !item.value.is_empty() {
            right.push(Run::caption(&item.value, value_fg)).ok();
        }
        if item.is_submenu {
            right.push(Run::caption(">", p.accent)).ok();
        }
        let fits = 8 + RunWidths::total(&label) + 2 * RunWidths::GAP + RunWidths::total(&right) + 8
            <= r.w();
        if !right.is_empty() && fits {
            kit.pen.label(r, Align::Right(8), &right);
        }
    }
    debug_assert!(MenuView::row_rect(MenuView::ROWS - 1).y1 + CURSOR_PAD <= SAFE_BOTTOM);
}
