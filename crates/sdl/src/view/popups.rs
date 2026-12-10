//! Popups (F1): centred with `tui-popup`. A form's description is drawn by `sdl_form::render`
//! inside the popup. Each popup keeps its place while it is open. Only the top popup records
//! rectangles to click.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Position, Rect, Size};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Paragraph, StatefulWidget, Widget, Wrap};
use sdl_core::{AttentionKind, NoticeKind, SongList, State};
use sdl_form::{Description, HitMap, Input, Target};
use tui_popup::{KnownSizeWrapper, Popup as Chrome};
use tui_scrollbar::{ScrollBar, ScrollLengths};
use tui_scrollview::{ScrollView, ScrollViewState, ScrollbarVisibility};

use crate::app::{Anchor, App, EjectPopup, Hits, Popup, PopupTarget, describe};
use crate::glyph;
use crate::keys::HELP;
use crate::theme::Theme;

/// Widest a plain popup gets, in columns.
const PLAIN_WIDTH: u16 = 60;

/// Rows a scrolling popup shows at most.
const SCROLL_ROWS: u16 = 14;

/// Rows around a popup's body that are not the body: two borders and a margin on each side.
const AROUND: u16 = 5;

/// How long a scrolling popup's content is, and how much of it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extent {
    /// Wrapped lines of content.
    pub content: usize,
    /// Rows shown at once.
    pub viewport: usize,
    /// First wrapped line and wrapped length of each clickable item.
    pub items: Vec<(usize, usize)>,
}

impl Extent {
    /// The largest first line: showing the last line at the bottom.
    #[must_use]
    pub fn max_scroll(&self) -> usize {
        self.content.saturating_sub(self.viewport)
    }
}

/// The content of a scrolling popup as blocks of lines. A block is never split by a wrapped line
/// count of another, so a block's wrapped length is its own.
struct Content {
    title: String,
    blocks: Vec<Vec<Line<'static>>>,
    clickable: bool,
}

/// The attention list: each song with its glyph, the one the keyboard is on (`at`) marked, and
/// why it is there; a failed song also says it is tried again. While the songs have not arrived
/// it says it is loading, with the spinner frame `spin`.
fn attention_content(state: &State, at: usize, spin: &str, theme: Theme) -> Content {
    let songs = match &state.songs_open {
        Some(SongList::Attention(songs)) => songs.to_vec(),
        _ => {
            return Content {
                title: "Attention".to_owned(),
                blocks: vec![vec![Line::styled(
                    format!("{spin} Loading"),
                    theme.secondary(),
                )]],
                clickable: false,
            };
        }
    };
    let clickable = !songs.is_empty();
    let blocks = if songs.is_empty() {
        vec![vec![Line::styled(
            "Nothing needs attention.",
            theme.secondary(),
        )]]
    } else {
        songs
            .into_iter()
            .enumerate()
            .map(|(index, song)| {
                let (mark, style) = match song.kind {
                    AttentionKind::Held => (glyph::HELD, theme.attention()),
                    AttentionKind::Failed => (glyph::FAILED, theme.failed()),
                };
                let who = if song.artist.is_empty() {
                    format!("{mark} {}", song.title)
                } else {
                    format!("{mark} {} · {}", song.title, song.artist)
                };
                let lead = if index == at {
                    Span::styled("› ", theme.emphasis())
                } else {
                    Span::raw("  ")
                };
                let reason = match song.kind {
                    AttentionKind::Failed => {
                        format!("{} It is tried again at the next sync.", song.reason)
                    }
                    AttentionKind::Held => song.reason,
                };
                vec![
                    Line::from(vec![lead, Span::styled(who, style)]),
                    Line::styled(format!("  {reason}"), theme.secondary()),
                    Line::default(),
                ]
            })
            .collect()
    };
    Content {
        title: "Attention".to_owned(),
        blocks,
        clickable,
    }
}

fn help_content(theme: Theme) -> Content {
    let blocks = HELP
        .iter()
        .map(|section| {
            let mut lines = vec![Line::styled(section.title, theme.heading())];
            lines.extend(section.entries.iter().map(|(key, words)| {
                if section.glyphs {
                    Line::from(vec![
                        Span::styled(*key, theme.emphasis()),
                        Span::styled(format!(" {words}"), theme.body()),
                    ])
                } else {
                    Line::from(vec![
                        Span::styled(format!("{key:<19} "), theme.emphasis()),
                        Span::styled(*words, theme.body()),
                    ])
                }
            }));
            lines.push(Line::default());
            lines
        })
        .collect();
    Content {
        title: "Help".to_owned(),
        blocks,
        clickable: false,
    }
}

