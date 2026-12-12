use ratatui::{
    Frame, Terminal,
    backend::TestBackend,
    buffer::Cell,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph},
};

use crate::application::{
    AppState, Confirmation, DetailSelection, FocusedPane, ResourceShellSession,
    ResourceShellSessionLifecycle,
};
use crate::application::{
    DetailContent, ResourceDetailsView, ResourcePanelView, WorkspacePresentation, WorkspaceView,
};
use crate::domain::{ResourceState, ResourceTarget};

/// A host-adapted terminal screen. The presentation layer owns no PTY or
/// emulator object; it only receives visible cells and their resolved style.
#[derive(Clone, Debug)]
pub struct ResourceShellScreen {
    pub lines: Vec<Vec<ResourceShellCell>>,
}

#[derive(Clone, Debug)]
pub struct ResourceShellCell {
    pub text: String,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub cursor: bool,
    pub selected: bool,
}

use super::screen_layout::{
    ScreenLayout, WorkspacePanes, collapsed_detail_label, command_error_area, command_palette_area,
    confirmation_area, detail_tabs, detail_view_label, provider_metadata_label,
    provider_selector_label, provider_workspace_label,
};

use super::theme::ThemeRole;
use crate::application::Theme;

fn modal_block(theme: Theme, title: impl Into<Line<'static>>, accent: ThemeRole) -> Block<'static> {
    Block::default()
        .title(title)
        .title_style(theme.style(accent))
        .border_style(theme.style(accent))
        .style(theme.surface())
        .border_type(BorderType::Rounded)
        .borders(Borders::ALL)
}

pub fn render(state: &AppState, frame: &mut Frame<'_>) {
    render_with_layout(state, frame, &ScreenLayout::measure(state, frame.area()));
}

/// Draws the screen into the regions already measured for it.
///
/// The host measures once per frame and keeps that layout for mouse routing, so
/// what the user clicks is what they see.
pub fn render_with_layout(state: &AppState, frame: &mut Frame<'_>, layout: &ScreenLayout) {
    render_base_with_layout(state, frame, layout);
    render_overlays(state, frame);
}

/// Draw the shell before live terminal cells and modal surfaces are composed.
pub fn render_base_with_layout(state: &AppState, frame: &mut Frame<'_>, layout: &ScreenLayout) {
    let theme = state.theme;
    frame.render_widget(Block::default().style(theme.surface()), frame.area());
    if let (Some(session), Some(shell)) = (
        state.enlarged_resource_shell_session(),
        layout.resource_shell.as_ref(),
    ) {
        if let Some(header) = shell.header {
            let identity = state
                .enlarged_resource_shell_identity()
                .unwrap_or_else(|| "Resource Shell Session".to_owned());
            frame.render_widget(
                Paragraph::new(resource_shell_header(state, identity)),
                header,
            );
        }
        render_resource_shell_state(Some(session), frame, shell.terminal);
        return;
    }
    render_provider_bar(state, frame, layout);
    render_command_bar(state, frame, layout.status);

    if let Some((width, height)) = layout.minimum_size {
        frame.render_widget(
            Paragraph::new(format!(
                "Terminal too small · resize to at least {width}×{height}"
            ))
            .wrap(ratatui::widgets::Wrap { trim: true }),
            layout.workspace,
        );
    } else {
        let (Some(provider), Some(panes)) = (state.active_workspace(), layout.panes.as_ref())
        else {
            frame.render_widget(
                Paragraph::new("No providers discovered").block(pane_block(
                    theme,
                    " Workspace ".into(),
                    false,
                )),
                layout.workspace,
            );
            return;
        };

        let presentation = provider.presentation();
        let workspace_view = match &presentation {
            WorkspacePresentation::Ready(view) => Some(view),
            WorkspacePresentation::Loading { .. } | WorkspacePresentation::Error { .. } => None,
        };
        render_workspace_panel(
            state,
            &presentation,
            frame,
            panes.resources,
            &panes.resource_panels,
        );
        render_details_panel(
            provider.name(),
            state,
            workspace_view,
            state.visible_resource_shell_session(),
            &state.running_commands,
            state.focused_pane == FocusedPane::Details,
            state.hints.focus_details.as_deref(),
            frame,
            panes,
            layout.configuration.as_ref(),
        );
    }
}

/// Draw modal surfaces after the host has painted any live terminal cells.
pub fn render_overlays(state: &AppState, frame: &mut Frame<'_>) {
    let theme = state.theme;
    render_command_palette(state, frame);
    if let (Some(error), Some(area)) = (
        &state.command_error,
        command_error_area(state, frame.area()),
    ) {
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(error.as_str(), theme.style(ThemeRole::Error)),
                Line::from("Press Esc to dismiss."),
            ])
            .wrap(ratatui::widgets::Wrap { trim: true })
            .block(modal_block(theme, " Command failed ", ThemeRole::Error)),
            area,
        );
    }

    render_shell_user_picker(state, frame);
    render_confirmation(state, frame);
}

