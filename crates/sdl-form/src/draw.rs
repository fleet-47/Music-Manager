//! Drawing: a pure function of the description and the input. It returns the rectangles it drew.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect, Size};
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text as Lines};
use ratatui::widgets::{Paragraph, StatefulWidget, Widget, Wrap};
use tui_scrollbar::{ScrollBar, ScrollLengths};
use tui_scrollview::{ScrollView, ScrollViewState, ScrollbarVisibility};

use crate::field::{Choice, Field, Kind};
use crate::rows;
use crate::{Description, Focus, HitMap, Input, Target};

/// Rows of the folder browser's list.
const BROWSER_ROWS: u16 = 10;

/// Rows an open dropdown shows at most.
const DROPDOWN_ROWS: u16 = 8;

/// Columns of a radio option's lead (`(•) `); its label wraps beside it.
const RADIO_LEAD: u16 = 4;

/// The styles a form is drawn in; the screen builds them from its theme. The default is plain.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormStyle {
    /// Title and field labels.
    pub label: Style,
    /// Body text and option labels.
    pub body: Style,
    /// Placeholders, option details, notes, counts and the summary.
    pub secondary: Style,
    /// The focus marker and the highlighted row's marker.
    pub emphasis: Style,
    /// The focused field's label.
    pub focus: Style,
    /// The button with the focus: filled, so it cannot be missed.
    pub button: Style,
    /// The highlighted row's background.
    pub selected: Style,
    /// Flagged parts of an option's label.
    pub flagged: Style,
    /// The message under a field whose value is not acceptable, and what is missing.
    pub error: Style,
}

/// Width the form asks for at least, in columns, before the popup clamps it.
const WIDTH: u16 = 64;

/// The size the form wants: its width (at least [`WIDTH`], or two thirds of `max_width` on a
/// wide terminal, never more than `max_width`) and the height of everything it draws. The title
/// is the frame's, not the form's.
#[must_use]
pub fn size(description: &Description, input: &Input, max_width: u16) -> Size {
    let width = WIDTH
        .max(max_width.saturating_mul(2).saturating_div(3))
        .min(max_width);
    let height = if input.browser.is_some() {
        BROWSER_ROWS.saturating_add(3)
    } else {
        body_height(description, input, width).saturating_add(foot_height(
            description,
            input,
            width,
        ))
    };
    Size::new(width, height)
}

/// `description` with its tick lists and lists given the rows `area` has to spare beyond what
/// [`size`] asks for, shared evenly between them; with none to spare it is as it was.
#[must_use]
pub fn fit_lists(description: Description, input: &Input, area: Size) -> Description {
    let lists = description
        .fields
        .iter()
        .filter(|field| matches!(field.kind, Kind::Ticks | Kind::List))
        .count();
    let Some(lists) = u16::try_from(lists).ok().filter(|lists| *lists > 0) else {
        return description;
    };
    let wanted = size(&description, input, area.width).height;
    let each = area
        .height
        .saturating_sub(wanted)
        .checked_div(lists)
        .unwrap_or(0);
    let rows = description.list_rows.saturating_add(each);
    description.list_rows(rows)
}

/// The notes, wrapped to the width they are drawn at.
fn notes<'a>(description: &'a Description, style: &FormStyle) -> Paragraph<'a> {
    let lines: Vec<Line<'a>> = description
        .notes
        .iter()
        .map(|note| Line::styled(note.as_str(), style.secondary))
        .collect();
    Paragraph::new(Lines::from(lines)).wrap(Wrap { trim: true })
}

/// `text` wrapped at the width it is drawn at: the summary, what is missing and the notes wrap
/// and are never cut off.
fn wrapped<'a>(text: impl Into<Line<'a>>) -> Paragraph<'a> {
    Paragraph::new(text.into()).wrap(Wrap { trim: true })
}

/// Rows `text` takes wrapped at `width` (at least one).
fn wrapped_rows(text: &str, width: u16) -> u16 {
    u16::try_from(wrapped(text).line_count(width.max(1)))
        .unwrap_or(u16::MAX)
        .max(1)
}

/// The summary or busy line as drawn: the spinner frame first while busy.
fn status_line<'a>(description: &'a Description, input: &Input, style: &FormStyle) -> Line<'a> {
    match (&description.busy, &description.summary) {
        (Some(busy), _) => Line::from(vec![
            Span::styled(format!("{} ", crate::spinner(input.spin)), style.emphasis),
            Span::styled(busy.as_str(), style.secondary),
        ]),
        (None, Some(summary)) => Line::styled(summary.as_str(), style.body),
        (None, None) => Line::default(),
    }
}

