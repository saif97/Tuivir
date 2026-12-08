//! PROTOTYPE — throwaway. Renders today's real Tuivir shell from fixtures into a
//! cell dump so it can be compared with the shell UI prototype variants.
//!
//!   cargo test --test prototype_shell_baseline -- --ignored
//!   python docs/prototypes/shell-ui/termshot.py /tmp/shell-ui/baseline.cells

use ratatui::{Terminal, backend::TestBackend, style::Color, style::Modifier};
use tuivir::{
    application::{App, ResourceDetails},
    infrastructure::{
        process::ProcessSpec,
        provider::{DockerWorkspace, ProviderWorkspace},
    },
    presentation::render,
};

mod common;
use common::{FixtureCli, details_completed, first_provider_detail, refresh_completed, success};

fn css(c: Color, default: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Black => "#1d1f21".into(),
        Color::Red => "#cc6666".into(),
        Color::Green => "#b5bd68".into(),
        Color::Yellow => "#f0c674".into(),
        Color::Blue => "#81a2be".into(),
        Color::Magenta => "#b294bb".into(),
        Color::Cyan => "#8abeb7".into(),
        Color::Gray => "#c5c8c6".into(),
        Color::DarkGray => "#666666".into(),
        Color::White => "#ffffff".into(),
        _ => default.into(),
    }
}

#[tokio::test]
#[ignore = "prototype screenshot generator"]
async fn dump_baseline_shell() {
    let ls = |a: &[&str]| ProcessSpec::new("docker", a);
    let cli = FixtureCli::new([
        (ls(&["context", "show"]), success("desktop-linux\n")),
        (
            ls(&[
                "container",
                "ls",
                "--all",
                "--no-trunc",
                "--format",
                "{{json .}}",
            ]),
            success(include_str!("fixtures/docker/mixed-state-containers.jsonl")),
        ),
        (
            ls(&["image", "ls", "--no-trunc", "--format", "{{json .}}"]),
            success(include_str!("fixtures/docker/images.jsonl")),
        ),
        (
            ls(&["volume", "ls", "--format", "{{json .}}"]),
            success(include_str!("fixtures/docker/volumes.jsonl")),
        ),
    ]);
    let docker = DockerWorkspace;
    let discovered = docker.discover(&cli).await.expect("docker fixture");
    let mut app = App::new();
    let refresh = app
        .update(discovered.into_event())
        .into_iter()
        .next()
        .expect("refresh");
    app.update(refresh_completed(refresh, docker.refresh(&cli).await));
    let detail = first_provider_detail(&mut app);
    let logs: Vec<String> = (0..40)
        .map(|i| {
            format!(
                "2026-12-08T19:{:02}:{:02}Z  GET /api/v1/items/{} 200 {}ms",
                10 + i / 6,
                (i * 7) % 60,
                1000 + i,
                3 + i % 9
            )
        })
        .collect();
    app.update(details_completed(
        detail,
        Ok(ResourceDetails::from_lines(logs)),
    ));

    let (w, h) = (160u16, 48u16);
    let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
    terminal.draw(|f| render(app.state(), f)).expect("draw");
    let buf = terminal.backend().buffer();
    let mut out = format!("{w} {h}\n");
    for y in 0..h {
        for x in 0..w {
            let c = &buf[(x, y)];
            let b = c.modifier.contains(Modifier::BOLD) as u8;
            out += &format!(
                "{}\x1e{}\x1e{}\x1e{}\x1f",
                c.symbol(),
                css(c.fg, "#c5c8c6"),
                css(c.bg, "#1d1f21"),
                b
            );
        }
        out.push('\n');
    }
    std::fs::create_dir_all("/tmp/shell-ui").unwrap();
    std::fs::write("/tmp/shell-ui/baseline.cells", out).unwrap();
}
