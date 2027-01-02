//! Draws the top page, or the list of keys over it.

use std::slice;

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};

use crate::{
    app::{Footer, Typed, View},
    rows::{Row, Span},
    text,
    theme::{Role, Theme, Tint},
};

/// Free columns at both sides. The first one holds the bar of the selected row.
const MARGIN: u16 = 2;

/// Below these heights the rules, then the header and the footer, make room for rows.
const HEIGHT_FOR_RULES: u16 = 8;
const HEIGHT_FOR_HEADER: u16 = 3;

/// So many columns are kept free for the text of a search, if the terminal has them.
const ROOM_FOR_TEXT: usize = 20;

/// The name of a page, with the gap behind it, is cut to no less than this. A shorter end of a path
/// says nothing.
const SHORTEST_NAME: usize = 13;

struct Areas {
    header: Rect,
    rules: [Rect; 2],
    body: Rect,
    footer: Rect,
}

/// A search is in the header. Where the terminal is too low for one, it takes the first line of the
/// body, because a person has to see what they type.
fn areas(area: Rect, is_searching: bool) -> Areas {
    let line = u16::from(area.height >= HEIGHT_FOR_HEADER);
    let rule = u16::from(area.height >= HEIGHT_FOR_RULES);
    let header = if is_searching {
        area.height.min(1)
    } else {
        line
    };
    let frame = line + rule;
    let at = |y, height| Rect { y, height, ..area };
    Areas {
        header: at(area.y, header),
        rules: [at(area.y + line, rule), at(area.bottom() - frame, rule)],
        body: at(area.y + header + rule, area.height - header - rule - frame),
        footer: at(area.bottom() - line, line),
    }
}

/// The part of the screen that holds the rows while there is no search. It starts in the first line of
/// the screen only if there is no header.
pub fn body(area: Rect) -> Rect {
    areas(area, false).body
}

pub fn draw(buffer: &mut Buffer, view: &View, theme: &Theme) {
    let areas = areas(buffer.area, view.search.is_some());
    let mut canvas = Canvas { buffer, theme };
    let [upper, lower] = areas.rules;
    if let Some(typed) = &view.search {
        canvas.search(areas.header, view, typed);
        canvas.rule(upper, Role::Bar);
    } else {
        canvas.header(areas.header, view);
        canvas.rule(upper, Role::Frame);
    }
    canvas.rule(lower, Role::Frame);
    let rows = view.rows.iter().enumerate().skip(view.top);
    for (line, (index, row)) in areas.body.rows().zip(rows) {
        canvas.row(line, row, view.selected == Some(index));
    }
    canvas.footer(areas.footer, view, areas.body.height);
}

/// Where the text of a search ends. A terminal shows there what an input method is composing.
pub fn cursor(area: Rect, view: &View) -> Option<Position> {
    let typed = view.search.as_ref()?;
    let line = within_margins(areas(area, true).header);
    if line.is_empty() {
        return None;
    }
    let before = columns(&up_to_cursor(view, typed.text, line.width));
    Some(Position::new(line.x + before as u16, line.y))
}

/// What the header says during a search, up to the cursor: the name of the page, the word and the typed
/// text. Together with the cursor it takes at most `width` columns. In a narrow terminal the name makes
/// room for the text, and then the word does.
fn up_to_cursor(view: &View, text: &str, width: u16) -> Vec<Span> {
    let room = usize::from(width).saturating_sub(1);
    let word = Span::new(Role::Heading, "Search ");
    let mut spans = vec![];
    if let Some(spare) = room.checked_sub(text::width(word.text()) + ROOM_FOR_TEXT) {
        spans = page_name(view, spare);
        spans.push(word);
    }
    let room = room - columns(&spans);
    spans.extend(end_of(Span::new(Role::Strong, text), room));
    spans
}

/// The name of the page with a gap behind it, as far as `room` allows.
fn page_name(view: &View, room: usize) -> Vec<Span> {
    let name = if view.nested {
        let title = view.header.first().map_or("", Span::text);
        Span::new(Role::Dim, format!("{} › {title}   ", view.repository))
    } else {
        Span::new(Role::Strong, format!("{}   ", view.repository))
    };
    if room < SHORTEST_NAME.min(text::width(name.text())) {
        return vec![];
    }
    end_of(name, room)
}

/// The whole span if it fits into `room` columns, or else "…" and its end.
fn end_of(span: Span, room: usize) -> Vec<Span> {
    if text::width(span.text()) <= room {
        return vec![span];
    }
    let Some(room) = room.checked_sub(1) else {
        return vec![];
    };
    let end = text::suffix(span.text(), room);
    vec![Span::new(Role::Dim, "…"), Span::new(span.role, end)]
}

fn columns(spans: &[Span]) -> usize {
    spans.iter().map(|span| text::width(span.text())).sum()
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

    /// The hint and the number of matches show only where they fit beside the rest.
    fn search(&mut self, area: Rect, view: &View, typed: &Typed) {
        let area = within_margins(area);
        let mut left = up_to_cursor(view, typed.text, area.width);
        left.push(Span::new(Role::Bar, "█"));
        let room = usize::from(area.width).saturating_sub(columns(&left));
        let hint = if view.nested {
            " type to search this page"
        } else {
            " type a file, commit, branch or worktree"
        };
        if typed.text.is_empty() && text::width(hint) <= room {
            left.push(Span::new(Role::Dim, hint));
        }
        let matches = typed.matches.map(|matches| match matches {
            1 => "1 match".to_owned(),
            _ => format!("{matches} matches"),
        });
        // Two more columns keep it apart from the cursor.
        let matches = matches.filter(|matches| text::width(matches) + 2 <= room);
        let right = matches.map(|matches| Span::new(Role::Dim, matches));
        self.put_both(area, &left, right.as_slice(), None);
    }

    fn rule(&mut self, area: Rect, role: Role) {
        let line = Span::new(role, "─".repeat(usize::from(area.width)));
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
        let wanted = columns(right);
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
