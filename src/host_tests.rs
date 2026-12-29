//! Host-adapter tests for terminal I/O, event dispatch, and durable UI state.

use std::{
    io,
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use super::{
    Clipboard, DetailDispatchQueue, Osc52Clipboard, ResourceShellRuntime,
    ResourceShellRuntimeEvent, ShellInputRouter, ShellKeyRoute, ShellPointerRoute, handle_key,
    handle_mouse, persist_preferences, release_resource_shell, resolve_modal_key_command,
    resource_shell_output_requires_redraw,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::Color;
use tuivir::{
    application::{
        App, AppEvent, DetailView, ProviderRequest, Resource, ResourceCommand, ResourcePanel,
        ResourceShellControls, ResourceShellProcess, WorkspaceSnapshot,
    },
    application::{Command, ResourceShellEffect, ResourceShellSessionLifecycle},
    domain::{Provider, ProviderId, ResourceId, ResourcePanelId, ResourceState, TargetEnvironment},
    infrastructure::provider::ProviderDiscovery,
    infrastructure::{
        config::ReadFile,
        pane_boundary_state::{Env as StateEnv, StateStorage},
    },
    presentation::{ScreenLayout, WorkspacePanes, render_to_text, resolve_mouse},
};

#[derive(Default)]
struct RecordingState(Mutex<Vec<String>>);

impl ReadFile for RecordingState {
    fn read(&self, _: &Path) -> io::Result<String> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no saved state"))
    }
}

impl StateStorage for RecordingState {
    fn write_atomically(&self, _: &Path, contents: &str) -> io::Result<()> {
        self.0
            .lock()
            .expect("state writes")
            .push(contents.to_owned());
        Ok(())
    }
}

struct FailingState;

impl ReadFile for FailingState {
    fn read(&self, _: &Path) -> io::Result<String> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no saved state"))
    }
}

impl StateStorage for FailingState {
    fn write_atomically(&self, _: &Path, _: &str) -> io::Result<()> {
        Err(io::Error::other("disk full"))
    }
}

