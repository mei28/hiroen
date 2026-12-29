//! Draws the top page, or the list of keys over it.

use std::slice;

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};

use crate::{
    app::{Footer, View},
    rows::{Row, Span},
    text,
    theme::{Role, Theme, Tint},
};

/// Free columns at both sides. The first one holds the bar of the selected row.
const MARGIN: u16 = 2;

/// Below these heights the rules, then the header and the footer, make room for rows.
const HEIGHT_FOR_RULES: u16 = 8;
const HEIGHT_FOR_HEADER: u16 = 3;

struct Areas {
    header: Rect,
    rules: [Rect; 2],
    body: Rect,
    footer: Rect,
}

fn areas(area: Rect) -> Areas {
    let line = u16::from(area.height >= HEIGHT_FOR_HEADER);
    let rule = u16::from(area.height >= HEIGHT_FOR_RULES);
    let frame = line + rule;
    let at = |y, height| Rect { y, height, ..area };
    Areas {
        header: at(area.y, line),
        rules: [at(area.y + line, rule), at(area.bottom() - frame, rule)],
        body: at(area.y + frame, area.height - 2 * frame),
        footer: at(area.bottom() - line, line),
    }
}

/// The part of the screen that holds the rows.
pub fn body(area: Rect) -> Rect {
    areas(area).body
}

pub fn draw(buffer: &mut Buffer, view: &View, theme: &Theme) {
    let areas = areas(buffer.area);
    let mut canvas = Canvas { buffer, theme };
    canvas.header(areas.header, view);
    for rule in areas.rules {
        canvas.rule(rule);
    }
    let mut body = areas.body;
    if let Some(text) = view.search {
        let [line, rest] = first_line(body);
        let line = within_margins(line);
        let mark = Span::new(Role::Bar, "▏");
        let spans = [typed(text, line.width).as_slice(), &[mark]].concat();
        canvas.put(line, &spans, None);
        body = rest;
    }
    let rows = view.rows.iter().enumerate().skip(view.top);
    for (line, (index, row)) in body.rows().zip(rows) {
        canvas.row(line, row, view.selected == Some(index));
    }
    canvas.footer(areas.footer, view, body.height);
}

/// Where the text of a search ends. A terminal shows there what an input method is composing.
pub fn cursor(area: Rect, view: &View) -> Option<Position> {
    let text = view.search?;
    let [line, _] = first_line(body(area));
    let line = within_margins(line);
    if line.is_empty() {
        return None;
    }
    let spans = typed(text, line.width);
    let width: usize = spans.iter().map(|span| text::width(span.text())).sum();
    let last = line.right() - 1;
    let end = usize::from(line.x) + width;
    Some(Position::new(
        u16::try_from(end).map_or(last, |end| end.min(last)),
        line.y,
    ))
}

/// The slash and what is typed after it, in all but the last of `width` columns. Of a longer text
/// the end shows, where a person types.
fn typed(text: &str, width: u16) -> [Span; 2] {
    let room = usize::from(width).saturating_sub(2);
    let text = text::clean(text);
    let (dots, end) = if text::width(&text) > room {
        ("…", text::suffix(&text, room.saturating_sub(1)))
    } else {
        ("", text.as_str())
    };
    [
        Span::new(Role::Dim, format!("/{dots}")),
        Span::new(Role::Plain, end),
    ]
}

/// The first line of `area` and what is below it. Without a line both are empty.
fn first_line(area: Rect) -> [Rect; 2] {
    let height = area.height.min(1);
    let line = Rect { height, ..area };
    let rest = Rect {
        y: area.y + height,
        height: area.height - height,
        ..area
    };
    [line, rest]
}

struct Canvas<'a> {
    buffer: &'a mut Buffer,
    theme: &'a Theme,
}