fn content_of(state: &State, popup: &Popup, spin: &str, theme: Theme) -> Option<Content> {
    match popup {
        Popup::Help { .. } => Some(help_content(theme)),
        Popup::Attention { at, .. } => Some(attention_content(state, *at, spin, theme)),
        _ => None,
    }
}

/// The width of a scrolling popup's body, and of its text beside the scrollbar.
fn scroll_widths(area: Size) -> (u16, u16) {
    let width = PLAIN_WIDTH.min(area.width.saturating_sub(4)).max(12);
    (width, width.saturating_sub(1))
}

fn wrapped(lines: &[Line<'static>], width: u16) -> usize {
    Paragraph::new(lines.to_vec())
        .wrap(Wrap { trim: false })
        .line_count(width)
}

fn extent_of(content: &Content, area: Size) -> Extent {
    let (_, text) = scroll_widths(area);
    let mut start = 0_usize;
    let mut items = Vec::new();
    for block in &content.blocks {
        let len = wrapped(block, text);
        if content.clickable {
            items.push((start, len));
        }
        start = start.saturating_add(len);
    }
    let rows = SCROLL_ROWS.min(area.height.saturating_sub(AROUND)).max(1);
    Extent {
        content: start,
        viewport: usize::from(rows).min(start.max(1)),
        items,
    }
}

/// The extent of a scrolling popup on a terminal of `area`; `None` for any other popup.
#[must_use]
pub fn extent(state: &State, popup: &Popup, area: Size) -> Option<Extent> {
    content_of(state, popup, "", Theme::new(false)).map(|content| extent_of(&content, area))
}

/// Where popups go: the screen above the footer, so the keys that work stay in view under any
/// popup.
fn room(frame: &Frame) -> Rect {
    let area = frame.area();
    Rect {
        height: area.height.saturating_sub(1),
        ..area
    }
}

/// Where the open popups were drawn last frame, and where they are drawn in this one. Popups are
/// drawn bottom first, so the next one to be drawn has the next place in the stack.
struct Stack<'a> {
    before: &'a [Anchor],
    now: &'a mut Vec<Anchor>,
}

impl Stack<'_> {
    /// The frame of the next popup, `size` big inside `area`: centred when it opens, and where it
    /// was ever after, even when its content gets shorter. Only a frame that would leave `area`
    /// is moved back in, and it returns to its place when it fits again.
    fn place(&mut self, title: &str, area: Rect, size: (u16, u16)) -> Rect {
        let (width, height) = size;
        let centred = area.centered(Constraint::Length(width), Constraint::Length(height));
        let at = self
            .before
            .get(self.now.len())
            .filter(|anchor| anchor.title == title)
            .map_or(centred.as_position(), |anchor| anchor.at);
        self.now.push(Anchor {
            title: title.to_owned(),
            at,
        });
        let x = at.x.min(area.right().saturating_sub(width)).max(area.x);
        let y = at.y.min(area.bottom().saturating_sub(height)).max(area.y);
        Rect::new(x, y, width, height)
    }
}

/// Draw `body` in a popup of `width` by `height`; the frame's rectangle. Only the popup on top
/// has the focused border.
fn show<W: Widget>(
    frame: &mut Frame,
    theme: Theme,
    title: &str,
    body: W,
    (width, height): (u16, u16),
    on_top: bool,
    stack: &mut Stack,
) -> Rect {
    // The body plus a border on each side.
    let frame_size = (width.saturating_add(2), height.saturating_add(2));
    let placed = stack.place(title, room(frame), frame_size);
    let widget = KnownSizeWrapper::new(body, usize::from(width), usize::from(height));
    let popup = Chrome::new(widget)
        .title(Line::styled(format!(" {title} "), theme.heading()))
        .border_style(if on_top {
            theme.border_focus()
        } else {
            theme.border()
        })
        .style(theme.background());
    // `tui-popup` centres its frame in the rectangle it is given: this one is the frame itself.
    frame.render_widget(popup, placed);
    placed
}