#[test]
fn releasing_a_resized_pane_boundary_persists_one_preference() {
    let mut app = App::new();
    let state = RecordingState::default();
    let env = StateEnv {
        home: Some("/home/me".into()),
        ..StateEnv::default()
    };

    for command in [
        Command::GrabPaneBoundary(0),
        Command::SetPaneBoundary(60),
        Command::ReleasePaneBoundary,
    ] {
        app.invoke(command);
        persist_preferences(&mut app, &env, &state);
    }

    assert_eq!(
        *state.0.lock().expect("state writes"),
        vec![r#"{"resources_percent":60}"#],
        "drag updates reach durable state only once the user lets go"
    );
}

#[test]
fn a_pane_boundary_write_failure_uses_the_normal_in_app_error() {
    let mut app = App::new();
    let env = StateEnv {
        home: Some("/home/me".into()),
        ..StateEnv::default()
    };

    app.invoke(Command::MovePaneBoundaryRight);
    persist_preferences(&mut app, &env, &FailingState);

    assert_eq!(
        app.state().command_error.as_deref(),
        Some("saving Pane Boundary failed: disk full")
    );
}

#[test]
fn a_real_pty_shell_wakes_the_host_and_keeps_its_rendered_output() {
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(1);
    runtime
        .start(
            session,
            &ResourceShellProcess::new("/bin/sh", &["-c", "printf 'hello from pty\\n'"]),
            80,
            24,
            events,
        )
        .expect("local shell starts in a PTY");

    assert!((0..3).any(|_| matches!(
        receiver.blocking_recv().expect("PTY output wakes the host"),
        ResourceShellRuntimeEvent::OutputReady { session_id } if session_id == session
    )));
    assert!(
        runtime
            .screen(session)
            .expect("live session screen")
            .lines
            .into_iter()
            .flatten()
            .any(|cell| cell.text == "h")
    );
    runtime.stop(session);
}

/// A Resource Shell Session keeps draining while its Resource is hidden, but
/// its coalesced PTY wakeup must not ask the host to redraw invisible content.
#[test]
fn hidden_resource_shell_output_does_not_request_a_redraw() {
    let mut app = app_on_workspace(two_containers());
    app.invoke(Command::OpenShell);
    let session_id = app.state().resource_shell_sessions[0].id;
    app.update(AppEvent::ResourceShellStarted { session_id });
    app.invoke(Command::ToggleResourceShellSize);

    app.invoke(Command::SelectResource {
        panel: 0,
        resource: 1,
    });

    assert!(
        !resource_shell_output_requires_redraw(&app, session_id),
        "a session for a Resource outside the visible Shell Detail View stays hidden"
    );

    app.invoke(Command::SelectResource {
        panel: 0,
        resource: 0,
    });
    app.invoke(Command::ActivateDetailView(2));
    assert!(resource_shell_output_requires_redraw(&app, session_id));
}

/// A continuously writing hidden session must continue updating its private
/// terminal while its one outstanding wakeup prevents redraw pressure from
/// growing with PTY output volume.
#[test]
fn continuous_hidden_resource_shell_output_stays_coalesced() {
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(11);
    runtime
        .start(
            session,
            &ResourceShellProcess::new("/bin/sh", &["-c", "while :; do printf x; done"]),
            80,
            24,
            events,
        )
        .expect("continuous local shell starts in a PTY");

    assert!(matches!(
        receiver.blocking_recv().expect("first output wakeup"),
        ResourceShellRuntimeEvent::OutputReady { session_id } if session_id == session
    ));
    thread::sleep(Duration::from_millis(50));
    assert!(
        runtime
            .screen(session)
            .expect("hidden session remains emulated")
            .lines
            .into_iter()
            .flatten()
            .any(|cell| cell.text == "x"),
        "PTY output continues updating the hidden terminal"
    );
    assert!(
        receiver.try_recv().is_err(),
        "without a visible render acknowledgement, continuous output has one coalesced wakeup"
    );
    runtime.stop(session);
}

#[test]
fn a_real_pty_shell_keeps_colour_unicode_and_cursor_in_its_screen() {
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(8);
    runtime
        .start(
            session,
            &ResourceShellProcess::new(
                "/bin/sh",
                &["-c", "printf '\\033[31mred\\033[0m 鮫'; sleep 1"],
            ),
            80,
            24,
            events,
        )
        .expect("local shell starts in a PTY");
    let deadline = Instant::now() + Duration::from_secs(1);
    let cells = loop {
        while let Ok(event) = receiver.try_recv() {
            match event {
                ResourceShellRuntimeEvent::OutputReady { session_id } if session_id == session => {
                    runtime.acknowledge_output(session);
                }
                _ => {}
            }
        }
        let cells = runtime
            .screen(session)
            .expect("live session screen")
            .lines
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let has_red_text = cells
            .iter()
            .any(|cell| cell.text == "r" && cell.foreground == Some(Color::Red));
        let has_unicode = cells.iter().any(|cell| cell.text == "鮫");
        let has_cursor = cells.iter().any(|cell| cell.cursor);
        if has_red_text && has_unicode && has_cursor {
            break cells;
        }
        assert!(
            Instant::now() < deadline,
            "PTY did not finish emulating its colour, Unicode, and cursor output"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert!(
        cells
            .iter()
            .any(|cell| cell.text == "r" && cell.foreground == Some(Color::Red))
    );
    assert!(cells.iter().any(|cell| cell.text == "鮫"));
    assert!(cells.iter().any(|cell| cell.cursor));
    runtime.stop(session);
}

#[test]
fn a_real_pty_shell_receives_the_exact_enlarged_viewport_size() {
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(9);
    runtime
        .start(
            session,
            &ResourceShellProcess::new(
                "/bin/sh",
                &[
                    "-c",
                    "trap 'stty size' WINCH; printf ready; while :; do :; done",
                ],
            ),
            80,
            24,
            events,
        )
        .expect("local shell starts in a PTY");
    let _ = receiver.blocking_recv().expect("shell announces readiness");

    runtime
        .resize(session, 78, 23)
        .expect("the visible enlarged terminal resizes its PTY");
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if matches!(
            receiver.try_recv(),
            Ok(ResourceShellRuntimeEvent::OutputReady { session_id }) if session_id == session
        ) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let screen = runtime
        .screen(session)
        .expect("live Resource Shell Session screen")
        .lines
        .into_iter()
        .flatten()
        .map(|cell| cell.text)
        .collect::<String>();
    assert!(screen.contains("23 78"), "terminal screen: {screen:?}");
    runtime.stop(session);
}

#[test]
fn btop_stays_renderable_across_repeated_resource_shell_resizes() {
    if std::process::Command::new("btop")
        .arg("--version")
        .output()
        .is_err()
    {
        // `btop` is an optional real-PTY acceptance program, not a Tuivir
        // runtime dependency. CI images without it still exercise the
        // portable PTY resize assertion above.
        return;
    }
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(10);
    runtime
        .start(
            session,
            &ResourceShellProcess::new("btop", &[]),
            80,
            24,
            events,
        )
        .expect("btop starts in a Resource Shell Session PTY");
    let _ = receiver.blocking_recv().expect("btop wakes the host");

    for (columns, rows) in [(60, 18), (100, 30), (78, 23), (80, 24)] {
        runtime
            .resize(session, columns, rows)
            .expect("each layout transition resizes btop's PTY");
    }

    let screen = runtime.screen(session).expect("btop remains renderable");
    assert_eq!(screen.lines.len(), 24);
    assert_eq!(screen.lines[0].len(), 80);
    runtime.stop(session);
}

#[test]
fn stopping_a_live_session_forgets_and_reaps_its_pty() {
    let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(2);
    runtime
        .start(
            session,
            &ResourceShellProcess::new("/bin/sh", &["-c", "sleep 30"]),
            80,
            24,
            events,
        )
        .expect("local shell starts in a PTY");

    runtime.stop(session);
    assert!(runtime.screen(session).is_none());
}

/// A Provider CLI that ignores its graceful hangup must not keep Tuivir alive
/// indefinitely. Cleanup signals its whole process group, escalates within a
/// short bound, and joins the PTY event loop before terminal restoration.
#[test]
fn stopping_a_stubborn_resource_shell_session_escalates_and_reaps_its_process_group() {
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut runtime = ResourceShellRuntime::default();
    let session = tuivir::application::ResourceShellSessionId::new(12);
    runtime
        .start(
            session,
            &ResourceShellProcess::new(
                "/bin/sh",
                &[
                    "-c",
                    "trap '' HUP TERM; /bin/sh -c 'trap \"\" HUP TERM; printf ready; while :; do :; done' & wait",
                ],
            ),
            80,
            24,
            events,
        )
        .expect("local shell starts in a PTY");
    let process_group_id = runtime
        .process_group_id(session)
        .expect("live session process group");
    assert!(matches!(
        receiver.blocking_recv(),
        Some(ResourceShellRuntimeEvent::OutputReady { session_id }) if session_id == session
    ));

    let started = Instant::now();
    runtime.stop(session);

    assert!(
        started.elapsed() < Duration::from_secs(1),
        "stubborn session cleanup exceeded its bounded grace period"
    );
    assert!(runtime.screen(session).is_none());
    assert!(
        !ResourceShellRuntime::process_group_is_alive(process_group_id),
        "the stubborn child process group was reaped"
    );
}

/// Quit is a host concern only after application state has obtained explicit
/// consent to end a live Resource Shell Session. Cancellation leaves the PTY
/// usable; confirmation schedules its cleanup before terminal restoration.
#[test]
fn live_resource_shell_quit_waits_for_confirmation_before_host_exit() {
    let mut app = app_on_a_loaded_workspace();
    app.invoke(Command::OpenShell);
    let session_id = app.state().resource_shell_sessions[0].id;
    app.update(AppEvent::ResourceShellStarted { session_id });
    let _ = app.take_resource_shell_effects();

    let (control, requests) = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
    );

    assert_eq!(control, super::ShellControl::Continue);
    assert!(requests.is_empty());
    assert!(app.state().confirmation.is_some());

    let (control, _) = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE),
    );
    assert_eq!(control, super::ShellControl::Continue);
    assert_eq!(
        app.state().resource_shell_sessions[0].lifecycle,
        ResourceShellSessionLifecycle::Running
    );

    let _ = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
    );
    let (control, _) = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE),
    );

    assert_eq!(control, super::ShellControl::Quit);
    assert_eq!(
        app.take_resource_shell_effects(),
        vec![ResourceShellEffect::Stop { session_id }]
    );
}

