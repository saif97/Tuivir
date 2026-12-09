use ratatui::style::{Color, Modifier, Style};

use crate::application::Theme;

#[derive(Clone, Copy)]
pub(super) enum ThemeRole {
    Primary,
    Success,
    Muted,
    Warning,
    Error,
    Selection,
    InactiveSelection,
    Text,
    Background,
    Border,
}

impl Theme {
    pub(super) fn colour(self, role: ThemeRole) -> Color {
        use ThemeRole::*;
        match self {
            Self::Monochrome => Color::Reset,
            Self::Terminal => match role {
                Primary | Selection => Color::Blue,
                Success => Color::Green,
                Muted | Border | InactiveSelection => Color::DarkGray,
                Warning => Color::Yellow,
                Error => Color::Red,
                Text | Background => Color::Reset,
            },
            Self::Mocha => match role {
                Primary => Color::Rgb(137, 180, 250),
                Success => Color::Rgb(166, 227, 161),
                Muted => Color::Rgb(147, 153, 178),
                Warning => Color::Rgb(249, 226, 175),
                Error => Color::Rgb(243, 139, 168),
                Selection => Color::Rgb(53, 63, 91),
                InactiveSelection => Color::Rgb(40, 41, 59),
                Text => Color::Rgb(205, 214, 244),
                Background => Color::Rgb(30, 30, 46),
                Border => Color::Rgb(69, 71, 90),
            },
        }
    }

    pub(super) fn style(self, role: ThemeRole) -> Style {
        Style::default().fg(self.colour(role))
    }

    pub(super) fn surface(self) -> Style {
        self.style(ThemeRole::Text)
            .bg(self.colour(ThemeRole::Background))
    }

    pub(super) fn selection(self, focused: bool) -> Style {
        let style = if self == Self::Monochrome {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default().bg(self.colour(if focused {
                ThemeRole::Selection
            } else {
                ThemeRole::InactiveSelection
            }))
        };
        if focused {
            style.add_modifier(Modifier::BOLD)
        } else {
            style
        }
    }

    pub(super) fn chip(self, role: ThemeRole) -> Style {
        if self == Self::Monochrome {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            let foreground = if self == Self::Terminal {
                Color::Black
            } else {
                self.colour(ThemeRole::Background)
            };
            Style::default()
                .fg(foreground)
                .bg(self.colour(role))
                .add_modifier(Modifier::BOLD)
        }
    }
}