/// `description` with its lists given the rows a terminal of `terminal` has to spare in a popup
/// (the popup's border and the footer taken off). Drawing and the keys use the same rows.
#[must_use]
pub fn fitted(description: Description, input: &Input, terminal: Size) -> Description {
    // The footer and the popup's two borders.
    let room = Size::new(
        terminal.width.saturating_sub(4),
        terminal.height.saturating_sub(3),
    );
    sdl_form::fit_lists(description, input, room)
}

/// A form as a popup body.
struct FormBody<'a> {
    description: &'a Description,
    input: &'a Input,
    theme: Theme,
    hits: Option<&'a mut HitMap<Target>>,
}

impl Widget for FormBody<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let drawn = sdl_form::render(
            self.description,
            self.input,
            area,
            buf,
            &self.theme.form_style(),
        );
        if let Some(hits) = self.hits {
            *hits = drawn;
        }
    }
}

/// Draw every open popup, bottom first, and record the top one's rectangles in `hits`. Returns
/// the top popup's frame, so an effect can play over just it.
pub fn draw(frame: &mut Frame, app: &App, theme: Theme, hits: &mut Hits) -> Option<Rect> {
    let last = app.popups.len().saturating_sub(1);
    let covered = app.notice().is_some();
    let mut top = None;
    let mut anchors = Vec::new();
    let mut stack = Stack {
        before: &app.hits.anchors,
        now: &mut anchors,
    };
    for (index, popup) in app.popups.iter().enumerate() {
        let on_top = index == last && !covered;
        let Some((description, input)) = describe(&app.state, popup) else {
            let popup_hits = on_top.then_some(&mut hits.popup);
            let shown = plain_popup(frame, app, popup, theme, popup_hits, &mut stack);
            if on_top {
                top = shown;
            }
            continue;
        };
        let area = room(frame);
        let description = fitted(description, input, frame.area().as_size());
        let wanted = sdl_form::size(&description, input, area.width.saturating_sub(4));
        let width = wanted.width.min(area.width.saturating_sub(2));
        let height = wanted.height.min(area.height.saturating_sub(2));
        let body = FormBody {
            description: &description,
            input,
            theme,
            hits: on_top.then_some(&mut hits.form),
        };
        let title = description.title.clone();
        let shown = show(
            frame,
            theme,
            &title,
            body,
            (width, height),
            on_top,
            &mut stack,
        );
        if on_top {
            top = Some(shown);
        }
    }
    if let Some(shown) = app.shown_notice() {
        let notice = &shown.info;
        let paragraphs = [notice.message.clone(), notice.advice.clone()];
        let kind = match shown.kind {
            NoticeKind::RateLimit => "Spotify rate limit",
            NoticeKind::Skipped => "Some entries skipped",
            NoticeKind::Problem => "Problem",
        };
        let waiting = app
            .state
            .notices
            .iter()
            .filter(|each| !app.dismissed.contains(&each.id))
            .count();
        let title = if waiting > 1 {
            format!("{kind} · 1 of {waiting}")
        } else {
            kind.to_owned()
        };
        top = Some(plain(
            frame,
            theme,
            &title,
            &paragraphs,
            &[Button::close()],
            Some(&mut hits.popup),
            &mut stack,
        ));
    }
    hits.anchors = anchors;
    top
}