/// Without a live Resource Shell Session, Quit reaches the host directly and
/// does not raise a confirmation surface.
#[test]
fn quit_without_a_resource_shell_session_exits_without_confirmation() {
    let mut app = app_on_a_loaded_workspace();

    let (control, requests) = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
    );

    assert_eq!(control, super::ShellControl::Quit);
    assert!(requests.is_empty());
    assert!(app.state().confirmation.is_none());
}

/// A Quit modal owns Enter even after `Ctrl-B q` released the visible shell.
/// The host must confirm rather than refocus the terminal and send it a line.
#[test]
fn quit_confirmation_claims_enter_before_an_unfocused_resource_shell() {
    let mut app = app_on_a_loaded_workspace();
    app.invoke(Command::OpenShell);
    let session_id = app.state().resource_shell_sessions[0].id;
    app.update(AppEvent::ResourceShellStarted { session_id });
    app.invoke(Command::Quit);

    assert_eq!(
        resolve_modal_key_command(&app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        Some(Command::Confirm)
    );
}

#[test]
fn ctrl_t_q_releases_a_resource_shell_sessions_keyboard_focus() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route(session, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE)),
        ShellKeyRoute::ToPty(bytes) if bytes == b"l"
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)
        ),
        ShellKeyRoute::Released
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)
        ),
        ShellKeyRoute::ToTuivir
    ));
}

#[test]
fn ctrl_t_z_toggles_the_resource_shell_sessions_size_without_reaching_its_pty() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE)
        ),
        ShellKeyRoute::ToggleSize
    ));
}

#[test]
fn releasing_an_enlarged_resource_shell_restores_the_details_presentation() {
    let mut app = app_on_a_loaded_workspace();
    app.invoke(Command::OpenShell);
    let session = app.state().resource_shell_sessions[0].id;

    assert!(app.state().enlarged_resource_shell_session().is_some());
    assert!(release_resource_shell(&mut app).is_empty());
    assert!(app.state().enlarged_resource_shell_session().is_none());
    assert_eq!(app.state().resource_shell_sessions[0].id, session);
}

#[test]
fn ctrl_t_q_restores_an_enlarged_session_after_its_process_exits() {
    let mut app = app_on_a_loaded_workspace();
    app.invoke(Command::OpenShell);
    let session = app.state().resource_shell_sessions[0].id;
    app.update(AppEvent::ResourceShellExited {
        session_id: session,
    });
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route_without_terminal(
            session,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        router.route_without_terminal(
            session,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)
        ),
        ShellKeyRoute::Released
    ));
    assert!(release_resource_shell(&mut app).is_empty());
    assert!(app.state().enlarged_resource_shell_session().is_none());
}