/// Rows of the part above the buttons' rows: the notes wrapped at `width`, then the fields.
fn body_height(description: &Description, input: &Input, width: u16) -> u16 {
    let notes = if description.notes.is_empty() {
        0
    } else {
        u16::try_from(notes(description, &FormStyle::default()).line_count(width))
            .unwrap_or(u16::MAX)
    };
    description
        .fields
        .iter()
        .map(|field| field_height(field, input, width, description.list_rows))
        .fold(notes, u16::saturating_add)
}

/// Rows of the part that never scrolls at `width`: the summary (at least one row, kept so the
/// form does not jump when a summary arrives), what is missing, each wrapped, and the buttons.
fn foot_height(description: &Description, input: &Input, width: u16) -> u16 {
    let status = u16::try_from(
        wrapped(status_line(description, input, &FormStyle::default())).line_count(width.max(1)),
    )
    .unwrap_or(u16::MAX)
    .max(1);
    description
        .missing
        .iter()
        .map(|missing| wrapped_rows(&format!("· {missing}"), width))
        .fold(status, u16::saturating_add)
        .saturating_add(1)
}

/// Rows a field takes at `width`: its label row, its value row, then its message wrapped; a list
/// shows `list_rows` rows.
fn field_height(field: &Field, input: &Input, width: u16, list_rows: u16) -> u16 {
    let message = field
        .message
        .as_ref()
        .map_or(0, |text| wrapped_rows(text, width.saturating_sub(2)));
    let body = match field.kind {
        Kind::Ticks | Kind::List => list_rows.saturating_add(2),
        Kind::Dropdown if input.open == Some(field.key) => open_rows(field),
        Kind::Toggle | Kind::Dropdown => 0,
        Kind::Radio => radio_rows(field, width.saturating_sub(2)),
        _ => 1_u16.saturating_add(message),
    };
    1_u16.saturating_add(body)
}

/// Draw `description` with `input` into `area` of `buf`, and return what was drawn where.
///
/// The summary, what is missing and the buttons are always drawn; the title is left to the
/// frame around the form. When `area` is
/// shorter than [`size`] asks for, the notes and fields between them scroll (`tui-scrollview`,
/// with a `tui-scrollbar`) so that the focused field is in view.
#[must_use]
pub fn render(
    description: &Description,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
) -> HitMap<Target> {
    let mut hits = HitMap::new();
    if area.is_empty() {
        return hits;
    }
    if let Some((_, browser)) = &input.browser {
        draw_browser(browser, area, buf, style, &mut hits);
        return hits;
    }
    let top = area.y;
    let foot_rows = foot_height(description, input, area.width).min(area.height);
    let foot = Rect::new(
        area.x,
        area.bottom().saturating_sub(foot_rows),
        area.width,
        foot_rows,
    );
    let room = Rect::new(area.x, top, area.width, foot.y.saturating_sub(top));
    if body_height(description, input, room.width) <= room.height {
        draw_body(description, input, room, buf, style, &mut hits);
    } else if !room.is_empty() {
        let width = room.width.saturating_sub(1);
        let full = body_height(description, input, width);
        let mut view = ScrollView::new(Size::new(width, full))
            .scrollbars_visibility(ScrollbarVisibility::Never);
        let mut inner = HitMap::new();
        draw_body(
            description,
            input,
            Rect::new(0, 0, width, full),
            view.buf_mut(),
            style,
            &mut inner,
        );
        let offset = focus_offset(&input.focus(description), &inner, room.height);
        let mut state = ScrollViewState::with_offset(Position::new(0, offset));
        view.render(
            Rect::new(room.x, room.y, width, room.height),
            buf,
            &mut state,
        );
        let bar = ScrollBar::vertical(ScrollLengths {
            content_len: usize::from(full),
            viewport_len: usize::from(room.height),
        })
        .offset(usize::from(offset));
        (&bar).render(
            Rect::new(room.x.saturating_add(width), room.y, 1, room.height),
            buf,
        );
        hits.append_scrolled(inner, offset, Rect::new(room.x, room.y, width, room.height));
    }
    draw_foot(description, input, foot, buf, style, &mut hits);
    hits
}

