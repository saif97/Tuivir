# Tuivir

![Tuivir browsing Docker logs, stats and settings, searching the command palette, using an embedded shell, and switching to Incus](docs/assets/tuivir-demo.gif)

A terminal UI for managing VMs, containers, and microVMs.

Works with Docker, Incus, Docker Sandbox, and Tart. Apple Container support is
experimental.

## Install

**Homebrew (macOS or Linux x86-64)**

```sh
brew install saif97/tap/tuivir
```

The tap supports macOS Apple Silicon and Intel, and Linux x86-64. Linux ARM64
and other architectures are not supported by the tap.

**Linux binary (x86-64)**

```sh
curl -fL https://github.com/saif97/Tuivir/releases/download/v0.3.0/tuivir-v0.3.0-x86_64-unknown-linux-musl.tar.gz | tar -xz
mkdir -p ~/.local/bin
install -m 755 tuivir-v0.3.0-x86_64-unknown-linux-musl/tuivir ~/.local/bin/tuivir
export PATH="$PATH:$HOME/.local/bin"
tuivir --version
```

The `export` line adds `~/.local/bin` to the end of your existing `PATH` for
this terminal, preserving existing entries and their priority. Skip it if that
directory is already on your `PATH`. To keep it in new terminals, add the line
once to `~/.bashrc` (Bash) or `~/.zshrc` (Zsh).

Find newer versions and checksums on the
[releases page](https://github.com/saif97/Tuivir/releases). To upgrade, repeat
these steps with the newer version. To uninstall, run `rm ~/.local/bin/tuivir`.

**From source (Linux or macOS)** — requires [Rust](https://rustup.rs/).

```sh
git clone https://github.com/saif97/Tuivir.git
cd Tuivir
cargo install --locked --path .
```

Ensure `~/.cargo/bin` is on your `PATH`.

## Usage

Install your provider's CLI and start its service, then run:

```sh
tuivir
```

Tuivir discovers installed providers automatically. Browse resources, inspect
logs and stats, open shells, and manage resource lifecycles. Supported resources
also offer CPU and memory editing in **Settings**.

Press `:` or `?` to open the Command palette, or `q` to quit. The footer
shows available Commands. The palette replaces help: leave the search empty
to browse, or fuzzy-search Command names and IDs. Use Up/Down to select,
Enter to run, Tab to complete, and Esc to close. It hides unavailable Commands
and remembers up to five recent Commands for the current run.

While a Resource Shell owns input, `:` and `?` go to the shell. Press
`Ctrl+t q` to return input to Tuivir before opening the palette.

On Docker, Incus, Apple Container, and local Docker Sandbox, the first shell
opens an account picker. Type to filter, or choose **Use typed username** for an
unlisted account. Tuivir remembers the choice per Resource as its Default Shell
User in `~/.local/state/tuivir/shell-users.json`. Use **Shell as…** (`Alt+E`)
to change it. A saved account that fails to start reopens the picker; Tuivir
never falls back to root.

## Configuration

Create `~/.config/tuivir/config.toml` to customize the shell and keybindings:

```toml
theme = "mocha" # or "terminal" to use your terminal palette

[keybindings]
app_quit = ["q"]
app_refresh = ["ctrl+r"]
```

Catppuccin Mocha is used on true-colour terminals (`COLORTERM=truecolor` or
`24bit`, or a `TERM` containing `direct`/`truecolor`). Other terminals use the
terminal palette. Set `theme = "terminal"` for a light terminal or to inherit
its colours. A non-empty `NO_COLOR` disables shell colours; bold and reverse
video keep focus and selection visible. Resource Shell output retains its own
terminal colours.

Only include commands you want to change. Each list replaces the defaults;
`[]` removes a Command's direct Keybindings; it remains available through the
palette. Keys are case-sensitive. The existing `app_help` configuration ID
controls the palette opener (defaults: `[":", "?"]`).

Tuivir also respects `$XDG_CONFIG_HOME/tuivir/config.toml`. Set
`TUIVIR_CONFIG_FILE` to an absolute path to use another file.

## Development

Run tests with `cargo test --locked`. See [Releasing](docs/releasing.md) for the
release process.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE).
