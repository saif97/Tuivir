//! Where everything sits on screen, worked out once.
//!
//! Drawing and mouse routing both read this, so a region can never disagree
//! with the text drawn inside it. Nothing here knows about the mouse.

use ratatui::layout::{Constraint, Direction, Layout, Margin, Rect};

use crate::application::{
    AppState, FocusedPane, PaneBoundary, WorkspacePresentation, WorkspaceView,
};

use super::render::visible_resource_range;

/// Blank columns between the Providers Pane label and the first Provider
/// Workspace, and between one Provider Workspace and the next.
pub const PROVIDER_LABEL_GAP: u16 = 2;
pub const PROVIDER_WORKSPACE_GAP: u16 = 3;
/// Blank columns between one Detail View Tab label and the next.
pub const DETAIL_VIEW_GAP: u16 = 1;
const PANE_GAP: u16 = 1;
const MINIMUM_TERMINAL_WIDTH: u16 = PaneBoundary::MINIMUM_PANE_WIDTH * 2 + PANE_GAP;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScreenLayout {
    /// Full terminal rectangle that this layout measured.
    pub area: Rect,
    /// The three horizontal bands: the provider bar, the Active Workspace, and
    /// the running-command status line.
    pub provider_bar: Rect,
    pub workspace: Rect,
    pub status: Rect,
    /// The Providers Pane label inside the provider bar.
    pub provider_selector: Rect,
    /// Target Environment and Provider Version, kept apart from navigation.
    pub active_metadata: Option<Rect>,
    /// One region per Provider Workspace, in the order they are drawn.
    pub provider_workspaces: Vec<Rect>,
    /// Absent until a Provider Workspace is active.
    pub panes: Option<WorkspacePanes>,
    /// Minimum terminal size when the frames cannot retain one content row.
    pub minimum_size: Option<(u16, u16)>,
    /// The region the topmost modal owns, when one is open.
    pub overlay: Option<Rect>,
    /// The currently visible Resource Shell Session terminal and, when
    /// enlarged, its single line of Tuivir chrome.
    pub resource_shell: Option<ResourceShellLayout>,
    pub configuration: Option<super::configuration_text::ConfigurationTextLayout>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceShellLayout {
    pub header: Option<Rect>,
    pub terminal: Rect,
}

/// The Panes of the Active Workspace, and the rows and Detail View Tabs inside them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspacePanes {
    pub resources: Rect,
    /// One region per Resource Panel, in the order they are drawn.
    pub resource_panels: Vec<Rect>,
    /// Per Resource Panel, the visible rows paired with the Resource each one
    /// shows. Scrolling means a row's position is not its Resource index.
    pub resource_rows: Vec<Vec<(usize, Rect)>>,
    pub details: Rect,
    /// The scrollable text area of the active Detail View Tab, excluding its
    /// summary, view strip, and border.
    pub detail_content: Rect,
    /// One region per Detail View Tab label, in the order they are drawn.
    pub detail_views: Vec<Rect>,
    pub detail_title: Rect,
    pub detail_state: Rect,
    pub detail_meta: Rect,
    pub detail_tabs_collapsed: bool,
    /// The Pane Boundary: both adjacent borders and the one-column gap.
    pub pane_boundary: Rect,
}

