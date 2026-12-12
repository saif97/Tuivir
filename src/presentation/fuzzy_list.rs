//! The one modal list for fuzzy search, shared by the Command palette and the
//! Shell account picker so both look and scroll the same way.

use ratatui::{
    Frame,
    layout::{Margin, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Wrap},
};

use super::render::{modal_block, visible_range};
use super::theme::ThemeRole;
use crate::application::Theme;

const WIDTH: u16 = 76;
const MAX_VISIBLE_ROWS: usize = 20;

pub(super) struct FuzzyListView {
    pub title: String,
    pub query: String,
    /// Matching rows over all rows, shown beside the query.
    pub count: (usize, usize),
    pub rows: Vec<Line<'static>>,
    pub selected: usize,
    /// Shown in place of rows when there are none.
    pub empty: &'static str,
    /// Notices that wrap above the footer, such as a Provider error.
    pub status: Vec<Line<'static>>,
    pub footer: &'static str,
}

impl FuzzyListView {
    /// Modal area sized to the rows and notices, capped and centred.
    pub(super) fn area(&self, screen: Rect) -> Rect {
        let inner_width = WIDTH.saturating_sub(2);
        let status = self.status_height(inner_width);
        let height = (self.rows.len().min(MAX_VISIBLE_ROWS) + status + 5).max(7);
        super::screen_layout::centered_rect(WIDTH, height.min(u16::MAX as usize) as u16, screen)
    }

    pub(super) fn render(&self, theme: Theme, frame: &mut Frame<'_>, area: Rect) {
        let screen = frame.area();
        frame.buffer_mut().set_style(
            screen,
            theme.style(ThemeRole::Muted).add_modifier(Modifier::DIM),
        );
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new("")
                .style(theme.surface().remove_modifier(Modifier::DIM))
                .block(modal_block(theme, self.title.clone(), ThemeRole::Primary)),
            area,
        );
        let inner = area.inner(Margin::new(1, 1));
        if inner.height == 0 {
            return;
        }
        frame.render_widget(
            Paragraph::new(format!(
                ": {}  {}/{}",
                self.query, self.count.0, self.count.1
            )),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
        let status = (self.status_height(inner.width) as u16).min(inner.height.saturating_sub(2));
        let rows = inner.height.saturating_sub(2 + status) as usize;
        for (offset, index) in visible_range(self.selected, rows, self.rows.len()).enumerate() {
            frame.render_widget(
                Paragraph::new(self.rows[index].clone()).style(if index == self.selected {
                    theme.selection(true)
                } else {
                    theme.surface()
                }),
                Rect::new(inner.x, inner.y + 1 + offset as u16, inner.width, 1),
            );
        }
        if self.rows.is_empty() && rows > 0 {
            frame.render_widget(
                Paragraph::new(self.empty).style(theme.style(ThemeRole::Muted)),
                Rect::new(inner.x, inner.y + 1, inner.width, 1),
            );
        }
        if status > 0 {
            frame.render_widget(
                self.status_paragraph(),
                Rect::new(inner.x, inner.bottom() - 1 - status, inner.width, status),
            );
        }
        if inner.height > 1 {
            frame.render_widget(
                Paragraph::new(self.footer).style(theme.style(ThemeRole::Muted)),
                Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
            );
        }
    }
}

impl FuzzyListView {
    /// Wrapped height of the notices, measured as they are drawn.
    fn status_height(&self, width: u16) -> usize {
        if self.status.is_empty() {
            return 0;
        }
        self.status_paragraph().line_count(width)
    }

    fn status_paragraph(&self) -> Paragraph<'static> {
        Paragraph::new(self.status.clone()).wrap(Wrap { trim: true })
    }
}

/// How a fuzzy-matched character stands out, shared by every fuzzy list.
pub(super) fn match_style(theme: Theme) -> Style {
    theme.style(ThemeRole::Primary).add_modifier(Modifier::BOLD)
}

/// Styles the fuzzy-matched characters of `text` so the match is visible.
pub(super) fn highlighted(
    text: &str,
    positions: &[usize],
    base: Style,
    matched: Style,
) -> Vec<Span<'static>> {
    text.chars()
        .enumerate()
        .map(|(index, character)| {
            Span::styled(
                character.to_string(),
                if positions.contains(&index) {
                    matched
                } else {
                    base
                },
            )
        })
        .collect()
}
