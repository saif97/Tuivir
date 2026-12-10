use ratatui::{Terminal, backend::TestBackend, layout::Rect, style::Modifier};
use tuivir::{
    application::{App, Command, DetailView, Resource, ResourcePanel, WorkspaceSnapshot},
    domain::{
        Provider, ProviderId, ProviderVersion, ResourceId, ResourcePanelId, ResourceState,
        TargetEnvironment,
    },
    infrastructure::provider::ProviderDiscovery,
    presentation::{ScreenLayout, render, render_to_text},
};

mod common;

fn workspace(counts: &[usize]) -> App {
    let mut app = App::new();
    common::ready_workspace(
        &mut app,
        ProviderDiscovery::new(
            Provider::new(
                ProviderId::new("fixture"),
                "Fixture",
                Some(TargetEnvironment::new("local")),
                Some(ProviderVersion::new("1.2.3")),
            ),
            None,
        ),
        WorkspaceSnapshot {
            panels: counts
                .iter()
                .enumerate()
                .map(|(panel, count)| ResourcePanel {
                    id: ResourcePanelId::new(format!("panel-{panel}")),
                    title: ["Containers", "Images", "Volumes"]
                        .get(panel)
                        .unwrap_or(&"Resources")
                        .to_string(),
                    detail_views: vec![
                        DetailView::new("logs", "Logs"),
                        DetailView::new("stats", "Stats"),
                    ],
                    resources: (0..*count)
                        .map(|index| Resource {
                            id: ResourceId::new(format!("{panel}-{index}")),
                            name: format!("resource-{panel}-{index}"),
                            secondary_text: None,
                            status: Some("Up 2 hours".into()),
                            state: Some(ResourceState::Running),
                            fields: vec![
                                ("Image", "alpine:3.21".into()),
                                ("Status", "Up 2 hours".into()),
                            ],
                            snapshot_details: vec![],
                            available_commands: &[],
                            shell: None,
                        })
                        .collect(),
                })
                .collect(),
        },
    );
    app
}

#[test]
fn resource_panels_have_rounded_frames_with_selection_counts_in_the_border() {
    let mut app = workspace(&[7]);
    app.invoke(Command::SelectNext);
    let state = app.state();
    let panes = ScreenLayout::measure(state, Rect::new(0, 0, 100, 24))
        .panes
        .unwrap();
    let area = panes.resource_panels[0];
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal.draw(|frame| render(state, frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let top = (area.x..area.right())
        .map(|x| buffer[(x, area.y)].symbol())
        .collect::<String>();
    assert!(top.starts_with("╭ 2 Containers "), "{top}");
    assert!(top.ends_with(" 2/7 ╮"), "{top}");
    assert_eq!(buffer[(area.x, area.y + 1)].symbol(), "│");
    assert_eq!(buffer[(area.x, area.bottom() - 1)].symbol(), "╰");
    assert!(
        buffer[(area.x + 2, area.y)]
            .modifier
            .contains(Modifier::BOLD)
    );
    let screen = render_to_text(state, 100, 24);
    assert!(screen.contains("resource-0-1"));
}

#[test]
fn resource_panels_share_spare_rows_evenly_after_fitting_their_content() {
    let app = workspace(&[7, 2, 0]);
    let panes = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 24))
        .panes
        .unwrap();
    assert_eq!(
        panes
            .resource_panels
            .iter()
            .map(|area| area.height)
            .collect::<Vec<_>>(),
        [11, 6, 5]
    );
    assert_eq!(
        panes.resource_panels.last().unwrap().bottom(),
        panes.resources.bottom()
    );
    for (panel, rows) in panes.resource_rows.iter().enumerate() {
        for (resource, area) in rows {
            let screen = render_to_text(app.state(), 100, 24);
            let line = screen.lines().nth(area.y as usize).unwrap();
            assert!(
                line.contains(&format!("resource-{panel}-{resource}")),
                "{line}"
            );
        }
    }
}