#[test]
fn repeating_ctrl_t_sends_one_literal_prefix_to_the_resource_shell_session() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToPty(bytes) if bytes == [0x14]
    ));
}

#[test]
fn a_prefix_followed_by_an_unrecognised_key_reaches_the_resource_shell_session() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        router.route(session, KeyEvent::new(KeyCode::F(13), KeyModifiers::NONE)),
        ShellKeyRoute::ToPty(bytes) if bytes == b"\x14\x1b[25~"
    ));
}

#[test]
fn a_function_key_can_be_the_configured_shell_prefix() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::new(ResourceShellControls::new(
        tuivir::application::Key::parse("f5").expect("f5 is a key"),
        vec![tuivir::application::Key::parse("x").expect("x is a key")],
        vec![],
    ));

    assert!(matches!(
        router.route(session, KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE)),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)
        ),
        ShellKeyRoute::Released
    ));
}

#[test]
fn ctrl_b_is_forwarded_without_a_compatibility_prefix() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToPty(bytes) if bytes == [0x02]
    ));
}

#[test]
fn modified_and_named_shell_prefixes_forward_their_exact_terminal_bytes() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut alt_router = ShellInputRouter::new(ResourceShellControls::new(
        tuivir::application::Key::parse("alt+x").expect("alt+x is a key"),
        vec![tuivir::application::Key::parse("q").expect("q is a key")],
        vec![],
    ));

    assert!(matches!(
        alt_router.route(
            session,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        alt_router.route(
            session,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)
        ),
        ShellKeyRoute::ToPty(bytes) if bytes == b"\x1bx"
    ));
    assert!(matches!(
        alt_router.route(
            session,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        alt_router.route(session, KeyEvent::new(KeyCode::F(13), KeyModifiers::NONE)),
        ShellKeyRoute::ToPty(bytes) if bytes == b"\x1bx\x1b[25~"
    ));

    let mut backtab_router = ShellInputRouter::new(ResourceShellControls::new(
        tuivir::application::Key::parse("shift+tab").expect("shift+tab is a key"),
        vec![tuivir::application::Key::parse("q").expect("q is a key")],
        vec![],
    ));
    assert!(matches!(
        backtab_router.route(
            session,
            KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)
        ),
        ShellKeyRoute::ToTuivir
    ));
    assert!(matches!(
        backtab_router.route(session, KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)),
        ShellKeyRoute::ToPty(bytes) if bytes == b"\x1b[Z"
    ));
}

#[test]
fn focused_resource_shell_session_receives_escape_ctrl_c_and_function_keys() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();

    assert!(matches!(
        router.route(session, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        ShellKeyRoute::ToPty(bytes) if bytes == [0x1b]
    ));
    assert!(matches!(
        router.route(
            session,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)
        ),
        ShellKeyRoute::ToPty(bytes) if bytes == [0x03]
    ));
    assert!(matches!(
        router.route(session, KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE)),
        ShellKeyRoute::ToPty(bytes) if bytes == b"\x1bOP"
    ));
}

#[test]
fn multiline_unicode_paste_uses_the_resource_shell_sessions_bracketed_paste_mode() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();
    let _ = router.route(
        session,
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
    );

    assert!(matches!(
        router.route_paste(session, "first\n鮫", true),
        ShellKeyRoute::ToPty(bytes) if bytes == b"\x1b[200~first\n\xe9\xae\xab\x1b[201~"
    ));
    assert!(matches!(
        router.route_paste(session, "first\n鮫", false),
        ShellKeyRoute::ToPty(bytes) if bytes == "first\n鮫".as_bytes()
    ));
}

#[test]
fn a_focused_resource_shell_session_receives_mouse_coordinates_relative_to_its_viewport() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();
    let _ = router.route(
        session,
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
    );

    assert!(matches!(
        router.route_mouse(
            session,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 12,
                row: 23,
                modifiers: KeyModifiers::NONE,
            },
            Rect::new(10, 20, 40, 10),
            true,
            true,
        ),
        ShellPointerRoute::ToPty(bytes) if bytes == b"\x1b[<0;3;4M"
    ));
}

#[test]
fn a_resource_shell_routes_mouse_events_outside_its_viewport_to_tuivir() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();
    let _ = router.route(
        session,
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
    );

    assert!(matches!(
        router.route_mouse(
            session,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 9,
                row: 20,
                modifiers: KeyModifiers::NONE,
            },
            Rect::new(10, 20, 40, 10),
            true,
            true,
        ),
        ShellPointerRoute::ToTuivir
    ));
}