/// A popup that is not a form: a question, or long content that scrolls.
fn plain_popup(
    frame: &mut Frame,
    app: &App,
    popup: &Popup,
    theme: Theme,
    hits: Option<&mut HitMap<PopupTarget>>,
    stack: &mut Stack,
) -> Option<Rect> {
    match popup {
        Popup::Eject(question) => {
            let EjectPopup { device, yes, .. } = question;
            let buttons = [
                Button::new("y", "Eject", PopupTarget::Yes).focused_if(*yes),
                Button::new("n", "Keep mounted", PopupTarget::No).focused_if(!*yes),
            ];
            let mut said = vec![format!("Eject {}?", device.name)];
            // An import from the player that has not brought all its songs in yet.
            if let Some(queued) = app
                .state
                .sources
                .lines
                .iter()
                .find(|line| line.id.0 == device.id())
                .map(|line| line.counts.queued)
                .filter(|queued| *queued > 0)
            {
                said.push(format!(
                    "{} songs from {} are not in yet.",
                    sdl_core::words::thousands(usize::try_from(queued).unwrap_or(usize::MAX)),
                    device.name
                ));
            }
            said.push(format!(
                "Ejecting by itself in {} s.",
                question.seconds_left(app.now)
            ));
            Some(plain(frame, theme, "Eject?", &said, &buttons, hits, stack))
        }
        Popup::Quit { yes } => {
            let buttons = [
                Button::new("y", "Quit", PopupTarget::Yes).focused_if(*yes),
                Button::new("n", "Keep going", PopupTarget::No).focused_if(!*yes),
            ];
            Some(plain(
                frame,
                theme,
                "Quit?",
                &[format!(
                    "{} is still running. Quit anyway?",
                    capital(&app.running().join(" and "))
                )],
                &buttons,
                hits,
                stack,
            ))
        }
        Popup::ApplyChoices { yes } => {
            let buttons = [
                Button::new("y", "Apply", PopupTarget::Yes).focused_if(*yes),
                Button::new("n", "Discard", PopupTarget::No).focused_if(!*yes),
            ];
            let count = app
                .popups
                .iter()
                .rev()
                .find_map(|popup| match popup {
                    Popup::Review(review) => Some(crate::app::to_apply(&app.state, review).len()),
                    _ => None,
                })
                .unwrap_or(0);
            Some(plain(
                frame,
                theme,
                "Review",
                &[format!("Apply {}?", crate::app::choices_words(count))],
                &buttons,
                hits,
                stack,
            ))
        }
        Popup::Attention { scroll, .. } | Popup::Help { scroll } => {
            let content = content_of(&app.state, popup, app.spinner(), theme)?;
            Some(scrolling(frame, theme, content, *scroll, hits, stack))
        }
        _ => None,
    }
}

/// A popup button: the key that does the same, its words, what a click means, and whether it has
/// the focus (drawn filled; Enter presses it, so Enter does what is shown).
struct Button {
    key: &'static str,
    label: &'static str,
    target: PopupTarget,
    focused: bool,
}

impl Button {
    const fn new(key: &'static str, label: &'static str, target: PopupTarget) -> Self {
        Self {
            key,
            label,
            target,
            focused: false,
        }
    }

    /// The Close button of messages and long lists; Enter closes them too.
    const fn close() -> Self {
        Self::new("Esc", "Close", PopupTarget::Close).focused_if(true)
    }

    const fn focused_if(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
}

/// Draw the buttons along `row`, recording each rectangle.
fn draw_buttons(
    buf: &mut Buffer,
    row: Rect,
    buttons: &[Button],
    theme: Theme,
    drawn: &mut HitMap<PopupTarget>,
) {
    let mut x = row.x;
    for button in buttons {
        // Every button has a cell of air each side, so the filled one is a block and nothing
        // moves when the focus does.
        let text = if button.focused {
            Line::styled(
                format!(" [{}] {} ", button.key, button.label),
                theme.button(),
            )
        } else {
            Line::from(vec![
                Span::styled(format!(" [{}] ", button.key), theme.emphasis()),
                Span::styled(format!("{} ", button.label), theme.body()),
            ])
        };
        let wide = u16::try_from(text.width()).unwrap_or(u16::MAX);
        let rect = Rect::new(x, row.y, wide.min(row.right().saturating_sub(x)), 1);
        text.render(rect, buf);
        drawn.push(rect, button.target);
        x = rect.right().saturating_add(1);
    }
}

/// A plain popup: wrapped text, then buttons.
fn plain(
    frame: &mut Frame,
    theme: Theme,
    title: &str,
    paragraphs: &[String],
    buttons: &[Button],
    hits: Option<&mut HitMap<PopupTarget>>,
    stack: &mut Stack,
) -> Rect {
    let area = room(frame);
    let width = PLAIN_WIDTH.min(area.width.saturating_sub(4)).max(10);
    let text = Text::from(
        paragraphs
            .iter()
            .flat_map(|paragraph| [Line::from(paragraph.as_str()), Line::default()])
            .collect::<Vec<_>>(),
    );
    let paragraph = Paragraph::new(text).wrap(Wrap { trim: true });
    let text_rows = u16::try_from(paragraph.line_count(width)).unwrap_or(u16::MAX);
    let buttons_row = u16::from(!buttons.is_empty());
    let height = text_rows
        .saturating_add(buttons_row)
        .min(area.height.saturating_sub(2));
    let on_top = hits.is_some();
    let body = PlainBody {
        paragraph,
        buttons,
        theme,
        hits,
    };
    show(frame, theme, title, body, (width, height), on_top, stack)
}

struct PlainBody<'a> {
    paragraph: Paragraph<'a>,
    buttons: &'a [Button],
    theme: Theme,
    hits: Option<&'a mut HitMap<PopupTarget>>,
}