impl ScreenLayout {
    pub fn measure(state: &AppState, area: Rect) -> Self {
        if state.enlarged_resource_shell_session().is_some() {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(0)])
                .split(area);
            return Self {
                area,
                provider_bar: rows[0],
                workspace: rows[1],
                status: Rect::default(),
                provider_selector: Rect::default(),
                active_metadata: None,
                provider_workspaces: Vec::new(),
                panes: None,
                minimum_size: None,
                configuration: None,
                overlay: overlay_area(state, area),
                resource_shell: Some(ResourceShellLayout {
                    header: Some(rows[0]),
                    terminal: rows[1],
                }),
            };
        }
        let bands = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(area);
        let (provider_bar, workspace, status) = (bands[0], bands[1], bands[2]);

        let mut x = provider_bar.x;
        let selector_width = u16::from(state.providers.is_empty())
            * (label_width(&provider_selector_label(state)) + PROVIDER_LABEL_GAP);
        let selector_width = selector_width.min(provider_bar.width);
        let provider_selector = Rect::new(x, provider_bar.y, selector_width, provider_bar.height);
        x += selector_width;

        let navigation_width = state
            .providers
            .iter()
            .enumerate()
            .map(|(index, _)| label_width(&provider_workspace_label(state, index)))
            .sum::<u16>()
            .saturating_add(
                (state.providers.len().saturating_sub(1) as u16)
                    .saturating_mul(PROVIDER_WORKSPACE_GAP),
            );
        let metadata_budget = provider_bar
            .width
            .saturating_sub(navigation_width)
            .saturating_sub(2);
        let active_metadata = provider_metadata_label(state, metadata_budget).map(|label| {
            let width = label_width(&label).min(provider_bar.width);
            Rect::new(
                provider_bar.right().saturating_sub(width),
                provider_bar.y,
                width,
                1,
            )
        });
        let navigation_end = active_metadata.map_or(provider_bar.right(), |area| area.x);

        let mut provider_workspaces = Vec::with_capacity(state.providers.len());
        for index in 0..state.providers.len() {
            if index > 0 {
                x = x.saturating_add(PROVIDER_WORKSPACE_GAP).min(navigation_end);
            }
            let width = label_width(&provider_workspace_label(state, index))
                .min(navigation_end.saturating_sub(x));
            provider_workspaces.push(Rect::new(x, provider_bar.y, width, 1));
            x = x.saturating_add(width);
        }

        let panel_count = state
            .active_workspace()
            .and_then(|workspace| workspace.resource_panel_count())
            .unwrap_or(1)
            .max(1);
        let required_height = (panel_count * 3 + 2).min(u16::MAX as usize) as u16;
        let minimum_size = (area.width < MINIMUM_TERMINAL_WIDTH || area.height < required_height)
            .then_some((MINIMUM_TERMINAL_WIDTH, required_height));
        let panes = if minimum_size.is_none() {
            measure_panes(state, workspace)
        } else {
            None
        };
        let configuration = panes
            .as_ref()
            .and_then(|panes| super::render::configuration_layout(state, panes.detail_content));
        let resource_shell = state
            .visible_resource_shell_session()
            .and(panes.as_ref())
            .map(|panes| ResourceShellLayout {
                header: None,
                terminal: panes.detail_content,
            });

        Self {
            area,
            provider_bar,
            workspace,
            status,
            provider_selector,
            active_metadata,
            provider_workspaces,
            panes,
            minimum_size,
            overlay: overlay_area(state, area),
            resource_shell,
            configuration,
        }
    }
}

/// The region of whichever modal is drawn last, and so sits on top.
pub fn overlay_area(state: &AppState, area: Rect) -> Option<Rect> {
    confirmation_area(state, area)
        .or_else(|| shell_user_picker_area(state, area))
        .or_else(|| command_error_area(state, area))
        .or_else(|| command_palette_area(state, area))
}

pub fn command_palette_area(state: &AppState, area: Rect) -> Option<Rect> {
    let help = state.command_palette.as_ref()?;
    Some(centered_rect(
        76,
        (help.entries.len().min(20) as u16 + 5).max(7),
        area,
    ))
}

pub fn command_error_area(state: &AppState, area: Rect) -> Option<Rect> {
    let error = state.command_error.as_deref()?;
    // Narrow terminals wrap the message instead of clipping it: an error that
    // cannot name its Provider, Resource, and Command is not an identifying one.
    let message_width = error.chars().count() as u16;
    let width = (message_width + 4).min(area.width);
    let wrapped_lines = message_width.div_ceil(width.saturating_sub(2).max(1));
    Some(centered_rect(width, wrapped_lines + 3, area))
}

pub fn confirmation_area(state: &AppState, area: Rect) -> Option<Rect> {
    state
        .confirmation
        .as_ref()
        .map(|confirmation| match confirmation {
            crate::application::Confirmation::ResourceConfiguration(review) => {
                let width = 76.min(area.width);
                let height = super::render::configuration_review_paragraph(state, review)
                    .line_count(width.saturating_sub(2))
                    .saturating_add(2)
                    .min(u16::MAX as usize) as u16;
                centered_rect(width, height, area)
            }
            _ => centered_rect(64, 5, area),
        })
}

pub fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width: width.min(area.width),
        height: height.min(area.height),
    }
}