/// The first content row shown so that the focused stop is in view (its top, when it is taller
/// than the view). With the focus on a button, the top.
fn focus_offset(focus: &Focus, hits: &HitMap<Target>, rows: u16) -> u16 {
    let target = match focus {
        Focus::Field(key) => Target::Field(key),
        Focus::Browse(key) => Target::Browse(key),
        Focus::Primary | Focus::Cancel => return 0,
    };
    hits.area_of(&target)
        .map_or(0, |rect| rect.bottom().saturating_sub(rows).min(rect.y))
}

/// The notes, then the fields, from the top of `area`.
fn draw_body(
    description: &Description,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    let mut y = area.y;
    let bottom = area.bottom();
    if !description.notes.is_empty() {
        let paragraph = notes(description, style);
        let rows = u16::try_from(paragraph.line_count(area.width))
            .unwrap_or(u16::MAX)
            .min(bottom.saturating_sub(y));
        paragraph.render(Rect::new(area.x, y, area.width, rows), buf);
        y = y.saturating_add(rows);
    }
    for field in &description.fields {
        let height = field_height(field, input, area.width, description.list_rows)
            .min(bottom.saturating_sub(y));
        let whole = Rect::new(area.x, y, area.width, height);
        hits.push(whole, Target::Field(field.key));
        draw_field(field, description, input, whole, buf, style, hits);
        y = y.saturating_add(height);
    }
}

/// The summary (or the busy line), what is missing, and the buttons, from the top of `area`.
fn draw_foot(
    description: &Description,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    if area.is_empty() {
        return;
    }
    // The buttons keep the last row; the wrapped lines above take what is left.
    let buttons = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    let mut y = area.y;
    let bottom = buttons.y;
    let mut put = |paragraph: Paragraph<'_>, buf: &mut Buffer| {
        let rows = u16::try_from(paragraph.line_count(area.width.max(1)))
            .unwrap_or(u16::MAX)
            .max(1)
            .min(bottom.saturating_sub(y));
        if rows > 0 {
            paragraph.render(Rect::new(area.x, y, area.width, rows), buf);
            y = y.saturating_add(rows);
        }
    };
    put(wrapped(status_line(description, input, style)), buf);
    for missing in &description.missing {
        put(
            wrapped(Line::styled(format!("· {missing}"), style.error)),
            buf,
        );
    }
    draw_buttons(description, input, buttons, buf, style, hits);
}

fn draw_field(
    field: &Field,
    description: &Description,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    let label_row = Rect::new(area.x, area.y, area.width, 1);
    let focused = input.focus(description) == Focus::Field(field.key);
    let mut label = vec![
        if focused {
            Span::styled("› ", style.emphasis)
        } else {
            Span::raw("  ")
        },
        Span::styled(
            field.label.as_str(),
            if focused { style.focus } else { style.label },
        ),
    ];
    if field.kind == Kind::Toggle {
        let on = if input.flag(field.key) { "on" } else { "off" };
        label.push(Span::styled(format!("  [{on}]"), style.emphasis));
    }
    if field.kind == Kind::Dropdown {
        let shown = input
            .chosen(field.key)
            .and_then(|id| field.options.iter().find(|option| option.id == id))
            .map_or_else(|| "choose…".to_owned(), Choice::label);
        label.push(Span::styled(format!("  {shown} ▾"), style.body));
    }
    Line::from(label).render(label_row, buf);
    let value_row = Rect::new(
        area.x.saturating_add(2),
        area.y.saturating_add(1),
        area.width.saturating_sub(2),
        1,
    );
    if matches!(field.kind, Kind::Ticks | Kind::List) {
        let body = Rect::new(
            value_row.x,
            value_row.y,
            value_row.width,
            area.height.saturating_sub(1),
        );
        draw_rows(field, input, body, buf, style, hits, description.list_rows);
        return;
    }
    match field.kind {
        Kind::Toggle => return,
        Kind::Dropdown => {
            if input.open == Some(field.key) {
                let body = Rect::new(
                    value_row.x,
                    value_row.y,
                    value_row.width,
                    area.height.saturating_sub(1),
                );
                draw_dropdown(field, input, body, buf, style, hits);
            }
            return;
        }
        Kind::Radio => {
            let body = Rect::new(
                value_row.x,
                value_row.y,
                value_row.width,
                area.height.saturating_sub(1),
            );
            draw_radio(field, input, body, buf, style, hits);
            return;
        }
        _ => {}
    }
    let mut text_row = value_row;
    if field.kind == Kind::Folder {
        let browse_width = 10.min(value_row.width);
        text_row.width = value_row
            .width
            .saturating_sub(browse_width.saturating_add(1));
        let browse = Rect::new(
            value_row.right().saturating_sub(browse_width),
            value_row.y,
            browse_width,
            1,
        );
        let at = input.focus(description) == Focus::Browse(field.key);
        Line::styled(" Browse… ", if at { style.button } else { style.emphasis })
            .render(browse, buf);
        hits.push(browse, Target::Browse(field.key));
    }
    draw_text(field, input, text_row, focused, buf, style);
    if let Some(message) = &field.message {
        let below = Rect::new(
            value_row.x,
            value_row.y.saturating_add(1),
            value_row.width,
            area.height.saturating_sub(2),
        );
        if !below.is_empty() {
            wrapped(Line::styled(message.as_str(), style.error)).render(below, buf);
        }
    }
}