impl Widget for PlainBody<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut drawn = HitMap::new();
        let below = u16::from(!self.buttons.is_empty());
        self.paragraph.render(
            Rect::new(
                area.x,
                area.y,
                area.width,
                area.height.saturating_sub(below),
            ),
            buf,
        );
        let row = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        draw_buttons(buf, row, self.buttons, self.theme, &mut drawn);
        if let Some(hits) = self.hits {
            *hits = drawn;
        }
    }
}

/// A popup whose content scrolls inside a fixed height, with a scrollbar and a Close button.
fn scrolling(
    frame: &mut Frame,
    theme: Theme,
    content: Content,
    scroll: usize,
    hits: Option<&mut HitMap<PopupTarget>>,
    stack: &mut Stack,
) -> Rect {
    let area = frame.area();
    let size = Size::new(area.width, area.height);
    let (width, _) = scroll_widths(size);
    let extent = extent_of(&content, size);
    let height = u16::try_from(extent.viewport)
        .unwrap_or(u16::MAX)
        .saturating_add(1);
    let title = content.title.clone();
    let on_top = hits.is_some();
    let body = ScrollBody {
        lines: content.blocks.into_iter().flatten().collect(),
        extent,
        scroll,
        theme,
        hits,
    };
    show(frame, theme, &title, body, (width, height), on_top, stack)
}

struct ScrollBody<'a> {
    lines: Vec<Line<'static>>,
    extent: Extent,
    scroll: usize,
    theme: Theme,
    hits: Option<&'a mut HitMap<PopupTarget>>,
}

impl Widget for ScrollBody<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut drawn = HitMap::new();
        let text_width = area.width.saturating_sub(1);
        let view_rows = area.height.saturating_sub(1);
        let content = u16::try_from(self.extent.content).unwrap_or(u16::MAX);
        let offset = self.scroll.min(self.extent.max_scroll());
        let mut view = ScrollView::new(Size::new(text_width, content))
            .scrollbars_visibility(ScrollbarVisibility::Never);
        view.render_widget(
            Paragraph::new(Text::from(self.lines)).wrap(Wrap { trim: false }),
            Rect::new(0, 0, text_width, content),
        );
        let mut state = ScrollViewState::with_offset(Position::new(
            0,
            u16::try_from(offset).unwrap_or(u16::MAX),
        ));
        let text_area = Rect::new(area.x, area.y, text_width, view_rows);
        view.render(text_area, buf, &mut state);
        let bar_area = Rect::new(area.right().saturating_sub(1), area.y, 1, view_rows);
        let bar = ScrollBar::vertical(ScrollLengths {
            content_len: self.extent.content,
            viewport_len: self.extent.viewport,
        })
        .offset(offset)
        .track_style(self.theme.selected())
        .thumb_style(self.theme.emphasis().patch(self.theme.selected()));
        // A scrollbar only when there is something to scroll to.
        if self.extent.max_scroll() > 0 {
            (&bar).render(bar_area, buf);
            drawn.push(bar_area, PopupTarget::Scrollbar);
        }
        for (index, (start, len)) in self.extent.items.iter().enumerate() {
            let top = i64::try_from(*start)
                .unwrap_or(i64::MAX)
                .saturating_sub(i64::try_from(offset).unwrap_or(0));
            let first = top.max(0);
            let last = top
                .saturating_add(i64::try_from(*len).unwrap_or(0))
                .min(i64::from(view_rows));
            if last > first {
                let y = area.y.saturating_add(u16::try_from(first).unwrap_or(0));
                let rows = u16::try_from(last.saturating_sub(first)).unwrap_or(0);
                drawn.push(
                    Rect::new(area.x, y, text_width, rows),
                    PopupTarget::Item(index),
                );
            }
        }
        let row = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        draw_buttons(buf, row, &[Button::close()], self.theme, &mut drawn);
        if let Some(hits) = self.hits {
            *hits = drawn;
        }
    }
}

/// `a sync out` as `A sync out`.
fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