fn render_command_palette(state: &AppState, frame: &mut Frame<'_>) {
    let theme = state.theme;
    if let (Some(palette), Some(area)) = (
        &state.command_palette,
        command_palette_area(state, frame.area()),
    ) {
        let screen = frame.area();
        frame.buffer_mut().set_style(
            screen,
            theme.style(ThemeRole::Muted).add_modifier(Modifier::DIM),
        );
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new("")
                .style(theme.surface().remove_modifier(Modifier::DIM))
                .block(modal_block(
                    theme,
                    format!(" Commands for {} ", palette.target),
                    ThemeRole::Primary,
                )),
            area,
        );
        let inner = area.inner(ratatui::layout::Margin::new(1, 1));
        if inner.height > 0 {
            frame.render_widget(
                Paragraph::new(format!(
                    ": {}  {}/{}",
                    palette.query,
                    palette.entries.len(),
                    palette.total
                )),
                Rect::new(inner.x, inner.y, inner.width, 1),
            );
        }
        let rows = inner.height.saturating_sub(2) as usize;
        let start = palette.selected.saturating_sub(rows.saturating_sub(1));
        for (offset, (index, entry)) in palette
            .entries
            .iter()
            .enumerate()
            .skip(start)
            .take(rows)
            .enumerate()
        {
            let mut spans = vec![
                Span::styled(entry.key.clone(), theme.chip(ThemeRole::Border)),
                Span::raw("  "),
            ];
            spans.extend(
                entry
                    .description
                    .chars()
                    .enumerate()
                    .map(|(index, character)| {
                        Span::styled(
                            character.to_string(),
                            if entry.matched_description.contains(&index) {
                                theme.style(ThemeRole::Primary).add_modifier(Modifier::BOLD)
                            } else {
                                theme.style(ThemeRole::Text)
                            },
                        )
                    }),
            );
            if !palette.query.is_empty() && entry.matched_description.is_empty() {
                spans.push(Span::raw(" · "));
                spans.extend(entry.id.chars().enumerate().map(|(index, character)| {
                    Span::styled(
                        character.to_string(),
                        theme.style(if entry.matched_id.contains(&index) {
                            ThemeRole::Primary
                        } else {
                            ThemeRole::Muted
                        }),
                    )
                }));
            }
            spans.push(Span::styled(
                format!(
                    "  · {}{}",
                    entry.scope_label,
                    if entry.recent { " · Recent" } else { "" }
                ),
                theme.style(ThemeRole::Muted),
            ));
            frame.render_widget(
                Paragraph::new(Line::from(spans)).style(if index == palette.selected {
                    theme.selection(true)
                } else {
                    theme.surface()
                }),
                Rect::new(inner.x, inner.y + 1 + offset as u16, inner.width, 1),
            );
        }
        if palette.entries.is_empty() && inner.height > 2 {
            frame.render_widget(
                Paragraph::new("No matching Commands").style(theme.style(ThemeRole::Muted)),
                Rect::new(inner.x, inner.y + 1, inner.width, 1),
            );
        }
        if inner.height > 1 {
            frame.render_widget(
                Paragraph::new("↵ run · ⇥ complete · esc close")
                    .style(theme.style(ThemeRole::Muted)),
                Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
            );
        }
    }
}

fn shell_prefix_hint(prefix: crate::application::Key) -> String {
    let hint = prefix
        .to_string()
        .replace("ctrl+", "Ctrl-")
        .replace("alt+", "Alt-");
    if let Some(key) = hint.strip_prefix("Ctrl-")
        && key.len() == 1
        && key.as_bytes()[0].is_ascii_alphabetic()
    {
        format!("Ctrl-{}", key.to_ascii_uppercase())
    } else {
        hint
    }
}

fn resource_shell_header(state: &AppState, identity: String) -> Line<'static> {
    let theme = state.theme;
    let controls = &state.resource_shell_controls;
    let prefix = shell_prefix_hint(controls.prefix());
    let mut spans = vec![
        Span::styled(
            identity,
            theme.style(ThemeRole::Primary).add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!("  {prefix} {} restore", controls.focus_tuivir()[0])),
    ];
    if let Some(key) = controls.toggle_zoom().first() {
        spans.push(Span::raw(format!("  {prefix} {key} resize")));
    }
    Line::from(spans)
}

pub(super) fn configuration_review_paragraph<'a>(
    state: &AppState,
    review: &'a crate::application::ConfigurationReview,
) -> Paragraph<'a> {
    let theme = state.theme;
    let mut lines = vec![
        Line::styled(
            format!("Resource: {}", review.resource_name),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Line::default(),
    ];
    lines.extend(review.changes.iter().map(|change| {
        Line::from(vec![
            Span::raw(format!("{}: ", change.field.label)),
            Span::styled(change.field.value.as_str(), theme.style(ThemeRole::Muted)),
            Span::styled(" → ", theme.style(ThemeRole::Muted)),
            Span::styled(
                change.proposed.as_str(),
                theme.style(ThemeRole::Warning).add_modifier(Modifier::BOLD),
            ),
        ])
    }));
    lines.push(Line::default());
    lines.push(Line::styled(
        review.downtime(),
        theme.style(ThemeRole::Warning),
    ));
    let apply = state.hints.confirm.as_deref().unwrap_or("unbound");
    let cancel = state.hints.cancel.as_deref().unwrap_or("unbound");
    lines.push(Line::default());
    lines.push(Line::styled(
        format!("Apply changes [{apply}]"),
        theme.style(ThemeRole::Primary).add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::styled(
        format!("Cancel [{cancel}]"),
        theme.style(ThemeRole::Muted),
    ));
    Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: true })
}