/// The text of a text field: what was typed (scrolled so the end shows), or the placeholder.
fn draw_text(
    field: &Field,
    input: &Input,
    row: Rect,
    focused: bool,
    buf: &mut Buffer,
    style: &FormStyle,
) {
    if row.is_empty() {
        return;
    }
    let text = input.slot_text(field.key);
    let value = text.value();
    let width = usize::from(row.width.saturating_sub(1));
    if value.is_empty() {
        Line::styled(field.placeholder.as_str(), style.secondary).render(row, buf);
        draw_cursor(&text, row, width, focused, buf);
        return;
    }
    // `visual_scroll` counts columns, so skip characters until that many columns are gone.
    let scroll = text.visual_scroll(width);
    let mut skipped = 0_usize;
    let shown: String = value
        .chars()
        .skip_while(|c| {
            let before = skipped;
            skipped = skipped.saturating_add(Span::raw(c.to_string()).width());
            before < scroll
        })
        .collect();
    Line::styled(shown, style.body).render(row, buf);
    draw_cursor(&text, row, width, focused, buf);
}

/// The cursor of a focused text box, as a reversed cell.
fn draw_cursor(text: &tui_input::Input, row: Rect, width: usize, focused: bool, buf: &mut Buffer) {
    if !focused {
        return;
    }
    let at = text
        .visual_cursor()
        .saturating_sub(text.visual_scroll(width));
    let column = row.x.saturating_add(u16::try_from(at).unwrap_or(u16::MAX));
    if let Some(cell) = buf
        .cell_mut((column, row.y))
        .filter(|_| column < row.right())
    {
        cell.set_style(Style::new().reversed());
    }
}

/// Columns before the first button, where the focus mark goes, as it does before a field.
const BUTTON_LEAD: u16 = 2;

/// The two buttons on `row`: the primary one reads the description's word. The one with the
/// focus has the focus mark before it and is filled; a primary button that cannot be pressed is
/// never filled, so with the focus it is dim with the mark alone.
fn draw_buttons(
    description: &Description,
    input: &Input,
    row: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    let primary = format!("[ {} ]", description.primary);
    let cancel = "[ Cancel ]";
    let primary_width = u16::try_from(Line::raw(primary.as_str()).width()).unwrap_or(u16::MAX);
    let cancel_width = u16::try_from(Line::raw(cancel).width()).unwrap_or(u16::MAX);
    let start = row.x.saturating_add(BUTTON_LEAD);
    let first = Rect::new(
        start,
        row.y,
        primary_width.min(row.right().saturating_sub(start)),
        1,
    );
    let second = Rect::new(
        first.right().saturating_add(2),
        row.y,
        cancel_width.min(row.right().saturating_sub(first.right().saturating_add(2))),
        1,
    );
    let focus = input.focus(description);
    let look = |focused: bool, enabled: bool| {
        if !enabled {
            style.secondary
        } else if focused {
            style.button
        } else {
            style.body
        }
    };
    let marked = match focus {
        Focus::Primary => Some(first),
        Focus::Cancel => Some(second),
        _ => None,
    };
    if let Some(button) = marked {
        let at = button.x.saturating_sub(BUTTON_LEAD);
        Span::styled("›", style.emphasis).render(Rect::new(at, row.y, 1, 1), buf);
    }
    Line::styled(
        primary,
        look(focus == Focus::Primary, description.can_continue),
    )
    .render(first, buf);
    Line::styled(cancel, look(focus == Focus::Cancel, true)).render(second, buf);
    hits.push(first, Target::Primary);
    hits.push(second, Target::Cancel);
}