fn measure_panes(state: &AppState, workspace: Rect) -> Option<WorkspacePanes> {
    let provider = state.active_workspace()?;
    let resources_width = state.pane_boundary.resources_width(workspace.width).min(
        workspace
            .width
            .saturating_sub(PaneBoundary::MINIMUM_PANE_WIDTH + PANE_GAP),
    );
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(resources_width), Constraint::Min(0)])
        .spacing(PANE_GAP)
        .split(workspace);
    let (resources, details) = (columns[0], columns[1]);
    let pane_boundary = Rect::new(
        resources.right().saturating_sub(1),
        resources.y,
        (2 + PANE_GAP).min(workspace.width),
        resources.height,
    );

    let WorkspacePresentation::Ready(view) = provider.presentation() else {
        // A Workspace that is still loading or has failed draws no Resource
        // Panels, so it offers no rows to point at.
        return Some(WorkspacePanes {
            resources,
            resource_panels: Vec::new(),
            resource_rows: Vec::new(),
            details,
            detail_content: Rect::default(),
            detail_views: Vec::new(),
            detail_title: Rect::default(),
            detail_state: Rect::default(),
            detail_meta: Rect::default(),
            detail_tabs_collapsed: false,
            pane_boundary,
        });
    };

    let resource_panels = resource_panel_areas(&view, resources);

    let mut resource_rows = Vec::new();
    for (panel, panel_area) in view.panels().zip(resource_panels.iter().copied()) {
        let viewport_height = panel_area.height.saturating_sub(2) as usize;
        let visible = visible_resource_range(
            panel.selected_index,
            viewport_height,
            panel.panel.resources.len(),
        );
        let inner = Rect::new(
            panel_area.x + 1,
            panel_area.y + 1,
            panel_area.width.saturating_sub(2),
            panel_area.height.saturating_sub(2),
        );
        resource_rows.push(
            (visible.start..visible.end)
                .map(|index| {
                    (
                        index,
                        Rect::new(
                            inner.x,
                            inner.y.saturating_add((index - visible.start) as u16),
                            inner.width,
                            1,
                        ),
                    )
                })
                .collect(),
        );
    }

    let inner = details.inner(Margin::new(1, 1));
    let selected = view.selected_resource;
    let meta_height = u16::from(selected.is_some() && !view.overview_selected).min(inner.height);
    let detail_meta = Rect::new(inner.x, inner.y, inner.width, meta_height);
    let detail_content = Rect::new(
        inner.x,
        inner.y + meta_height,
        inner.width,
        inner.height - meta_height,
    );
    let header = Rect::new(
        inner.x,
        details.y,
        inner.width,
        u16::from(details.height > 0),
    );
    let tabs = detail_tabs(&view);
    let active = tabs.iter().position(|(_, active)| *active).unwrap_or(0);
    let name = selected.map_or("Details", |resource| resource.name.as_str());
    let state_width = selected
        .and_then(|resource| resource.state)
        .map_or(0, |state| label_width(&state_chip_label(state)));
    let full_width = tabs
        .iter()
        .map(|(title, _)| label_width(&detail_view_label(title)))
        .sum::<u16>()
        + (tabs.len().saturating_sub(1) as u16) * DETAIL_VIEW_GAP;
    let detail_tabs_collapsed = full_width
        .saturating_add(label_width(name))
        .saturating_add(state_width)
        .saturating_add(3)
        > header.width;
    let mut detail_views = vec![Rect::default(); tabs.len()];
    let tabs_width = if tabs.is_empty() {
        0
    } else if detail_tabs_collapsed {
        label_width(&collapsed_detail_label(&tabs[active].0, active, tabs.len()))
    } else {
        full_width
    }
    .min(header.width.saturating_sub(1));
    let mut x = header.right().saturating_sub(tabs_width);
    if detail_tabs_collapsed && !tabs.is_empty() {
        detail_views[active] = Rect::new(x, header.y, tabs_width, header.height);
    } else {
        for (index, (title, _)) in tabs.iter().enumerate() {
            let width = label_width(&detail_view_label(title));
            detail_views[index] = Rect::new(x, header.y, width, header.height);
            x = x.saturating_add(width + DETAIL_VIEW_GAP);
        }
    }
    let available = header
        .width
        .saturating_sub(tabs_width + u16::from(tabs_width > 0));
    let state_width = if available >= state_width.saturating_add(4) {
        state_width
    } else {
        0
    };
    let title_width = label_width(&format!(" {name} ")).min(available.saturating_sub(state_width));
    let detail_title = Rect::new(header.x, header.y, title_width, header.height);
    let detail_state = Rect::new(detail_title.right(), header.y, state_width, header.height);

    Some(WorkspacePanes {
        resources,
        resource_panels,
        resource_rows,
        details,
        detail_content,
        detail_views,
        detail_title,
        detail_state,
        detail_meta,
        detail_tabs_collapsed,
        pane_boundary,
    })
}