fn render_configuration_review(
    state: &AppState,
    review: &crate::application::ConfigurationReview,
    frame: &mut Frame<'_>,
    area: Rect,
) {
    let theme = state.theme;
    let block = modal_block(theme, " Review changes ", ThemeRole::Warning);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(configuration_review_paragraph(state, review), inner);
}

fn render_shell_user_picker(state: &AppState, frame: &mut Frame<'_>) {
    let Some((picker, area)) =
        state
            .shell_user_picker
            .as_ref()
            .zip(super::screen_layout::shell_user_picker_area(
                state,
                frame.area(),
            ))
    else {
        return;
    };
    frame.render_widget(Clear, area);
    let mut lines = vec![Line::from(format!("Account: {}", picker.input))];
    if picker.loading {
        lines.push(Line::from("Listing accounts…"));
    } else if picker.accounts.is_none() {
        lines.push(Line::from(
            "Automatic account listing unavailable. Enter a username.",
        ));
    }
    let candidates = picker.candidates();
    let rows = area.height.saturating_sub(8) as usize;
    let start = picker.selected.saturating_sub(rows.saturating_sub(1));
    lines.extend(
        candidates
            .iter()
            .enumerate()
            .skip(start)
            .take(rows)
            .map(|(i, name)| {
                Line::from(format!(
                    "{} {name}",
                    if i == picker.selected { ">" } else { " " }
                ))
            }),
    );
    if !picker.input.is_empty() {
        lines.push(Line::from(format!(
            "{} Use typed username: {}",
            if picker.selected == candidates.len() {
                ">"
            } else {
                " "
            },
            picker.input
        )));
    }
    if picker.verifying {
        lines.push(Line::from("Checking account…"));
    }
    if let Some(error) = &picker.error {
        lines.push(Line::from(error.clone()));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(ratatui::widgets::Wrap { trim: false })
            .block(modal_block(
                state.theme,
                " Shell account ",
                ThemeRole::Warning,
            )),
        area,
    );
}

fn render_confirmation(state: &AppState, frame: &mut Frame<'_>) {
    let theme = state.theme;
    if let (Some(confirmation), Some(area)) =
        (&state.confirmation, confirmation_area(state, frame.area()))
    {
        frame.render_widget(Clear, area);
        let (title, lines) = match confirmation {
            Confirmation::ReplaceResourceShell(selected) => (
                " Replace Resource Shell Session ",
                vec![
                    Line::from(format!(
                        "Close the live shell in {} and start as {}?",
                        selected.key.target, selected.username
                    )),
                    Line::from("Running work in that shell will be terminated."),
                ],
            ),
            Confirmation::ResourceConfiguration(review) => {
                render_configuration_review(state, review, frame, area);
                return;
            }
            Confirmation::ResourceCommand(confirmation) => {
                let mut lines = vec![Line::from(format!(
                    "Delete {} resource {} ({})?",
                    confirmation.provider_name, confirmation.resource_name, confirmation.target
                ))];
                // Deleting anything but a stopped Resource stops it first, so
                // say so before the single confirmation that authorises both.
                match confirmation.state {
                    Some(ResourceState::Stopped) => {}
                    Some(_) => lines.push(Line::from("It will be stopped and removed.")),
                    None => lines.push(Line::from("It will be permanently removed.")),
                }
                (" Confirm deletion ", lines)
            }
            Confirmation::QuitResourceShellSessions => {
                let session_count = state.live_resource_shell_sessions().count();
                let noun = if session_count == 1 {
                    "Resource Shell Session"
                } else {
                    "Resource Shell Sessions"
                };
                (
                    " Confirm Quit ",
                    vec![
                        Line::from(format!("Quit Tuivir and end {session_count} {noun}?")),
                        Line::from("The underlying Resources will keep running."),
                    ],
                )
            }
        };
        let mut lines = lines;
        lines.push(Line::from(format!(
            "{} confirm • {} cancel",
            state.hints.confirm.as_deref().unwrap_or("Unbound"),
            state.hints.cancel.as_deref().unwrap_or("Unbound")
        )));
        frame.render_widget(
            Paragraph::new(lines).block(modal_block(theme, title, ThemeRole::Warning)),
            area,
        );
    }
}