#[test]
fn short_terminals_shrink_panels_from_the_bottom_then_ask_for_more_space() {
    let app = workspace(&[7, 2, 0]);
    let panes = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 15))
        .panes
        .unwrap();
    assert_eq!(
        panes
            .resource_panels
            .iter()
            .map(|area| area.height)
            .collect::<Vec<_>>(),
        [7, 3, 3]
    );
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 10));
    let screen = render_to_text(app.state(), 100, 10);
    assert!(screen.contains("Terminal too small"), "{screen}");
    assert!(screen.contains("41×11"), "{screen}");
    assert!(layout.panes.is_none(), "hidden rows must not accept clicks");
    assert_eq!(app.state().pane_boundary.resources_percent(), 36);
}

#[test]
fn the_default_split_leaves_a_gap_that_can_be_dragged_from_either_border() {
    let app = workspace(&[1]);
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 24));
    let panes = layout.panes.as_ref().unwrap();
    assert_eq!(panes.resources.width, 36);
    assert_eq!(panes.details.x, 37);
    assert_eq!(panes.pane_boundary, Rect::new(35, 1, 3, 22));
    for offset in 0..3 {
        let input = tuivir::presentation::MouseInput {
            action: tuivir::presentation::MouseAction::Press,
            column: 35 + offset,
            row: 3,
        };
        assert_eq!(
            tuivir::presentation::resolve_mouse(&layout, input, None),
            Some(Command::GrabPaneBoundary(offset))
        );
        let drag = tuivir::presentation::MouseInput {
            action: tuivir::presentation::MouseAction::Drag,
            ..input
        };
        assert_eq!(
            tuivir::presentation::resolve_mouse(&layout, drag, Some(offset)),
            Some(Command::SetPaneBoundary(36))
        );
    }
}

#[test]
fn details_put_identity_and_clickable_tabs_in_the_border_above_metadata() {
    let mut app = workspace(&[1]);
    app.invoke(Command::NextDetailView);
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 180, 24));
    let panes = layout.panes.as_ref().unwrap();
    let screen = render_to_text(app.state(), 180, 24);
    let border = screen.lines().nth(panes.details.y as usize).unwrap();
    assert!(border.contains("resource-0-0"), "{border}");
    assert!(border.contains("running"), "{border}");
    assert!(border.contains("Overview"), "{border}");
    assert!(
        screen
            .lines()
            .nth((panes.details.y + 1) as usize)
            .unwrap()
            .contains("alpine:3.21 · Up 2 hours"),
        "{screen}"
    );
    for (index, area) in panes.detail_views.iter().enumerate() {
        assert_eq!(area.y, panes.details.y);
        assert_eq!(
            tuivir::presentation::resolve_mouse(
                &layout,
                tuivir::presentation::MouseInput {
                    action: tuivir::presentation::MouseAction::Press,
                    column: area.x,
                    row: area.y,
                },
                None
            ),
            Some(Command::ActivateDetailView(index))
        );
    }
}

#[test]
fn overview_shows_each_resource_field_once_below_the_border_identity() {
    let app = workspace(&[1]);
    let panes = ScreenLayout::measure(app.state(), Rect::new(0, 0, 180, 24))
        .panes
        .unwrap();
    let screen = render_to_text(app.state(), 180, 24);
    let details = screen
        .lines()
        .skip(panes.details.y as usize)
        .take(panes.details.height as usize)
        .map(|line| {
            line.chars()
                .skip(panes.details.x as usize)
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    let text = details.join("\n");
    assert_eq!(text.matches("resource-0-0").count(), 1, "{text}");
    assert_eq!(text.matches("alpine:3.21").count(), 1, "{text}");
    assert_eq!(text.matches("Up 2 hours").count(), 1, "{text}");
    assert!(details[1].contains("Image: alpine:3.21"), "{text}");
    assert!(details[2].contains("Status: Up 2 hours"), "{text}");
}

#[test]
fn narrow_details_show_only_the_active_tab_with_its_original_click_index() {
    let mut app = workspace(&[1]);
    app.invoke(Command::NextDetailView);
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 70, 24));
    let panes = layout.panes.as_ref().unwrap();
    let screen = render_to_text(app.state(), 70, 24);
    let border = screen.lines().nth(panes.details.y as usize).unwrap();
    assert!(border.contains("Logs 2/3"), "{border}");
    assert!(!border.contains("Overview"), "{border}");
    let visible = panes
        .detail_views
        .iter()
        .enumerate()
        .filter(|(_, area)| area.width > 0)
        .collect::<Vec<_>>();
    assert_eq!(visible.len(), 1);
    let (index, tab) = visible[0];
    assert_eq!(index, 1);
    assert_eq!(
        tuivir::presentation::resolve_mouse(
            &layout,
            tuivir::presentation::MouseInput {
                action: tuivir::presentation::MouseAction::Press,
                column: tab.x,
                row: tab.y,
            },
            None
        ),
        Some(Command::ActivateDetailView(1))
    );
}