impl Canvas<'_> {
    fn header(&mut self, area: Rect, view: &View) {
        let mut spans = if view.nested {
            vec![Span::new(Role::Dim, format!("{} › ", view.repository))]
        } else {
            vec![
                Span::new(Role::Strong, view.repository),
                Span::new(Role::Plain, "  "),
            ]
        };
        spans.extend_from_slice(view.header);
        self.put(within_margins(area), &spans, None);
    }

    fn rule(&mut self, area: Rect) {
        let line = Span::new(Role::Frame, "─".repeat(usize::from(area.width)));
        self.put(area, &[line], None);
    }

    fn row(&mut self, area: Rect, row: &Row, selected: bool) {
        self.buffer
            .set_style(area, self.theme.row(row.tint, selected));
        self.put_both(within_margins(area), &row.left, &row.right, row.tint);
        if !selected {
            return;
        }
        if row.tint.is_some() {
            let number = Rect {
                width: area.width.min(MARGIN + number_width(row)),
                ..area
            };
            self.buffer.set_style(number, self.theme.selected_number());
        }
        self.put(area, &[Span::new(Role::Bar, "▎")], None);
    }

    fn footer(&mut self, area: Rect, view: &View, height: u16) {
        let shown = view.top + usize::from(height);
        let share = if view.rows.len() > usize::from(height) {
            let percent = 100.0 * shown.min(view.rows.len()) as f64 / view.rows.len() as f64;
            vec![Span::new(Role::Dim, format!("{}%", percent.round()))]
        } else {
            vec![]
        };
        let message = match view.footer {
            Footer::Hints(keys) => &Span::new(Role::Dim, keys),
            Footer::Message(span) => span,
        };
        let area = within_margins(area);
        self.put_both(area, slice::from_ref(message), &share, None);
    }

    /// `right` keeps its place at the edge. `left` gets what remains, two columns apart.
    fn put_both(&mut self, area: Rect, left: &[Span], right: &[Span], tint: Option<Tint>) {
        let wanted: usize = right.iter().map(|span| text::width(span.text())).sum();
        let right_width = u16::try_from(wanted).map_or(area.width, |wanted| wanted.min(area.width));
        let gap = if right_width == 0 { 0 } else { 2 };
        let left_area = Rect {
            width: area.width.saturating_sub(right_width + gap),
            ..area
        };
        let right_area = Rect {
            x: area.right() - right_width,
            width: right_width,
            ..area
        };
        self.put(left_area, left, tint);
        self.put(right_area, right, tint);
    }

    /// Writes `spans` into the first line of `area`, and "…" where they do not fit.
    fn put(&mut self, area: Rect, spans: &[Span], tint: Option<Tint>) {
        if area.is_empty() {
            return;
        }
        let width = usize::from(area.width);
        let fits = |room| {
            let mut left = room;
            spans.iter().all(|span| {
                let (start, used) = text::prefix(span.text(), left);
                left -= used;
                start.len() == span.text().len()
            })
        };
        let is_cut = !fits(width);
        let mut room = if is_cut { width - 1 } else { width };
        let mut x = area.x;
        for span in spans {
            let mut style = self.theme.text(span.role);
            if let (true, Some(tint)) = (span.changed, tint) {
                style = style.patch(self.theme.changed_words(tint));
            }
            let (start, used) = text::prefix(span.text(), room);
            self.buffer.set_stringn(x, area.y, start, used, style);
            x += used as u16;
            room -= used;
            if start.len() < span.text().len() {
                break;
            }
        }
        if is_cut {
            let style = self.theme.text(Role::Dim);
            self.buffer.set_stringn(x, area.y, "…", 1, style);
        }
    }
}

fn number_width(row: &Row) -> u16 {
    let number = row.left.iter().find(|span| span.role == Role::LineNumber);
    number.map_or(0, |span| text::width(span.text()) as u16)
}

fn within_margins(area: Rect) -> Rect {
    Rect {
        x: area.x + MARGIN.min(area.width),
        width: area.width.saturating_sub(2 * MARGIN),
        ..area
    }
}