#[test]
fn dragging_or_wheeling_without_mouse_reporting_selects_or_scrolls_without_shell_input() {
    let session = tuivir::application::ResourceShellSessionId::new(7);
    let mut router = ShellInputRouter::default();
    let area = Rect::new(10, 20, 40, 10);

    assert!(matches!(
        router.route_mouse(
            session,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 12,
                row: 23,
                modifiers: KeyModifiers::NONE,
            },
            area,
            false,
            false,
        ),
        ShellPointerRoute::None
    ));
    assert!(matches!(
        router.route_mouse(
            session,
            MouseEvent {
                kind: MouseEventKind::Drag(MouseButton::Left),
                column: 15,
                row: 24,
                modifiers: KeyModifiers::NONE,
            },
            area,
            false,
            false,
        ),
        ShellPointerRoute::Select {
            start: (2, 3),
            end: (5, 4)
        }
    ));
    assert!(matches!(
        router.route_mouse(
            session,
            MouseEvent {
                kind: MouseEventKind::ScrollUp,
                column: 12,
                row: 23,
                modifiers: KeyModifiers::NONE,
            },
            area,
            false,
            false,
        ),
        ShellPointerRoute::Scroll { lines: 3 }
    ));
}

fn docker_discovery() -> ProviderDiscovery {
    ProviderDiscovery::new(
        Provider::new(
            ProviderId::new("docker"),
            "Docker",
            Some(TargetEnvironment::new("desktop-linux")),
            None,
        ),
        None,
    )
}

fn detail_request(resource_id: &str) -> ProviderRequest {
    ProviderRequest::LoadResourceDetails {
        request_id: tuivir::application::ProviderRequestId::new(1),
        provider_id: ProviderId::new("docker"),
        target: tuivir::domain::ResourceTarget::new(
            ResourcePanelId::new("containers"),
            ResourceId::new(resource_id),
        ),
        view_id: tuivir::domain::DetailViewId::new("logs"),
    }
}

#[test]
fn clipboard_adapter_emits_osc_52_for_exact_text() {
    let mut clipboard = Osc52Clipboard(Vec::new());
    clipboard.copy("a\nb").expect("clipboard write");
    assert_eq!(clipboard.0, b"\x1b]52;c;YQpi\x07");
}

#[test]
fn a_navigation_burst_dispatches_only_the_detail_view_where_selection_settles() {
    let quiet_period = Duration::from_millis(75);
    let started = Instant::now();
    let mut dispatch = DetailDispatchQueue::new(quiet_period);
    let refresh = ProviderRequest::RefreshWorkspace {
        request_id: tuivir::application::ProviderRequestId::new(2),
        provider_id: ProviderId::new("docker"),
    };

    assert_eq!(
        dispatch.accept(started, detail_request("container-a")),
        None
    );
    assert_eq!(
        dispatch.accept(started, refresh.clone()),
        Some(refresh),
        "refresh work remains immediate"
    );
    assert!(
        dispatch
            .accept(
                started + Duration::from_millis(20),
                detail_request("container-b"),
            )
            .is_none()
    );
    assert!(
        dispatch
            .take_ready(started + Duration::from_millis(94))
            .is_none()
    );
    assert_eq!(
        dispatch.take_ready(started + Duration::from_millis(95)),
        Some(detail_request("container-b")),
    );
}

/// One running container, carrying the Resource Shell Session Docker offers inside
/// it.
fn running_container() -> WorkspaceSnapshot {
    WorkspaceSnapshot {
        panels: vec![ResourcePanel {
            id: ResourcePanelId::new("containers"),
            title: "Containers".to_owned(),
            detail_views: vec![DetailView::new("logs", "Logs")],
            resources: vec![Resource {
                id: ResourceId::new("container-a"),
                name: "api".to_owned(),
                secondary_text: None,
                status: Some("running".to_owned()),
                state: Some(ResourceState::Running),
                fields: vec![("Image", "nginx:1.27".to_owned())],
                snapshot_details: Vec::new(),
                available_commands: &[ResourceCommand::Stop],
                shell: Some(ResourceShellProcess::new(
                    "docker",
                    &["exec", "-it", "container-a", "/bin/sh"],
                )),
            }],
        }],
    }
}

/// The same Workspace with a second container, so a click can land on a
/// Resource that is not already selected.
fn two_containers() -> WorkspaceSnapshot {
    let mut snapshot = running_container();
    let first = snapshot.panels[0].resources[0].clone();
    snapshot.panels[0].resources.push(Resource {
        id: ResourceId::new("container-b"),
        name: "worker".to_owned(),
        ..first
    });
    snapshot
}

/// An application sitting on a loaded Docker Workspace, with nothing pending.
fn app_on_a_loaded_workspace() -> App {
    app_on_workspace(running_container())
}

fn app_on_workspace(snapshot: WorkspaceSnapshot) -> App {
    let mut app = App::new();
    let requests = app.update(docker_discovery().into_event());
    let ProviderRequest::RefreshWorkspace {
        request_id,
        provider_id,
    } = requests.into_iter().next().expect("an initial refresh")
    else {
        panic!("discovery refreshes the Active Workspace");
    };
    app.update(AppEvent::RefreshCompleted {
        request_id,
        provider_id,
        result: Ok(snapshot),
    });
    app
}

fn click(app: &mut App, layout: &ScreenLayout, column: u16, row: u16) -> Vec<ProviderRequest> {
    pointer(
        app,
        layout,
        MouseEventKind::Down(MouseButton::Left),
        column,
        row,
    )
}