/// An option as one line: the lead, the parts joined with ` · `, then the detail.
fn option_line<'a>(option: &'a Choice, lead: &'a str, style: &FormStyle) -> Line<'a> {
    let mut spans = vec![Span::styled(lead, style.emphasis)];
    for (index, part) in option.parts.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(" · ", style.secondary));
        }
        spans.push(Span::styled(
            part.text.as_str(),
            if part.flagged {
                style.flagged
            } else {
                style.body
            },
        ));
    }
    if !option.detail.is_empty() {
        spans.push(Span::styled(
            format!("  {}", option.detail),
            style.secondary,
        ));
    }
    Line::from(spans)
}

/// A tick list or list: the filter box, `shown` rows from the scroll position, a scrollbar when
/// there are more, and the count line. The highlighted row has the mark `›` before it as well as
/// its background, so it shows without colour.
fn draw_rows(
    field: &Field,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
    shown: u16,
) {
    let slot = input.slot(field.key);
    let ticks = field.kind == Kind::Ticks;
    let filter = Rect::new(area.x, area.y, area.width, 1);
    let typed = slot.filter.value();
    let filter_text = if typed.is_empty() {
        "type to filter"
    } else {
        typed
    };
    Line::from(vec![
        Span::styled("⌕ ", style.emphasis),
        Span::styled(
            filter_text,
            if typed.is_empty() {
                style.secondary
            } else {
                style.body
            },
        ),
    ])
    .render(filter, buf);
    hits.push(filter, Target::Filter(field.key));
    let listed = rows::listed(field, &slot);
    let list = Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width.saturating_sub(1),
        shown,
    );
    if listed.is_empty() {
        let text = if field.options.is_empty() {
            field.empty.as_str()
        } else {
            "Nothing matches"
        };
        wrapped(Line::styled(text, style.secondary)).render(list, buf);
    }
    for (slot_row, at) in listed
        .iter()
        .skip(slot.offset)
        .take(usize::from(shown))
        .enumerate()
    {
        let Some(option) = field.options.get(*at) else {
            continue;
        };
        let index = slot.offset.saturating_add(slot_row);
        let y = list
            .y
            .saturating_add(u16::try_from(slot_row).unwrap_or(u16::MAX));
        let row = Rect::new(list.x, y, list.width, 1);
        if row.bottom() > area.bottom() {
            break;
        }
        let on = slot.cursor == index;
        if on {
            buf.set_style(row, style.selected);
        }
        let lead = match (on, ticks, slot.ticked.contains(&option.id)) {
            (true, true, true) => "› [x] ",
            (true, true, false) => "› [ ] ",
            (false, true, true) => "  [x] ",
            (false, true, false) => "  [ ] ",
            (true, false, _) => "› ",
            (false, false, _) => "  ",
        };
        option_line(option, lead, style).render(row, buf);
        hits.push(
            row,
            Target::Row {
                field: field.key,
                index,
            },
        );
    }
    if listed.len() > usize::from(shown) {
        let bar = Rect::new(
            list.right(),
            list.y,
            1,
            shown.min(area.height.saturating_sub(1)),
        );
        (&rows::scrollbar(field, &slot, shown)).render(bar, buf);
        hits.push(bar, Target::Scrollbar(field.key));
    }
    let count = Rect::new(area.x, list.y.saturating_add(shown), area.width, 1);
    let text = if ticks {
        format!(
            "{} of {} ticked",
            rows::ticked_count(field, &slot),
            field.options.len()
        )
    } else if typed.is_empty() {
        format!("{} in the list", field.options.len())
    } else {
        format!("{} of {} shown", listed.len(), field.options.len())
    };
    if count.bottom() <= area.bottom() {
        Line::styled(text, style.secondary).render(count, buf);
    }
}

/// Rows a radio group takes at `width`: each option's label wrapped beside its lead, so a long
/// candidate is read whole, never cut (one row when there are no options).
fn radio_rows(field: &Field, width: u16) -> u16 {
    if field.options.is_empty() {
        return 1;
    }
    field
        .options
        .iter()
        .map(|option| option_rows(option, width))
        .fold(0, u16::saturating_add)
}

/// Rows one radio option's label takes wrapped at `width` (its lead included).
fn option_rows(option: &Choice, width: u16) -> u16 {
    let label = width.saturating_sub(RADIO_LEAD).max(1);
    u16::try_from(wrapped(option_line(option, "", &FormStyle::default())).line_count(label))
        .unwrap_or(u16::MAX)
        .max(1)
}

