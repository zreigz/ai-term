# Provider configuration

Open the gear in the assistant to edit profiles. **Save** writes the file and activates the profile selected in settings. To edit profiles by hand, close ai-term, edit `config.toml`, and restart. Give each profile a unique, nonempty name and set `active` to one of those names. [Find the config file for your OS](../README.md#configuration-file).

## Example config.toml

This example keeps the first-run Ollama profile active. The second profile uses the default OpenAI endpoint. The third calls the installed Ollama CLI directly.

```toml
active = "local-ollama"

[[profiles]]
name = "local-ollama"
kind = "genai"
provider = "ollama"
model = "qwen2.5-coder:7b"
base_url = "http://localhost:11434"
is_local = true

[[profiles]]
name = "cloud-openai"
kind = "genai"
provider = "openai"
model = "gpt-4.1-mini"
api_key_env = "OPENAI_API_KEY"
is_local = false

[[profiles]]
name = "ollama-cli"
kind = "cli"
command = "ollama"
args = ["run", "qwen2.5-coder:7b"]
input_mode = "stdin"
strip_ansi = true
```

## GenAI profiles

Set `provider` to `ollama`, `openai`, `anthropic`, or `gemini` and choose a model available to that provider. Omit `base_url` to use the provider's default endpoint. For a custom endpoint, supply an HTTP or HTTPS base URL without embedded credentials or a query string. The `is_local` flag controls the **Local** or **Cloud** badge. The provider and endpoint determine where ai-term sends the terminal screen and question.

For a service requiring authentication, set the key in the environment that launches ai-term. In the example, `OPENAI_API_KEY` is the variable ai-term reads when making a request. Store only the variable name in `api_key_env`. Omit the field for a keyless endpoint such as the default local Ollama server. **Test connection** sends a short chat request with the configured model.

## CLI profiles

Set `command` to an executable on `PATH` or to its full path. Each entry in `args` is one literal argument. ai-term starts the program directly and streams its stdout. In the example, install Ollama and pull `qwen2.5-coder:7b` before using the profile.

- `input_mode = "stdin"` (default) writes the assistant instructions, terminal context, and question to stdin, then closes the pipe.
- `input_mode = "arg"` appends the same payload as one final argument.
- `strip_ansi = true` removes ANSI escapes from stdout. The default is `false`.

**Test connection** runs the configured executable with just `--version`. A CLI that needs credentials should obtain them from its environment. Keep secrets out of `command` and `args`.

### Codex preset

With the Codex CLI installed and configured, click **Add Codex** in profile settings. **Test connection** checks that `codex --version` succeeds. Click **Save** to store and activate the preset. **Add Codex** is disabled when a profile already has that name.

```toml
[[profiles]]
name = "codex"
kind = "cli"
command = "codex"
args = ["exec", "--skip-git-repo-check", "--ephemeral", "--color", "never", "--sandbox", "read-only", "-"]
input_mode = "stdin"
strip_ansi = true
```