fn pointer(
    app: &mut App,
    layout: &ScreenLayout,
    kind: MouseEventKind,
    column: u16,
    row: u16,
) -> Vec<ProviderRequest> {
    handle_mouse(
        app,
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        },
        Some(layout),
    )
}

/// One whole gesture through the terminal's own event type: take hold of the
/// Pane Boundary, carry it, and let go.
///
/// Grabbing must not focus the Resource Panel the boundary's left column sits
/// in, and a drag after the release must find nothing to move.
#[test]
fn a_whole_drag_gesture_resizes_the_panes_and_then_lets_go() {
    let mut app = app_on_workspace(two_containers());
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 80, 24));
    let boundary = layout
        .panes
        .as_ref()
        .expect("a Provider Workspace is active")
        .pane_boundary;
    let row = boundary.y + 2;
    let focus_before = app.state().focused_pane;

    pointer(
        &mut app,
        &layout,
        MouseEventKind::Down(MouseButton::Left),
        boundary.x,
        row,
    );

    assert_eq!(
        app.state().focused_pane,
        focus_before,
        "taking hold of the boundary is not focusing the Pane behind it"
    );

    pointer(
        &mut app,
        &layout,
        MouseEventKind::Drag(MouseButton::Left),
        51,
        row,
    );

    assert_eq!(
        app.state().pane_boundary.resources_percent(),
        65,
        "column 51 ends a Resources column 52 of the 80 the Workspace has"
    );

    pointer(
        &mut app,
        &layout,
        MouseEventKind::Up(MouseButton::Left),
        51,
        row,
    );
    pointer(
        &mut app,
        &layout,
        MouseEventKind::Drag(MouseButton::Left),
        30,
        row,
    );

    assert_eq!(
        app.state().pane_boundary.resources_percent(),
        65,
        "a drag after the release carries nothing"
    );
}

/// A clicked Resource starts on its snapshot-backed Overview, so selecting it
/// never asks the Provider to load a hidden Detail View Tab.
#[test]
fn clicking_a_resource_row_selects_it_without_loading_hidden_details() {
    let mut app = app_on_workspace(two_containers());
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 80, 24));
    let panes = layout.panes.as_ref().expect("a Workspace is active");
    let (_, row) = panes.resource_rows[0][1];

    let requests = click(&mut app, &layout, row.x, row.y);

    assert_eq!(
        app.state().focused_pane,
        tuivir::application::FocusedPane::Resources,
        "clicking a Resource focuses the Panel holding it"
    );
    assert!(requests.is_empty(), "unexpected requests: {requests:?}");
    assert!(render_to_text(app.state(), 80, 24).contains("Overview"));
}

#[test]
fn clicking_a_provider_workspace_makes_it_active() {
    let mut app = app_on_a_loaded_workspace();
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 80, 24));
    let workspace = layout.provider_workspaces[0];

    click(&mut app, &layout, workspace.x, workspace.y);

    assert_eq!(app.state().active_provider, Some(0));
    assert_eq!(
        app.state().focused_pane,
        tuivir::application::FocusedPane::Resources
    );
}

/// Pointing is not focusing: the wheel moves what is under the pointer and
/// leaves the keyboard exactly where the user left it.
#[test]
fn the_wheel_scrolls_without_moving_keyboard_focus() {
    let mut app = app_on_a_loaded_workspace();
    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
    );
    let focus_before = app.state().focused_pane;
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 80, 24));
    let panel = layout
        .panes
        .as_ref()
        .expect("a Workspace is active")
        .resource_panels[0];

    handle_mouse(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: panel.x + 1,
            row: panel.y + 1,
            modifiers: KeyModifiers::NONE,
        },
        Some(&layout),
    );

    assert_eq!(
        app.state().focused_pane,
        focus_before,
        "the wheel never changes which Pane the keyboard drives"
    );
}

/// A modal owns the screen, so a click meant for it must not reach the
/// Provider Workspaces drawn underneath.
#[test]
fn a_click_on_an_open_overlay_changes_nothing_beneath_it() {
    let mut app = app_on_a_loaded_workspace();
    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE),
    );
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 80, 24));
    assert!(layout.overlay.is_some(), "the help overlay is open");
    let focus_before = app.state().focused_pane;
    let workspace = layout.provider_workspaces[0];

    click(&mut app, &layout, workspace.x, workspace.y);

    assert_eq!(app.state().focused_pane, focus_before);
}