#[test]
fn the_mocha_shell_uses_one_background_and_tints_the_focused_selection() {
    let app = workspace(&[1, 1]);
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 24));
    let panes = layout.panes.unwrap();
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal.draw(|frame| render(app.state(), frame)).unwrap();
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer[(99, 23)].bg, ratatui::style::Color::Rgb(30, 30, 46));
    assert_eq!(
        buffer[(panes.resources.x, panes.resources.y)].fg,
        ratatui::style::Color::Rgb(137, 180, 250)
    );
    let row = panes.resource_rows[0][0].1;
    assert_eq!(
        buffer[(row.x + 3, row.y)].bg,
        ratatui::style::Color::Rgb(53, 63, 91)
    );
    assert!(buffer[(row.x + 3, row.y)].modifier.contains(Modifier::BOLD));
    let other = panes.resource_rows[1][0].1;
    assert!(
        !buffer[(other.x + 3, other.y)]
            .modifier
            .contains(Modifier::BOLD)
    );
}

#[test]
fn terminal_and_monochrome_themes_inherit_the_terminal_background() {
    use ratatui::style::Color;
    use tuivir::application::Theme;
    let mut app = workspace(&[1]);
    for theme in [Theme::Terminal, Theme::Monochrome] {
        app.set_theme(theme);
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|frame| render(app.state(), frame)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(99, 23)].bg, Color::Reset);
        if theme == Theme::Monochrome {
            assert!(
                buffer
                    .content
                    .iter()
                    .all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset)
            );
            let panes = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 24))
                .panes
                .unwrap();
            let row = panes.resource_rows[0][0].1;
            assert!(
                buffer[(row.x + 3, row.y)]
                    .modifier
                    .contains(Modifier::REVERSED | Modifier::BOLD)
            );
        } else {
            assert_eq!(buffer[(0, 1)].fg, Color::Blue);
        }
    }
}

#[test]
fn provider_navigation_uses_padded_chips_and_drops_version_before_target() {
    let app = workspace(&[1]);
    let screen = render_to_text(app.state(), 100, 24);
    let bar = screen.lines().next().unwrap();
    assert!(bar.starts_with(" Fixture "), "{bar}");
    assert!(bar.ends_with("Target: local · 1.2.3"), "{bar}");
    let narrow = render_to_text(app.state(), 24, 24);
    let bar = narrow.lines().next().unwrap();
    assert!(bar.contains("Fixture"), "{bar}");
    assert!(bar.ends_with("Target: local"), "{bar}");
    assert!(!bar.contains("1.2.3"), "{bar}");
}

#[test]
fn the_footer_uses_plain_keys_lowercase_descriptions_and_the_configured_help_key() {
    let mut app = App::with_registry(
        tuivir::application::CommandRegistry::effective(&[("app_help".into(), vec!["f1".into()])])
            .unwrap(),
    );
    app.invoke(Command::Refresh);
    let screen = render_to_text(app.state(), 100, 24);
    let footer = screen.lines().last().unwrap();
    assert!(footer.contains("q quit"), "{footer}");
    assert!(footer.ends_with("f1 command"), "{footer}");
    assert!(!footer.contains(": command"), "{footer}");
    assert!(!footer.contains("?"), "{footer}");
}

#[test]
fn narrow_terminals_use_the_resize_message_instead_of_hiding_frame_titles() {
    let app = workspace(&[1]);
    for width in [7, 24, 30, 40] {
        let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, width, 24));
        assert!(
            layout.panes.is_none(),
            "{width} columns must use the resize fallback"
        );
        let screen = render_to_text(app.state(), width, 24);
        let message = screen.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        assert!(
            message.contains("Terminal too small") || width < 18,
            "{screen}"
        );
    }
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 41, 24));
    assert!(
        layout.panes.is_some(),
        "both Panes have their existing 20-column minimum"
    );
}