/// Builds the Providers Pane label exactly as the provider bar draws it.
///
/// Measuring and drawing read this one string, so a region cannot disagree
/// with the text under it. The same holds for the two labels below.
pub fn provider_selector_label(state: &AppState) -> String {
    let label = match &state.hints.focus_providers {
        Some(key) => format!("[{key}] Providers"),
        None => "Providers".to_owned(),
    };
    if state.focused_pane == FocusedPane::Providers {
        format!("▶ {label}")
    } else {
        label
    }
}

/// Builds one Provider Workspace label exactly as the provider bar draws it.
pub fn provider_workspace_label(state: &AppState, index: usize) -> String {
    let provider = &state.providers[index];
    let label = match state.hints.focus_providers.as_deref() {
        Some(key) => format!("[{key}] {}", provider.name()),
        None => provider.name().to_owned(),
    };
    if Some(index) == state.active_provider {
        format!(" {label} ")
    } else {
        label
    }
}

/// Keep navigation visible, dropping Version before Target Environment.
pub(super) fn provider_metadata_label(state: &AppState, available: u16) -> Option<String> {
    let workspace = state.active_workspace()?;
    let target = workspace
        .target_environment()
        .map(|target| format!("Target: {target}"));
    let version = workspace.version().map(ToString::to_string);
    let full = [target.as_deref(), version.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    if !full.is_empty() && label_width(&full) <= available {
        return Some(full);
    }
    target.filter(|label| label_width(label) <= available)
}

/// Builds one Detail View Tab label exactly as the Details Pane draws it.
pub fn detail_view_label(title: &str) -> String {
    format!(" {title} ")
}

pub(super) fn collapsed_detail_label(title: &str, index: usize, total: usize) -> String {
    format!(" {title} {}/{} ", index + 1, total)
}

pub(super) fn detail_tabs(view: &WorkspaceView<'_>) -> Vec<(String, bool)> {
    if view.selected_resource.is_none() {
        return Vec::new();
    }
    let mut tabs = vec![("Overview".into(), view.overview_selected)];
    tabs.extend(view.detail_views.iter().map(|tab| {
        (
            tab.title.clone(),
            view.selected_detail_view
                .is_some_and(|selected| selected.id == tab.id),
        )
    }));
    if view.offers_shell {
        tabs.push(("Shell".into(), view.shell_selected));
    }
    tabs
}

pub fn label_width(label: &str) -> u16 {
    unicode_width::UnicodeWidthStr::width(label).min(u16::MAX as usize) as u16
}

/// Fit content first, then share spare rows evenly. On short screens, shrink
/// from the bottom while preserving each frame and its first content row.
fn resource_panel_areas(view: &WorkspaceView<'_>, area: Rect) -> Vec<Rect> {
    let mut heights = view
        .panels()
        .map(|panel| panel.panel.resources.len().max(1) + 2)
        .collect::<Vec<_>>();
    if heights.is_empty() {
        return Vec::new();
    }
    let needed: usize = heights.iter().sum();
    let available = usize::from(area.height);
    if needed <= available {
        let spare = available - needed;
        let count = heights.len();
        for (index, height) in heights.iter_mut().enumerate() {
            *height += spare / count + usize::from(index < spare % count);
        }
    } else {
        let mut shortage = needed - available;
        for height in heights.iter_mut().rev() {
            let cut = shortage.min(height.saturating_sub(3));
            *height -= cut;
            shortage -= cut;
        }
    }
    let mut y = area.y;
    heights
        .into_iter()
        .map(|height| {
            let height = height.min(usize::from(area.bottom().saturating_sub(y))) as u16;
            let panel = Rect::new(area.x, y, area.width, height);
            y += height;
            panel
        })
        .collect()
}

pub(super) fn state_chip_label(state: crate::domain::ResourceState) -> String {
    format!(" {state:?} ").to_lowercase()
}

/// Preserve terminal-cell widths when a long border label must be shortened.
pub(super) fn clip_label(label: &str, width: u16) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if label_width(label) <= width {
        return label.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut clipped = String::new();
    let mut used = 0;
    for grapheme in label.graphemes(true) {
        let size = label_width(grapheme);
        if used + size >= width {
            break;
        }
        clipped.push_str(grapheme);
        used += size;
    }
    clipped.push('…');
    clipped
}

pub fn shell_user_picker_area(state: &AppState, area: Rect) -> Option<Rect> {
    state
        .shell_user_picker
        .as_ref()
        .map(|_| centered_rect(76, 18, area))
}