/// Every region resolves to the Command it means, with no terminal involved.
#[test]
fn mouse_routing_resolves_each_region_without_a_terminal() {
    let layout = ScreenLayout {
        area: Rect::new(0, 0, 80, 24),
        provider_bar: Rect::new(0, 0, 80, 1),
        workspace: Rect::new(0, 1, 80, 22),
        status: Rect::new(0, 23, 80, 0),
        provider_selector: Rect::new(0, 0, 2, 1),
        active_metadata: None,
        minimum_size: None,
        provider_workspaces: vec![Rect::new(10, 0, 6, 1), Rect::new(2, 0, 8, 1)],
        panes: Some(WorkspacePanes {
            resources: Rect::new(0, 1, 10, 5),
            resource_panels: vec![Rect::new(0, 1, 10, 5)],
            resource_rows: vec![vec![(3, Rect::new(1, 2, 8, 1))]],
            details: Rect::new(10, 1, 20, 5),
            detail_content: Rect::new(11, 3, 18, 2),
            detail_views: vec![Rect::new(12, 2, 8, 1)],
            detail_title: Rect::default(),
            detail_state: Rect::default(),
            detail_meta: Rect::default(),
            detail_tabs_collapsed: false,
            pane_boundary: Rect::new(9, 1, 2, 5),
        }),
        overlay: None,
        resource_shell: None,
        configuration: None,
    };

    assert_eq!(
        resolve_mouse(&layout, press(3, 0), None),
        Some(Command::ActivateProviderWorkspace(1))
    );
    assert_eq!(
        resolve_mouse(&layout, press(2, 2), None),
        Some(Command::SelectResource {
            panel: 0,
            resource: 3
        })
    );
    assert_eq!(
        resolve_mouse(&layout, press(13, 2), None),
        Some(Command::ActivateDetailView(0))
    );
    assert_eq!(
        resolve_mouse(&layout, press(14, 3), None),
        Some(Command::BeginDetailsSelection {
            point: tuivir::application::DetailSelectionPoint::Text { line: 0, column: 3 }
        })
    );
    assert_eq!(
        resolve_mouse(
            &layout,
            tuivir::presentation::MouseInput {
                action: tuivir::presentation::MouseAction::Drag,
                column: 16,
                row: 4,
            },
            None,
        ),
        Some(Command::ExtendDetailsSelection {
            point: tuivir::application::DetailSelectionPoint::Text { line: 1, column: 5 },
            scroll: 0
        })
    );
    assert_eq!(
        resolve_mouse(&layout, press(29, 5), None),
        Some(Command::FocusDetails)
    );
    assert_eq!(resolve_mouse(&layout, press(79, 23), None), None);
}

fn press(column: u16, row: u16) -> tuivir::presentation::MouseInput {
    tuivir::presentation::MouseInput {
        action: tuivir::presentation::MouseAction::Press,
        column,
        row,
    }
}

#[test]
fn mouse_detail_click_focuses_details_without_live_terminal() {
    let mut app = App::new();
    let layout = ScreenLayout {
        area: Rect::new(0, 0, 80, 24),
        provider_bar: Rect::new(0, 0, 80, 0),
        workspace: Rect::new(0, 1, 80, 22),
        status: Rect::new(0, 23, 80, 0),
        provider_selector: Rect::new(0, 0, 0, 0),
        active_metadata: None,
        minimum_size: None,
        provider_workspaces: Vec::new(),
        panes: Some(WorkspacePanes {
            resources: Rect::new(0, 1, 0, 0),
            resource_panels: Vec::new(),
            resource_rows: Vec::new(),
            details: Rect::new(0, 1, 0, 0),
            detail_content: Rect::default(),
            detail_views: vec![Rect::new(0, 0, 8, 1)],
            detail_title: Rect::default(),
            detail_state: Rect::default(),
            detail_meta: Rect::default(),
            detail_tabs_collapsed: false,
            pane_boundary: Rect::new(0, 1, 0, 0),
        }),
        overlay: None,
        resource_shell: None,
        configuration: None,
    };
    handle_mouse(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 1,
            row: 0,
            modifiers: KeyModifiers::NONE,
        },
        Some(&layout),
    );
    assert_eq!(
        app.state().focused_pane,
        tuivir::application::FocusedPane::Details
    );
}

#[test]
fn guest_acknowledgement_distinguishes_launch_failure_from_a_nonzero_shell_exit() {
    use tuivir::application::ResourceShellSessionId;
    for (source, failure) in [
        ("printf 'permission denied\\n'; exit 70", true),
        ("printf '\\033]2;tuivir-shell-ready\\007'; exit 70", false),
    ] {
        let mut runtime = ResourceShellRuntime::default();
        let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let session_id = ResourceShellSessionId::new(99);
        let process = ResourceShellProcess::new("/bin/sh", &["-c", source])
            .with_startup_marker("tuivir-shell-ready");
        runtime.start(session_id, &process, 80, 24, events).unwrap();
        while !matches!(
            receiver.blocking_recv(),
            Some(ResourceShellRuntimeEvent::Exited { .. })
        ) {}
        let reason = runtime.startup_failure(session_id);
        assert_eq!(reason.is_some(), failure);
        if let Some(reason) = reason {
            assert!(reason.contains("permission denied"));
        }
        runtime.stop(session_id);
    }
}