/// Shows every Resource Command still running, wherever the user has navigated.
///
/// Each entry names the Provider, Resource, and Command it was dispatched for,
/// so the status identifies its target even while another Provider Workspace
/// is active.
fn render_command_bar(state: &AppState, frame: &mut Frame<'_>, area: Rect) {
    let theme = state.theme;
    let applying = state
        .configuration_drafts
        .iter()
        .filter(|(_, draft)| draft.applying)
        .map(|((provider_id, target), _)| {
            let workspace = state
                .providers
                .iter()
                .find(|workspace| workspace.id() == provider_id);
            let provider = workspace.map_or("Provider", |workspace| workspace.name());
            let name = workspace
                .and_then(|workspace| workspace.resource(target))
                .map(|resource| resource.name.clone())
                .unwrap_or_else(|| target.to_string());
            format!("Applying configuration to {provider} / {name}…")
        })
        .collect::<Vec<_>>();
    if !applying.is_empty() {
        frame.render_widget(
            Paragraph::new(applying.join("; ")).style(theme.style(ThemeRole::Warning)),
            area,
        );
        return;
    }
    let help_width = state
        .hints
        .help
        .as_ref()
        .map_or(0, |key| {
            super::screen_layout::label_width(key).saturating_add(8)
        })
        .min(area.width);
    let hints_area = Rect::new(
        area.x,
        area.y,
        area.width
            .saturating_sub(help_width + u16::from(help_width > 0) * 2),
        area.height,
    );
    let spans = state
        .command_bar
        .iter()
        .flat_map(|hint| {
            [
                Span::styled(hint.key.clone(), theme.style(ThemeRole::Primary)),
                Span::raw(format!(" {}  ", hint.description.to_lowercase())),
            ]
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(Line::from(spans)), hints_area);
    if let Some(key) = &state.hints.help {
        let help_area = Rect::new(
            area.right().saturating_sub(help_width),
            area.y,
            help_width,
            area.height,
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(key.as_str(), theme.style(ThemeRole::Primary)),
                Span::raw(" command"),
            ]))
            .alignment(Alignment::Right),
            help_area,
        );
    }
}

fn render_provider_bar(state: &AppState, frame: &mut Frame<'_>, layout: &ScreenLayout) {
    let theme = state.theme;
    if state.providers.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                provider_selector_label(state),
                panel_title_style(theme, state.focused_pane == FocusedPane::Providers),
            )),
            layout.provider_bar,
        );
    }
    for (index, area) in layout.provider_workspaces.iter().copied().enumerate() {
        let active = Some(index) == state.active_provider;
        let style = if active {
            theme.chip(ThemeRole::Primary)
        } else {
            theme.style(ThemeRole::Muted)
        };
        frame.render_widget(
            Paragraph::new(Span::styled(provider_workspace_label(state, index), style)),
            area,
        );
    }
    if let (Some(target), Some(target_area)) = (
        layout
            .active_metadata
            .and_then(|area| provider_metadata_label(state, area.width)),
        layout.active_metadata,
    ) {
        frame.render_widget(
            Paragraph::new(Span::styled(target, theme.style(ThemeRole::Muted)))
                .alignment(Alignment::Right),
            target_area,
        );
    }
}

fn render_workspace_panel(
    state: &AppState,
    presentation: &WorkspacePresentation<'_>,
    frame: &mut Frame<'_>,
    area: Rect,
    panel_areas: &[Rect],
) {
    let theme = state.theme;
    let resource_focus = state.focused_pane == FocusedPane::Resources;
    let resource_hints = &state.hints.focus_resource_panels;
    match presentation {
        WorkspacePresentation::Loading { .. } => frame.render_widget(
            Paragraph::new("Refreshing…").block(pane_block(
                theme,
                pane_title(
                    resource_hints.first().and_then(Option::as_deref),
                    "Resources",
                ),
                resource_focus,
            )),
            area,
        ),
        WorkspacePresentation::Error { name, error } => frame.render_widget(
            Paragraph::new(vec![
                Line::styled(
                    format!("{name} provider is unavailable"),
                    theme.style(ThemeRole::Error).add_modifier(Modifier::BOLD),
                ),
                Line::from(error.message.as_str()),
            ])
            .wrap(ratatui::widgets::Wrap { trim: true })
            .block(pane_block(
                theme,
                pane_title(resource_hints.first().and_then(Option::as_deref), "Error"),
                resource_focus,
            )),
            area,
        ),
        WorkspacePresentation::Ready(view) => {
            if view.panels().len() == 0 {
                frame.render_widget(
                    Paragraph::new("No Resource Panels available").block(pane_block(
                        theme,
                        pane_title(
                            resource_hints.first().and_then(Option::as_deref),
                            "Resources",
                        ),
                        resource_focus,
                    )),
                    area,
                );
                return;
            }
            for (index, (panel, area)) in view.panels().zip(panel_areas.iter().copied()).enumerate()
            {
                let focused =
                    resource_focus && view.focused_resource_panel == Some(&panel.panel.id);
                render_resource_panel(
                    state,
                    &panel,
                    resource_hints.get(index).and_then(Option::as_deref),
                    view.id,
                    focused,
                    frame,
                    area,
                );
            }
        }
    }
}

