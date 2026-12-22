# ai-term

ai-term is a desktop terminal with an AI assistant beside your shell. Click the terminal to type, or ask the assistant about what you see. **Send** shares your question and the visible terminal screen with the selected provider. The shell works even when the provider is offline.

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

Open the gear in the assistant and click **Test connection** to try a short chat request. **Refresh local models** lists the models installed in Ollama.

## Using the assistant

- Click **Send** to ask a question or **Cancel** to stop the response.
- ai-term only sends a proposed command to your shell when you click **Insert** or **Run**. **Insert** pastes it for editing. **Run** sends it with Enter. Inserting a multiline command requires a shell with bracketed paste enabled.
- Use the profile dropdown or **Ctrl+Shift+M** to switch profiles for the session. In the gear menu, **Save** writes all profiles and makes the selected profile the default for the next launch.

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

## Development

Run `cargo test --locked` for the unit tests. Install cargo-deny with `cargo install cargo-deny --locked`. CI runs `cargo deny check licenses bans sources` against `deny.toml`. Use `cargo deny check` to include advisories as well.

For the tag and release procedure, see the [maintainer guide](docs/releasing.md).

## License

Licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE), at your option.