#[test]
fn shell_account_picker_is_rendered_above_live_terminal_output() {
    use ratatui::{Terminal, backend::TestBackend};
    let mut snapshot = two_containers();
    snapshot.panels[0].resources[0].shell =
        Some(ResourceShellProcess::new("fixture", &["shell"]).with_user_selection());
    let mut app = app_on_workspace(snapshot);
    app.invoke(Command::OpenShellAs);
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal
        .draw(|frame| {
            let layout = ScreenLayout::measure(app.state(), frame.area());
            tuivir::presentation::render_with_layout(app.state(), frame, &layout);
            // The host paints the actual PTY after the application frame.
            frame.render_widget(
                ratatui::widgets::Paragraph::new("terminal output"),
                frame.area(),
            );
            tuivir::presentation::render_overlays(app.state(), frame);
        })
        .unwrap();
    let screen: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect();
    assert!(screen.contains("Shell account"));
    assert!(screen.contains("Listing accounts"));
}

#[test]
fn modal_overlays_prevent_mouse_routing_to_a_live_shell() {
    let mut app = app_on_workspace(two_containers());
    app.invoke(Command::OpenShell);
    let session_id = app.state().resource_shell_sessions[0].id;
    app.update(AppEvent::ResourceShellStarted { session_id });
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 30));
    assert!(super::resource_shell_pointer_view(&app, Some(&layout)).is_some());
    app.invoke(Command::Quit);
    let layout = ScreenLayout::measure(app.state(), layout.area);
    assert!(super::resource_shell_pointer_view(&app, Some(&layout)).is_none());
}

#[tokio::test]
async fn an_incus_interactive_exec_failure_is_reported_after_a_successful_check() {
    use std::{future::Future, pin::Pin};
    use tuivir::infrastructure::{
        process::{CliRunner, ProcessError, ProcessOutput, ProcessSpec},
        provider::{IncusWorkspace, ProviderWorkspace},
    };
    struct VerifiedAccount;
    impl CliRunner for VerifiedAccount {
        fn run<'a>(
            &'a self,
            _: ProcessSpec,
        ) -> Pin<Box<dyn Future<Output = Result<ProcessOutput, ProcessError>> + Send + 'a>>
        {
            Box::pin(async {
                Ok(ProcessOutput {
                    stdout: "TUIVIR_SHELL_VERIFIED".into(),
                    stderr: String::new(),
                })
            })
        }
    }
    let target = tuivir::domain::ResourceTarget::new(
        ResourcePanelId::new("instances"),
        ResourceId::new("web"),
    );
    let launch = IncusWorkspace
        .shell_as(&VerifiedAccount, &target, "worker")
        .await
        .unwrap();
    let source = launch.args().last().unwrap();
    // The account's login shell changed between verification and execution.
    let process = ResourceShellProcess::new(
        "/bin/sh",
        &[
            "-c",
            "SHELL=/missing-tuivir-shell; export SHELL; exec /bin/sh -c \"$1\"",
            "tuivir",
            source,
        ],
    )
    .with_startup_marker(launch.startup_marker().unwrap());
    let mut runtime = ResourceShellRuntime::default();
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let session_id = tuivir::application::ResourceShellSessionId::new(101);
    runtime
        .start(session_id, &process, 100, 24, events)
        .unwrap();
    while !matches!(
        receiver.recv().await,
        Some(ResourceShellRuntimeEvent::Exited { .. })
    ) {}
    let error = runtime
        .startup_failure(session_id)
        .expect("failed exec must be a launch failure");
    assert!(error.contains("missing-tuivir-shell"), "{error}");
    runtime.stop(session_id);

    let process = ResourceShellProcess::new(
        "/bin/sh",
        &[
            "-c",
            "SHELL=/bin/sh; export SHELL; exec /bin/sh -c \"$1\"",
            "tuivir",
            source,
        ],
    )
    .with_startup_marker(launch.startup_marker().unwrap());
    let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    runtime
        .start(session_id, &process, 100, 24, events)
        .unwrap();
    runtime.write(session_id, b"exit 127\n".to_vec()).unwrap();
    while !matches!(
        receiver.recv().await,
        Some(ResourceShellRuntimeEvent::Exited { .. })
    ) {}
    assert_eq!(
        runtime.startup_failure(session_id),
        None,
        "a real shell exit discards the launch trap"
    );
    runtime.stop(session_id);
}

#[test]
fn palette_claims_input_before_a_visible_resource_shell() {
    let mut app = app_on_a_loaded_workspace();
    app.invoke(Command::OpenShell);
    let session_id = app.state().resource_shell_sessions[0].id;
    app.update(AppEvent::ResourceShellStarted { session_id });
    let mut router = ShellInputRouter::default();
    for character in [':', '?'] {
        assert!(
            matches!(router.route(session_id, KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
            ShellKeyRoute::ToPty(bytes) if bytes == character.to_string().as_bytes())
        );
    }
    app.invoke(Command::ToggleCommandPalette);
    assert!(
        app.state()
            .keyboard_running_resource_shell_session()
            .is_none()
    );
    for code in [KeyCode::Enter, KeyCode::Char('r'), KeyCode::Esc] {
        assert!(resolve_modal_key_command(&app, KeyEvent::new(code, KeyModifiers::NONE)).is_some());
    }
    let layout = ScreenLayout::measure(app.state(), Rect::new(0, 0, 100, 24));
    assert!(layout.overlay.is_some());
}