fn render_resource_panel(
    state: &AppState,
    view: &ResourcePanelView<'_>,
    resources_hint: Option<&str>,
    provider_id: &crate::domain::ProviderId,
    focused: bool,
    frame: &mut Frame<'_>,
    area: Rect,
) {
    let theme = state.theme;
    let running_commands = &state.running_commands;
    let panel = view.panel;
    let viewport_height = area.height.saturating_sub(2) as usize;
    let visible =
        visible_resource_range(view.selected_index, viewport_height, panel.resources.len());
    // A row starts with the Resource State symbol, leaving the Resource name
    // easy to scan without repeating Provider-specific status text.
    let mut items = panel
        .resources
        .get(visible.clone())
        .unwrap_or_default()
        .iter()
        .map(|resource| {
            let selected = view.selected_resource == Some(&resource.id);
            let target = ResourceTarget::new(panel.id.clone(), resource.id.clone());
            let running = running_commands
                .iter()
                .find(|running| running.provider_id == *provider_id && running.target == target);
            let state = running.map_or_else(
                || resource.state.map(resource_state_symbol).unwrap_or(" "),
                |_| "*",
            );
            let mut spans = vec![
                Span::styled(
                    state,
                    running.map_or_else(
                        || {
                            resource.state.map_or_else(Style::default, |state| {
                                resource_state_style(theme, state)
                            })
                        },
                        |_| theme.style(ThemeRole::Warning),
                    ),
                ),
                Span::raw(" "),
                Span::raw(resource.name.as_str()),
            ];
            if let Some(secondary_text) = &resource.secondary_text {
                spans.push(Span::raw(" · "));
                spans.push(Span::raw(secondary_text.as_str()));
            }
            let style = selected.then(|| theme.selection(focused));
            ListItem::new(Line::from(spans)).style(style.unwrap_or_default())
        })
        .collect::<Vec<_>>();
    if items.is_empty() {
        items.push(ListItem::new(Line::styled(
            "No resources",
            theme.style(ThemeRole::Muted),
        )));
    }
    let count = format!(
        " {}/{} ",
        if panel.resources.is_empty() {
            0
        } else {
            view.selected_index + 1
        },
        panel.resources.len()
    );
    let title = super::screen_layout::clip_label(
        &pane_title(resources_hint, &panel.title),
        area.width
            .saturating_sub(2)
            .saturating_sub(super::screen_layout::label_width(&count)),
    );
    frame.render_widget(
        List::new(items)
            .block(pane_block(theme, title, focused).title_top(Line::from(count).right_aligned())),
        area,
    );
    render_resource_scrollbar(
        theme,
        visible,
        viewport_height,
        panel.resources.len(),
        frame,
        area,
    );
}

fn render_resource_scrollbar(
    theme: Theme,
    visible: std::ops::Range<usize>,
    viewport_height: usize,
    resource_count: usize,
    frame: &mut Frame<'_>,
    area: Rect,
) {
    if resource_count <= viewport_height || viewport_height == 0 || area.width < 2 {
        return;
    }
    let thumb_height = (viewport_height * viewport_height / resource_count).max(1);
    let thumb_start = visible.start * viewport_height / resource_count;
    let lines = (0..viewport_height).map(|row| {
        Line::styled(
            if (thumb_start..thumb_start + thumb_height).contains(&row) {
                "█"
            } else {
                "░"
            },
            theme.style(ThemeRole::Muted),
        )
    });
    frame.render_widget(
        Paragraph::new(lines.collect::<Vec<_>>()),
        Rect::new(
            area.x + area.width - 2,
            area.y + 1,
            1,
            area.height.saturating_sub(2),
        ),
    );
}

fn resource_state_symbol(state: ResourceState) -> &'static str {
    match state {
        ResourceState::Running => "●",
        ResourceState::Stopped => "○",
        ResourceState::Paused => "‖",
        ResourceState::Transitioning => "↻",
        ResourceState::Broken => "✕",
        ResourceState::Unknown => "?",
    }
}

pub(super) fn visible_resource_range(
    selected_index: usize,
    viewport_height: usize,
    resource_count: usize,
) -> std::ops::Range<usize> {
    let visible_count = viewport_height.min(resource_count);
    if visible_count == 0 {
        return 0..0;
    }
    let selected_index = selected_index.min(resource_count - 1);
    let start = selected_index
        .saturating_add(1)
        .saturating_sub(visible_count)
        .min(resource_count - visible_count);
    start..start + visible_count
}

/// Colours a Resource's status by its Resource State, so a paused or broken
/// Resource is distinguishable without reading the text.
///
/// `Unknown` is deliberately left neutral: a status this Provider Workspace
/// does not recognise must not borrow the colour of a state Tuivir understands.
fn resource_state_role(state: ResourceState) -> ThemeRole {
    match state {
        ResourceState::Running => ThemeRole::Success,
        ResourceState::Stopped => ThemeRole::Muted,
        ResourceState::Paused => ThemeRole::Warning,
        ResourceState::Transitioning => ThemeRole::Primary,
        ResourceState::Broken => ThemeRole::Error,
        ResourceState::Unknown => ThemeRole::Text,
    }
}

fn resource_state_style(theme: Theme, state: ResourceState) -> Style {
    theme.style(resource_state_role(state))
}

fn panel_title_style(theme: Theme, focused: bool) -> Style {
    if focused {
        theme.style(ThemeRole::Primary).add_modifier(Modifier::BOLD)
    } else {
        theme.style(ThemeRole::Text)
    }
}

/// Builds a workspace panel title that prefixes the focus key, or shows only the
/// label when the focus Command is unbound.
pub(super) fn pane_title(hint: Option<&str>, label: &str) -> String {
    match hint {
        Some(key) => format!(" {key} {label} "),
        None => format!(" {label} "),
    }
}

pub(super) fn pane_block(theme: Theme, title: String, focused: bool) -> Block<'static> {
    Block::default()
        .title(title)
        .title_style(panel_title_style(theme, focused))
        .border_style(theme.style(if focused {
            ThemeRole::Primary
        } else {
            ThemeRole::Border
        }))
        .border_type(BorderType::Rounded)
        .borders(Borders::ALL)
}

