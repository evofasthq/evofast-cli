# evofast-cli

`evofast` is the terminal companion for [Evofast Cloud](https://cloud.evofast.net):
a Ratatui interface plus a configuration manager that points coding agents at
Evofast inference without hand-editing each tool's config file.

It deliberately shares no UI or transport code with the Afterinput CLI. The
configuration-manager *mechanics* are the reference (read-modify-write, a
byte-exact backup before the first write, and a merge-aware restore); the
interface, API endpoints and credential model are Evofast's.

```
evofast                 # animated Ratatui console
evofast login           # browser OIDC via Evofast Auth and Cloud
evofast session         # Cloud account behind the OAuth session
evofast keys list       # Cloud API keys (create, revoke)
evofast balance         # Cloud credit balance
evofast usage --days 30 # requests, tokens, cost, and top models
evofast models          # catalogue from GET /v1/models + public pricing
evofast setup claude --model evofast-coder --role sonnet=evofast-coder
evofast status
evofast restore claude
```

## Configuration manager

Every managed CLI gets the same treatment:

1. Resolve its config paths and format (`JSON`, `TOML`, `YAML`).
2. Read the existing file and apply only Evofast-owned keys (read-modify-write).
3. Write a byte-exact backup to `~/.config/evofast/cli-backups/<tool>.json`
   before touching anything.
4. Re-check the source digest, then replace each file atomically.
5. On restore, revert only the values Evofast wrote. A value changed after setup
   is refused rather than overwritten; unrelated user configuration survives.

| CLI | ID | Protocol | Configuration |
| --- | --- | --- | --- |
| Claude Code | `claude` | Anthropic Messages | `~/.claude/settings.json` (`env`) |
| OpenCode | `opencode` | OpenAI Chat Completions | `~/.config/opencode/opencode.json` |
| Codex CLI | `codex` | OpenAI Responses | `~/.codex/config.toml` |
| Oh My Pi | `omp` | OpenAI Chat Completions | `~/.omp/agent/models.yml`, `config.yml` |
| Hermes | `hermes` | OpenAI Chat Completions | Windows: `%LOCALAPPDATA%\hermes\config.yaml`; else `~/.hermes/config.yaml` |
| OpenClaw | `openclaw` | OpenAI Chat Completions | `~/.openclaw/openclaw.json` (strict JSON) |
| Kilo Code | `kilo` | OpenAI Chat Completions | `~/.config/kilo/kilo.json` |
| Cline | `cline` | OpenAI Chat Completions | `~/.cline/data/settings/providers.json` |
| Grok CLI | `grok` | OpenAI Chat Completions | `~/.grok/config.toml` |
| Pi | `pi` | OpenAI Chat Completions | `~/.pi/agent/models.json`, `settings.json` |
| Crush | `crush` | OpenAI Chat Completions | `~/.config/crush/crushrc` (text commands) |

Environment overrides supported by the upstream tools are honoured
(`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `OPENCODE_CONFIG`, `OMP_AGENT_DIR`,
`HERMES_HOME`, `OPENCLAW_CONFIG_PATH`, `CLINE_PROVIDER_SETTINGS_PATH`,
`GROK_HOME`, `PI_CODING_AGENT_DIR`, `XDG_CONFIG_HOME`, …).
A tool whose configuration format cannot be rewritten safely (JSONC, custom
precedence sources, legacy files) is refused with a manual-configuration
message instead of being silently converted.

`setup` is idempotent: an existing backup means the CLI is already configured,
and the command returns without rewriting anything. `restore` removes the
backup only after every file is restored. Crush is a command file rather than a
data document, so it can only be restored when it is still byte-identical to
what setup wrote; the backup is retained otherwise.

## Evofast API

| Call | Purpose |
| --- | --- |
| `GET {base}/models` | Models available to the API key (`Authorization: Bearer evf_sk_…`) |
| `GET {origin}/api/v1/models/pricing` | Public USD prices and catalog metadata, merged into the list |
| `GET /api/v1/session` | Cloud account behind the OAuth session |
| `GET /api/v1/keys`, `POST /api/v1/keys` | List or create Cloud API keys |
| `POST /api/v1/keys/{id}/revoke` | Revoke a key |
| `GET /api/v1/billing/topup/balance` | USD credit balance |
| `GET /api/v1/usage/overview?days=30` | Request, token, and settled-cost usage |
| `GET /api/v1/usage/breakdown?days=30` | Per-model tokens and settled cost |

The default base URL is `https://cloud.evofast.net/v1`. HTTPS is required;
plain HTTP is accepted only for loopback during development. The key is sent
only to the configured origin.

`evofast login` performs the OAuth sign-in in the browser. The CLI opens a
loopback listener, sends the browser to Cloud `GET /api/v1/auth/evofast` with
`cli_redirect` and `cli_state`, and Cloud reuses its existing confidential OIDC
client against the Evofast Auth issuer. After the callback Cloud redirects to
the loopback listener with a one-time code; the CLI exchanges it at
`POST /api/v1/auth/cli/exchange` for its own Cloud session. Cloud APIs are then
called with that session cookie value, which gives access to the account, API
keys, and billing endpoints.

This needs a Cloud deployment that includes migration `0046_cli_login.sql` and
the CLI exchange route. On an older deployment use `evofast login --api-key
<KEY>` (or `EVOFAST_API_KEY`) as a fallback; API keys remain the credential for
inference and are independent of the Cloud OAuth session. The stored config is
written with owner-only permissions where the OS supports it.

`--no-browser` prints the sign-in URL and waits for the callback, for SSH or
remote sessions. `EVOFAST_SESSION_TOKEN` can supply a session token without
writing it to disk.

## TUI

The interface is a full-screen dark Ratatui app: a charcoal surface with a
white signal accent (no green wash; only status amber and red carry hue), a
travelling accent rail, an animated Braille mark, and a 12 fps tick. Screens:
Dashboard, Setup, CLIs, Models, Cloud, Settings, Keys. Cloud shows balance, success rate, cache hit rate, compact token breakdown, and per-model tokens plus cost. The model catalogue is one
full-width table with the selected model's limits, price and modalities in a
detail strip underneath, so columns never collide on narrow terminals.

Screen shortcuts are live immediately; `Tab` only moves focus to the sidebar
for arrow-key navigation.

| Key | Action |
| --- | --- |
| `Tab` | Move focus between sidebar and content |
| `1`–`7` | Jump to a screen |
| `?` | Open the keymap |
| `↑ ↓` / `j k` | Move in lists; on the Dashboard, cycle screens |
| `Enter` | Select / confirm |
| `Esc` | Back |
| `s` / `t` / `m` / `c` | Dashboard shortcuts: setup, CLIs, models, Cloud |
| `/` | Filter the model list |
| `← →` / space | Assign or clear a model role |
| `r` | Refresh models, or restore a CLI |
| `q` / `Ctrl+C` | Quit |

`evofast tui --snapshot [--screen setup|tools|models|settings|help]` renders one
120×40 frame to stdout. It is a hidden verification aid, not part of the normal
workflow.

### Braille mark

The Evofast logo (`evofast/landing/public/logo-black-256.png`) is decoded into
Braille cells by sampling its alpha channel into 2×4 dot blocks. Four sizes live
in `src/logo.rs`; the UI picks the largest that fits its box. `EVOFAST_ASCII=1`
switches the mark, spinner and pulse to ASCII for consoles without Braille
coverage.

## Install from npm

```sh
npm install -g evofast
npx evofast
```

The `evofast` package is a launcher. Native binaries ship as optional platform
packages: `@evofast/linux-x64`, `@evofast/linux-arm64`, `@evofast/darwin-x64`,
`@evofast/darwin-arm64`, and `@evofast/win32-x64`. npm installs only the package
matching the host `os`/`cpu`; no postinstall download or build is required.

## Release

Pushing a tag `vX.Y.Z` runs `.github/workflows/release.yml`. The workflow:

1. Verifies the tag matches the `evofast-cli` crate version.
2. Builds Linux x64/arm64 (musl), macOS x64/arm64, and Windows x64.
3. Packs one binary package per target and the `evofast` launcher.
4. Publishes platform packages first, then `evofast`, to npm with provenance.
5. Attaches the raw binaries to the GitHub release.

Required repository secret: `NPM_TOKEN` (an npm automation token). Publishing
is skipped for a package version that already exists, so a partially failed
release can be re-run safely.

`.github/workflows/ci.yml` runs on every push and pull request: fmt + clippy on
Ubuntu, then `cargo test`, a release build, npm package generation, and a
launcher smoke test on Linux x64/arm64, macOS x64, and Windows x64.

## Build

```sh
cargo test
cargo build --release
```

The binary is `target/release/evofast` (`evofast.exe` on Windows). Rust 1.85+.

`node scripts/npm-package.mjs --mode all --version 0.1.0 --target x86_64-pc-windows-msvc --binary target/release/evofast.exe --out dist/npm`
builds the same npm layout locally.

## Layout

```
src/api.rs        HTTP client, model + pricing merge
src/config.rs     paths, atomic writes, backup format, URL normalisation
src/manager.rs    setup/restore orchestration and merge-aware restore
src/model.rs      model metadata and render settings
src/tools/        per-CLI adapters (paths, format, build)
src/tui.rs        Ratatui app, animation, snapshots
src/logo.rs       Braille/ASCII mark and spinner glyphs
src/theme.rs      Evofast palette
npm/evofast/      npm launcher package
scripts/          npm package generator
.github/          CI and tag-driven release workflows
```

## Security notes

- API keys are never printed unmasked after input; status output shows a prefix
  and last four characters.
- Config writes go through a synced temporary file in the destination directory.
- Restore never guesses: mismatched digests or post-setup edits abort with the
  backup retained for manual recovery.
- The backup directory contains the previous config contents, including any
  secrets those files already held. Treat it as sensitive.

## License

MIT. See [LICENSE](LICENSE).
