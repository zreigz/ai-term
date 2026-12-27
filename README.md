# ai-term

ai-term is a desktop terminal with an AI assistant beside your shell. Click the terminal to type, or ask the assistant about shell output. **Send** shares your question and the live terminal screen with the selected provider, even while you are viewing scrollback. The shell works even when the provider is offline.

![ai-term window with a PTY tab, directory and git breadcrumb, and AI assistant](docs/screenshot.png)

## Download and run

Choose the archive for your platform under **Assets** on [GitHub Releases](https://github.com/zreigz/ai-term/releases). Each archive contains one executable. To verify a download, compare its SHA-256 hash with the matching entry in the release's `SHA256SUMS`.

**Linux (x86_64)** — Run these commands from the download directory in an X11 or Wayland desktop session.

```sh
tar -xzf ai-term-linux-x86_64.tar.gz
./ai-term
```

The Linux binary uses the Ubuntu runner's glibc. If your distribution reports a missing GLIBC version, build from source on that system. The GUI also needs xkbcommon and an OpenGL driver with GLX or EGL. Most desktops already have these. On a minimal Debian or Ubuntu desktop using Mesa, install the runtime libraries before launching ai-term.

```sh
sudo apt-get update
sudo apt-get install libxkbcommon0 libxkbcommon-x11-0 libx11-6 libx11-xcb1 libxcursor1 libxi6 libxcb1 \
  libwayland-client0 libwayland-cursor0 libwayland-egl1 libgl1 libegl1 libgl1-mesa-dri
```

**macOS (Apple Silicon)** — Extract the executable and launch it from Terminal. The macOS archive contains a standalone binary without Developer ID signing or notarization.

```sh
tar -xzf ai-term-macos-aarch64.tar.gz
./ai-term
```

**Windows (x86_64)** — Open PowerShell in the download directory.

```powershell
Expand-Archive -LiteralPath .\ai-term-windows-x86_64.zip -DestinationPath .\ai-term-windows
.\ai-term-windows\ai-term.exe
```

## First run with Ollama

On first launch, ai-term creates the `local-ollama` profile with the model `qwen2.5-coder:7b` at `http://localhost:11434`. Start Ollama and pull the model once. [Download Ollama](https://ollama.com/download).

```sh
ollama pull qwen2.5-coder:7b
```

Open the gear in the assistant and click **Test connection** to try a short chat request. Once the check finishes, the footer shows its measured time (for example, `Last check: Connected in 12 ms`) or the error it returned. Each profile shows its own latest check for this session. **Refresh local models** lists the models installed in Ollama and leaves the last check unchanged.

## Using the terminal

- Open an independent shell tab with **+** or **Ctrl+Shift+T**. Click **×** to close a tab or press **Ctrl+Shift+W** to close the active one. **Ctrl+PageDown** and **Ctrl+PageUp** cycle forward and backward. Closing the last tab opens a fresh shell.
- Tabs show the shell name. On Unix, an idle tab also shows the PTY name when available, for example `bash: pts/1`. On Linux, an observed foreground command takes its place, for example `bash: cargo`.
- On Linux, new tabs open in the active shell’s working directory when ai-term can read it from `/proc`. Otherwise they open in ai-term’s own working directory. The observed directory appears in a breadcrumb above the terminal grid and is included with **Send** and **Suggest**.
- On Linux, the Git breadcrumb shows the branch or the seven-character commit hash for a detached HEAD. A background Git status check adds `[!]` when it finds changes, including untracked files. A clean worktree or an unavailable check leaves the mark hidden.
- While Linux reports a foreground job, the breadcrumb shows its process name, for example `fg: sleep`. The chip disappears when the shell is idle. The footer shows the PTY, shell, and grid size.
- Scroll the wheel over the terminal to review up to 2,000 lines of output. **Shift+PageUp** and **Shift+PageDown** move one screen at a time. Typing or pasting returns to the live screen. Full-screen programs such as vim keep their own scrolling controls.
- Drag across cells to select text. **Ctrl+Shift+C** or **Ctrl+C** copies the selection. With the selection cleared, **Ctrl+C** interrupts the foreground program. Click the terminal to clear the selection.
- Paste with **Ctrl+Shift+V**. On Linux, finishing a drag puts the selected text on the PRIMARY selection. Middle-click in the terminal to paste PRIMARY. On macOS, **Cmd+C** and **Cmd+V** also copy and paste.

## Using the assistant

- Press **Ctrl+K** to focus the assistant composer. Click **Send** to ask a question or **Cancel** to stop the response. Earlier turns, including partial replies and errors, stay in the panel for this session. **Clear** removes them when the assistant is idle.
- After a **Send** or **Suggest** request finishes, the provider chip and status bar show how long it took. The duration updates when the next request finishes.
- Click **Suggest**, even with an empty composer, to ask the selected profile for a next step based on the active tab’s live screen. If the screen contains text such as `error` or `failed`, the terminal also offers a **Suggest** button. The offer appears outside full-screen programs and waits for your click.
- A completed reply can offer a command. **Insert** pastes it into the active tab for editing. **Run** sends it with Enter. Inserting a multiline command requires bracketed paste.
- A completed **Suggest** reply with a command also shows an **AI Suggestion** card above the terminal’s last row. While it’s visible, **Tab** inserts, **Ctrl+Enter** runs, and **Alt+A** drafts a discussion. Tab and Ctrl+Enter pass through in the alternate screen or when Linux reports a foreground job. **Dismiss** hides the card and its Insert and Run actions while keeping the reply in history.
- Click **Copy** to copy the proposed command to the clipboard. Click **Discuss** on a completed turn to draft a follow-up about its command or reply. You can edit the question before clicking **Send**.
- Use the profile dropdown or **Ctrl+Shift+M** to switch profiles for the session. In the gear menu, **Save** writes all profiles and makes the selected profile the default for the next launch.
- To use an installed Codex CLI, open the gear, click **Add Codex**, then **Save**. The preset runs an ephemeral Codex request with a read-only sandbox.

**GenAI** profiles connect to Ollama, OpenAI, Anthropic, or Gemini. Supply API keys only through an environment variable and put its name in `api_key_env`. Set it before launching ai-term. Never store plaintext keys in the config. **CLI** profiles invoke a configured executable with literal arguments and stream its standard output into the assistant.

## Configuration file

The `directories` crate resolves the config path for each platform using `ProjectDirs::from("", "", "ai-term")`.

- **Linux** uses `~/.config/ai-term/config.toml`. An absolute `XDG_CONFIG_HOME` selects `$XDG_CONFIG_HOME/ai-term/config.toml`.
- **macOS** uses `~/Library/Application Support/ai-term/config.toml`.
- **Windows** uses the Roaming AppData known folder, typically `%APPDATA%\ai-term\config\config.toml`.

For a complete file with local, cloud, and CLI profiles, see the [configuration guide](docs/configuration.md).

## Build from source

Install current stable Rust using rustup. On macOS, install the Xcode Command Line Tools. On Windows, use the MSVC Rust toolchain with the Visual Studio C++ Build Tools, Windows SDK, and CMake. [Install rustup](https://rustup.rs/).

Debian and Ubuntu builds use these native development packages.

```sh
sudo apt-get update
sudo apt-get install -y --no-install-recommends build-essential cmake pkg-config \
  libxkbcommon-dev libx11-dev libxi-dev libxcb1-dev libwayland-dev libgl-dev libegl-dev
```

Clone the repository, build the release binary, and launch it from the checkout.

```sh
git clone https://github.com/zreigz/ai-term.git
cd ai-term
cargo build --release --locked
cargo run --release --locked
```

The executable is in `target/release/`. If a Homebrew `pkg-config` on Linux cannot find the apt-installed xkbcommon, set `PKG_CONFIG=/usr/bin/pkg-config` in the build environment.

On Linux and macOS, run `make` to build or refresh the release binary. Run `make install` to install the binary in `~/.local/bin` and its icon under `~/.local/share/icons`. On Linux, this also installs a desktop entry so the launcher and dock can show that icon. Run `make uninstall` to remove the installed files. For a system-wide install, use an explicit prefix and elevated permissions, for example `sudo make install PREFIX=/usr/local`. To remove that installation, run `sudo make uninstall PREFIX=/usr/local`. For a staged install, set `DESTDIR`, for example `make install DESTDIR="$PWD/stage"`.

## Development

Run `cargo test --locked` for the unit tests. Install cargo-deny with `cargo install cargo-deny --locked`. CI runs `cargo deny check licenses bans sources` against `deny.toml`. Use `cargo deny check` to include advisories as well.

For the tag and release procedure, see the [maintainer guide](docs/releasing.md).

## License

Licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE), at your option.