#[allow(clippy::too_many_arguments)] // Rendering receives the already-measured host frame.
fn render_details_panel(
    provider_name: &str,
    state: &AppState,
    view: Option<&WorkspaceView<'_>>,
    resource_shell_session: Option<&ResourceShellSession>,
    running_commands: &[crate::application::RunningResourceCommand],
    focused: bool,
    details_hint: Option<&str>,
    frame: &mut Frame<'_>,
    panes: &WorkspacePanes,
    configuration: Option<&super::configuration_text::ConfigurationTextLayout>,
) {
    let theme = state.theme;
    let area = panes.details;
    let selected = view.and_then(|view| view.selected_resource);
    let block = pane_block(
        theme,
        if selected.is_some() {
            String::new()
        } else {
            pane_title(details_hint, "Details")
        },
        focused,
    );
    frame.render_widget(block, area);
    if let Some(resource) = selected {
        frame.render_widget(
            Paragraph::new(super::screen_layout::clip_label(
                &format!(" {} ", resource.name),
                panes.detail_title.width,
            ))
            .style(panel_title_style(theme, focused)),
            panes.detail_title,
        );
        if let Some(state) = resource.state {
            frame.render_widget(
                Paragraph::new(super::screen_layout::state_chip_label(state))
                    .style(theme.chip(resource_state_role(state))),
                panes.detail_state,
            );
        }
        let mut values = resource
            .fields
            .iter()
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        for value in [
            resource.secondary_text.as_deref(),
            resource.status.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if !value.is_empty() && !values.contains(&value) {
                values.push(value);
            }
        }
        frame.render_widget(
            Paragraph::new(values.join(" · ")).style(theme.style(ThemeRole::Muted)),
            panes.detail_meta,
        );
    } else {
        frame.render_widget(
            Paragraph::new(if view.is_some() {
                "Select a resource"
            } else {
                "No details available"
            }),
            area.inner(ratatui::layout::Margin::new(1, 1)),
        );
        return;
    }
    if let Some(view) = view {
        let tabs = detail_tabs(view);
        for (index, ((title, selected), area)) in tabs.iter().zip(&panes.detail_views).enumerate() {
            let label = if panes.detail_tabs_collapsed {
                collapsed_detail_label(title, index, tabs.len())
            } else {
                detail_view_label(title)
            };
            let style = if *selected {
                theme.style(ThemeRole::Primary).add_modifier(Modifier::BOLD)
            } else {
                theme.style(ThemeRole::Muted)
            };
            frame.render_widget(Paragraph::new(label).style(style), *area);
        }
    }
    let content = panes.detail_content;
    let running = view.and_then(|view| {
        let target = ResourceTarget::new(
            view.focused_resource_panel?.clone(),
            view.selected_resource?.id.clone(),
        );
        running_commands
            .iter()
            .find(|running| running.provider_id == *view.id && running.target == target)
    });
    if let Some(running) = running {
        frame.render_widget(
            Paragraph::new(format!(
                "Running {} for {}…",
                running.command, running.resource_name
            ))
            .alignment(Alignment::Center)
            .style(theme.style(ThemeRole::Warning).add_modifier(Modifier::BOLD)),
            content,
        );
    } else if state.configuration_selected() {
        render_configuration(state, focused, frame, content, configuration);
    } else if view.is_some_and(|view| view.shell_selected) {
        render_resource_shell_state(resource_shell_session, frame, content);
    } else if let Some(details) = view.and_then(|view| view.details) {
        render_detail_content(theme, provider_name, details, frame, content);
    }
}