fn open_rows(field: &Field) -> u16 {
    u16::try_from(field.options.len().max(1))
        .unwrap_or(u16::MAX)
        .min(DROPDOWN_ROWS)
}

/// An open dropdown's list: at most [`DROPDOWN_ROWS`] rows, scrolled so the highlight shows.
fn draw_dropdown(
    field: &Field,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    if field.options.is_empty() {
        Line::styled(field.empty.as_str(), style.secondary).render(area, buf);
        return;
    }
    let slot = input.slot(field.key);
    let rows = open_rows(field);
    let first = slot
        .cursor
        .saturating_add(1)
        .saturating_sub(usize::from(rows));
    for (row_at, (index, option)) in field
        .options
        .iter()
        .enumerate()
        .skip(first)
        .take(usize::from(rows))
        .enumerate()
    {
        let y = area
            .y
            .saturating_add(u16::try_from(row_at).unwrap_or(u16::MAX));
        let row = Rect::new(area.x, y, area.width, 1);
        if row.bottom() > area.bottom() {
            break;
        }
        let on = slot.cursor == index;
        if on {
            buf.set_style(row, style.selected);
        }
        let lead = if on { "› " } else { "  " };
        option_line(option, lead, style).render(row, buf);
        hits.push(
            row,
            Target::Row {
                field: field.key,
                index,
            },
        );
    }
}

/// A radio group: every option shown, its label wrapped beside its lead.
fn draw_radio(
    field: &Field,
    input: &Input,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    if field.options.is_empty() {
        Line::styled(field.empty.as_str(), style.secondary).render(area, buf);
        return;
    }
    let mut y = area.y;
    for (index, option) in field.options.iter().enumerate() {
        let rows = option_rows(option, area.width).min(area.bottom().saturating_sub(y));
        if rows == 0 {
            break;
        }
        let row = Rect::new(area.x, y, area.width, rows);
        let on = input.chosen(field.key) == Some(option.id.as_str());
        if on {
            buf.set_style(row, style.selected);
        }
        let lead = if on { "(•) " } else { "( ) " };
        Span::styled(lead, style.emphasis).render(row, buf);
        let label = Rect::new(
            row.x.saturating_add(RADIO_LEAD),
            row.y,
            row.width.saturating_sub(RADIO_LEAD),
            rows,
        );
        wrapped(option_line(option, "", style)).render(label, buf);
        hits.push(
            row,
            Target::Row {
                field: field.key,
                index,
            },
        );
        y = y.saturating_add(rows);
    }
}

fn draw_browser(
    browser: &ratatui_explorer::FileExplorer,
    area: Rect,
    buf: &mut Buffer,
    style: &FormStyle,
    hits: &mut HitMap<Target>,
) {
    let head = Rect::new(area.x, area.y, area.width, 1);
    // The end of the path names the folder shown; a path too long for the row loses its start.
    let path = Line::styled(browser.cwd().display().to_string(), style.label);
    if path.width() > usize::from(head.width) {
        path.right_aligned().render(head, buf);
    } else {
        path.render(head, buf);
    }
    let rows = usize::from(BROWSER_ROWS.min(area.height.saturating_sub(3)).max(1));
    let first = browser
        .selected_idx()
        .saturating_add(1)
        .saturating_sub(rows);
    for (slot, (index, file)) in browser
        .files()
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .enumerate()
    {
        let y = area
            .y
            .saturating_add(1)
            .saturating_add(u16::try_from(slot).unwrap_or(u16::MAX));
        let row = Rect::new(area.x, y, area.width, 1);
        if row.bottom() > area.bottom() {
            break;
        }
        if index == browser.selected_idx() {
            buf.set_style(row, style.selected);
        }
        let look = if file.is_dir {
            style.emphasis
        } else {
            style.secondary
        };
        Line::styled(file.name.as_str(), look).render(row, buf);
        hits.push(row, Target::BrowserRow(index));
    }
    let y = area
        .y
        .saturating_add(BROWSER_ROWS)
        .saturating_add(2)
        .min(area.bottom().saturating_sub(1));
    let choose = Rect::new(area.x, y, 22.min(area.width), 1);
    let back = Rect::new(choose.right().saturating_add(2), y, 8, 1);
    Line::styled("[ Choose this folder ]", style.focus).render(choose, buf);
    Line::styled("[ Back ]", style.body).render(back, buf);
    hits.push(choose, Target::BrowserChoose);
    hits.push(back, Target::BrowserBack);
}