fn render_configuration(
    state: &AppState,
    focused: bool,
    frame: &mut Frame<'_>,
    area: Rect,
    configuration: Option<&super::configuration_text::ConfigurationTextLayout>,
) {
    let theme = state.theme;
    let Some(draft) = state.selected_configuration() else {
        return;
    };
    let Some(actual) = &draft.actual else {
        frame.render_widget(
            Paragraph::new(draft.error.as_deref().unwrap_or("Loading Configuration…")),
            area,
        );
        return;
    };
    let editable_count = actual
        .fields
        .iter()
        .filter(|field| field.editable())
        .count();
    let (rows, field_height) = configuration_rows(editable_count, area);
    frame.render_widget(
        Paragraph::new(format!("Resource State: {:?}", actual.state))
            .style(resource_state_style(theme, actual.state)),
        rows[0],
    );
    if editable_count > 0 {
        frame.render_widget(
            Paragraph::new("Editable settings").style(theme.style(ThemeRole::Muted)),
            rows[1],
        );
    }
    for (position, (index, field)) in actual
        .fields
        .iter()
        .enumerate()
        .filter(|(_, field)| field.editable())
        .enumerate()
    {
        let proposed = draft.proposed.get(index).unwrap_or(&field.value);
        let changed = !field.matches(proposed);
        let selected = focused && index == draft.selected_field;
        let editing = selected && draft.editing;
        let role = if selected {
            ThemeRole::Primary
        } else {
            ThemeRole::Muted
        };
        let mut border = Block::default()
            .border_type(BorderType::Rounded)
            .borders(if field_height == 1 {
                Borders::NONE
            } else {
                Borders::ALL
            })
            .border_style(theme.style(role));
        let field_area = Rect::new(
            rows[2].x,
            rows[2].y.saturating_add((position * field_height) as u16),
            rows[2].width,
            field_height as u16,
        )
        .intersection(rows[2]);
        let content = border.inner(field_area);
        let mut spans = vec![Span::styled(format!("{}: ", field.label), Style::default())];
        if changed {
            spans.push(Span::styled(
                format!("{} → ", field.value),
                theme.style(ThemeRole::Muted),
            ));
        }
        spans.push(Span::styled(
            proposed,
            if changed {
                theme.style(ThemeRole::Warning).add_modifier(Modifier::BOLD)
            } else if selected {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            },
        ));
        if editing {
            spans.push(Span::styled("▏", theme.style(ThemeRole::Primary)));
        }
        let mut line = Line::from(spans);
        if line.width() > usize::from(content.width) {
            line.spans.remove(0);
            border = border.title(if editing {
                format!(" Editing · {} ", field.label)
            } else {
                format!(" {} ", field.label)
            });
        } else if editing {
            border = border.title(" Editing ");
        }
        let scroll = line.width().saturating_sub(usize::from(content.width));
        frame.render_widget(border, field_area);
        frame.render_widget(
            Paragraph::new(line).scroll((0, scroll.min(u16::MAX as usize) as u16)),
            content,
        );
    }
    let changed = actual
        .fields
        .iter()
        .zip(&draft.proposed)
        .filter(|(field, proposed)| !field.matches(proposed))
        .count();
    let mut status = if draft.applying {
        "Applying changes…".into()
    } else if !actual
        .fields
        .iter()
        .any(crate::application::ConfigurationField::editable)
    {
        "Read only · Resizing is unavailable".into()
    } else if changed == 0 {
        "No unsaved changes".into()
    } else {
        format!(
            "{changed} unsaved change{} · Review before applying",
            if changed == 1 { "" } else { "s" }
        )
    };
    if draft.selection.is_some() && !draft.editing {
        if changed == 0 {
            status = "Value selected".into();
        }
        if let Some(key) = &state.hints.copy_details {
            status.push_str(&format!(" · {key} copy value"));
        }
        if let Some(key) = &state.hints.clear_configuration_selection {
            status.push_str(&format!(" · {key} clear"));
        }
    }
    if draft.scroll_limit > 0 && !draft.editing && draft.selection.is_none() {
        let keys = [
            state.hints.scroll_details_up.as_deref(),
            state.hints.scroll_details_down.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("/");
        if !keys.is_empty() {
            status.push_str(&format!(" · {keys} scroll"));
        }
    }
    frame.render_widget(
        Paragraph::new(status).style(theme.style(if changed > 0 {
            ThemeRole::Warning
        } else {
            ThemeRole::Muted
        })),
        rows[3],
    );
    if let Some(text) = configuration {
        for (row, line) in text
            .lines
            .iter()
            .skip(usize::from(text.scroll))
            .take(usize::from(text.area.height))
            .enumerate()
        {
            frame.render_widget(
                line,
                Rect::new(text.area.x, text.area.y + row as u16, text.area.width, 1),
            );
        }
    }
}

fn configuration_rows(editable_count: usize, area: Rect) -> ([Rect; 5], usize) {
    let area = Rect::new(
        area.x.saturating_add(1),
        area.y.saturating_add(1),
        area.width.saturating_sub(2),
        area.height.saturating_sub(1),
    );
    let field_height = if usize::from(area.height) < editable_count * 3 + 6 {
        1
    } else {
        3
    };
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(editable_count > 0)),
        Constraint::Length((editable_count * field_height) as u16),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .split(area);
    ([rows[0], rows[1], rows[2], rows[3], rows[4]], field_height)
}

pub(super) fn configuration_layout(
    state: &AppState,
    area: Rect,
) -> Option<super::configuration_text::ConfigurationTextLayout> {
    let theme = state.theme;
    if !state.configuration_selected() {
        return None;
    }
    let draft = state.selected_configuration()?;
    let actual = draft.actual.as_ref()?;
    let count = actual
        .fields
        .iter()
        .filter(|field| field.editable())
        .count();
    let (rows, _) = configuration_rows(count, area);
    Some(super::configuration_text::layout(theme, draft, rows[4]))
}

/// Report the measured content limit to the application without putting terminal layout in it.
pub fn configuration_scroll_limit(_state: &AppState, layout: &ScreenLayout) -> u16 {
    layout
        .configuration
        .as_ref()
        .map_or(0, |text| text.scroll_limit)
}

fn render_resource_shell_state(
    session: Option<&ResourceShellSession>,
    frame: &mut Frame<'_>,
    area: Rect,
) {
    let text = match session.map(|session| &session.lifecycle) {
        None => "Press Enter to start Shell".to_owned(),
        Some(ResourceShellSessionLifecycle::Starting) => "Starting Shell…".to_owned(),
        Some(ResourceShellSessionLifecycle::Running) => String::new(),
        Some(ResourceShellSessionLifecycle::Exited) => "Session exited".to_owned(),
        Some(ResourceShellSessionLifecycle::StartFailed(reason)) => {
            format!("Shell failed to start: {reason}\nPress Enter to retry")
        }
    };
    if !text.is_empty() {
        frame.render_widget(Paragraph::new(text), area);
    }
}

/// Renders the host-owned emulator screen inside the Details content bounds.
/// The screen is text-only here; terminal cell styling is progressively mapped
/// by the host adapter without giving application state terminal-engine types.
pub fn render_resource_shell_text(text: &str, frame: &mut Frame<'_>, area: Rect) {
    frame.render_widget(Paragraph::new(text), area);
}

/// Renders the host-adapted terminal grid without flattening terminal colour
/// or cursor state into ordinary Details text.
pub fn render_resource_shell_screen(
    screen: ResourceShellScreen,
    frame: &mut Frame<'_>,
    area: Rect,
) {
    let lines = screen
        .lines
        .into_iter()
        .map(|cells| {
            Line::from(
                cells
                    .into_iter()
                    .map(|cell| {
                        let mut style = Style::default().fg(Color::Reset).bg(Color::Reset);
                        if let Some(foreground) = cell.foreground {
                            style = style.fg(foreground);
                        }
                        if let Some(background) = cell.background {
                            style = style.bg(background);
                        }
                        if cell.cursor || cell.selected {
                            style = style.add_modifier(Modifier::REVERSED);
                        }
                        Span::styled(cell.text, style)
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), area);
}

/// Draws the loaded detail view, or what is happening to it.
///
/// An empty view and a failed one are told apart deliberately: a container that
/// has logged nothing is not a broken one, and neither must read as the other.
fn render_detail_content(
    theme: Theme,
    provider_name: &str,
    details: ResourceDetailsView<'_>,
    frame: &mut Frame<'_>,
    area: Rect,
) {
    let lines = match details.content {
        DetailContent::Loading => vec![Line::from(format!("Loading {}…", details.title))],
        DetailContent::Ready(loaded) if loaded.is_empty() => vec![Line::styled(
            format!(
                "{} returned no {} for {}",
                provider_name, details.title, details.resource_name
            ),
            theme.style(ThemeRole::Muted),
        )],
        DetailContent::Ready(loaded) => loaded
            .lines
            .iter()
            .enumerate()
            .skip(details.scroll as usize)
            .take(area.height as usize)
            .map(|(line_index, line)| {
                detail_line(theme, line, line_index as u16, details.selection)
            })
            .collect(),
        DetailContent::Error(error) => vec![
            Line::styled(
                format!(
                    "{} {} failed for {}:",
                    provider_name, details.title, details.resource_name
                ),
                theme.style(ThemeRole::Error).add_modifier(Modifier::BOLD),
            ),
            Line::from(error.message.as_str()),
        ],
    };
    frame.render_widget(Paragraph::new(lines), area);
}

fn detail_line(
    theme: Theme,
    text: &str,
    line: u16,
    selection: Option<&DetailSelection>,
) -> Line<'static> {
    let Some(selection) = selection else {
        return Line::from(text.to_owned());
    };
    let range = selection.range();
    let (start, end) = (range.start, range.end);
    if start == end || line < start.line || line > end.line {
        return Line::from(text.to_owned());
    }
    let first = if line == start.line {
        start.column as usize
    } else {
        0
    };
    let last = if line == end.line {
        end.column as usize
    } else {
        text.chars().count()
    };
    let before = text.chars().take(first).collect::<String>();
    let selected = text
        .chars()
        .skip(first)
        .take(last.saturating_sub(first))
        .collect::<String>();
    let after = text.chars().skip(last).collect::<String>();
    Line::from(vec![
        Span::raw(before),
        Span::styled(selected, theme.selection(true)),
        Span::raw(after),
    ])
}

pub fn render_to_text(state: &AppState, width: u16, height: u16) -> String {
    render_to_buffer(state, width, height, |cell| cell.symbol().to_owned())
        .into_iter()
        .map(|row| row.concat())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Renders one cell per screen position, reporting only its foreground colour.
///
/// This is the colour counterpart of [`render_to_text`]: the two share a
/// coordinate system, so a test can locate text in one and read its colour from
/// the other.
pub fn render_foreground_colours(state: &AppState, width: u16, height: u16) -> Vec<Vec<Color>> {
    render_to_buffer(state, width, height, |cell| cell.fg)
}

/// The background counterpart of [`render_to_text`], used to verify raised
/// surfaces and interactive selection highlights.
pub fn render_background_colours(state: &AppState, width: u16, height: u16) -> Vec<Vec<Color>> {
    render_to_buffer(state, width, height, |cell| cell.bg)
}

fn render_to_buffer<T>(
    state: &AppState,
    width: u16,
    height: u16,
    read: impl Fn(&Cell) -> T,
) -> Vec<Vec<T>> {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal.draw(|frame| render(state, frame)).expect("draw");
    let buffer = terminal.backend().buffer();

    (0..height)
        .map(|y| (0..width).map(|x| read(&buffer[(x, y)])).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_viewport_contains_only_rows_ending_at_the_selection() {
        assert_eq!(visible_resource_range(8, 3, 12), 6..9);
        assert_eq!(visible_resource_range(1, 3, 12), 0..3);
        assert_eq!(visible_resource_range(11, 3, 12), 9..12);
    }
}
