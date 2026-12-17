# better-code-rust

Better Code is a local desktop app built with Rust and GPUI. It connects to Claude, Codex, and Kilo Code through the Agent Client Protocol (ACP).
Review code changes in the chat and decide whether to let the agent write a file.

![Claude fixes a function and asks for permission to save a test in a chat using the Catppuccin Mocha theme.](docs/screenshots/chat.png)

| Code changes alongside the editor | Light and dark themes |
| --- | --- |
| [![File diffs, the file tree, and an open Rust file in the Dracula theme](docs/screenshots/editor.png)](docs/screenshots/editor.png) | [![Appearance settings with Catppuccin Latte selected and an option to import a VS Code theme](docs/screenshots/appearance.png)](docs/screenshots/appearance.png) |

*Screenshots taken on macOS with sample data.*

**[Architecture plan and feature catalog](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md)** (in Polish)

- [Crates and data flow](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#architektura)
- [ACP integration](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#acp) and [themes](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#motywy)
- [Platform differences](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#platformy)
- [Plan for automatic updates from GitHub Releases](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#aktualizacje)
- [Milestones](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#plan) and [acceptance criteria](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy)

## Project status

The **[project tracker](docs/STAN-PRAC.md)** (in Polish) lists revisions,
test results, and [available tasks for agents](docs/STAN-PRAC.md#zadania-do-przekazania-równolegle).

M0a (the technical prototype) is complete on Windows. M0b (the first end-to-end workflow) is in progress.

| Crate | Responsibilities |
|---|---|
| [bc-core](crates/bc-core/src/run.rs) | Handles the turn lifecycle, including Stop, agent results, process termination, and late events. |
| [bc-engine](crates/bc-engine/src/lib.rs) | Coordinates the UI and agent, allows one active turn per session, and saves each prompt to the database before sending it to the agent. |
| [bc-store](crates/bc-store/src/lib.rs) | Manages SQLite storage with write-ahead logging (WAL), a dedicated writer thread, migrations, and one app instance per data directory. |
| [bc-agent](crates/bc-agent/src/lib.rs) | Implements the ACP v1 client, profiles for Claude Code, Codex, and Kilo Code, model selection, tool permissions, and Stop. |
| [bc-platform](crates/bc-platform/src/lib.rs) | Launches adapters in a Windows Job Object or a process group and cleans up their processes. |
| [bc-ui](crates/bc-ui/src/lib.rs), [bc-app](crates/bc-app/src/main.rs) | Build the GPUI window with chats, Markdown replies, tool permission cards, and an agent picker in the message composer. **Settings → Providers** lets you check status, install providers, sign in, and enable them. **Settings → Appearance** offers 10 popular built-in themes and separate light and dark selections saved in `settings.json`. You can reload files from `themes/` without restarting and import VS Code themes from JSON. The app includes light and dark themes inspired by T3 Code ([color roles](crates/bc-ui/src/theme.rs)), logos for agents and model developers (such as DeepSeek through Kilo), and collapsible projects with a favicon from the project folder or a colorful monogram. |

All three agents passed live ACP tests on Windows for both completing a turn and responding to **Stop**
([results and known workarounds for Kilo](docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md#testy)).

Tool permission requests appear as cards in the chat with the options the agent provides.
**Stop** cancels a pending request. Expand a tool call to see its output or file diffs.
When an agent asks to write a file, the permission card shows the proposed change.

Better Code saves prompts, replies, tool calls, permission decisions, and turn results and restores them on restart.
If you close the app during a turn, Better Code marks it as interrupted and never resends it.
When you reconnect, Better Code resumes the agent session through `session/load` so the agent remembers earlier turns.
If the agent cannot resume the session, the app tells you it is starting fresh.

Open a project folder with Ctrl+O / ⌘O. Without a project, each chat gets its own persistent working directory in the app’s data directory.
Open the files panel from the header or press Ctrl+Shift+E / ⌘⇧E to see the chat’s file tree, current Git branch, and Git status indicators.

Right-click a file, folder or empty space in the tree. With the tree focused, use the arrow keys and Shift+F10 to open the menu.
F2 selects the name without its extension. Press Enter to confirm or Escape to cancel. Deletion requires confirmation and uses the system Trash or Recycle Bin.

Select a PNG, JPEG, WebP, GIF, SVG, BMP, TIFF or ICO file to preview it. Use Ctrl or ⌘ with the wheel to zoom, then drag to pan.
**Fit** keeps small images at their original size. For SVG, **Source** opens the editor. Save changes before switching back to the image.
Previews allow 32 MiB, 8192 pixels per side and 24 million pixels across at most 300 frames. SVG follows the 2 MiB text limit and loads no linked images.

PDF files open in the same place, up to 256 MiB: zoom, fit to width, text selection and search (⌘F or Ctrl+F). A password is used once and never saved.
Use the external app button for HEIC or files above those limits.

Edit text files in the panel and save with Ctrl+S / ⌘S. The panel refreshes after each turn and after any tool call that might have written files.
If a file with unsaved edits changes on disk, the panel flags the conflict and leaves the file untouched.

The changes button in the panel’s header lists the files changed since the last commit, or on your branch since it left the main one, with their differences.
The list updates by itself. Use the arrow keys to move, Enter to open the file and Escape to go back.

Click the branch name to switch to another branch or to create one from the name you type. Uncommitted changes go along. If they would be overwritten, nothing changes and the app names the files.
The branch can’t be changed while an agent works in the repository.

In a Git repository, a button under each answer shows the files that changed during that turn and undoes the changes you pick.
Files changed later are left alone, your index, branch, and history stay as they are, and an undo can be reversed.
The states before and after a turn are kept in hidden references under `refs/better-code/checkpoints`. `git push --mirror` would send them too.

To commit, check the files, write a message and click **Commit** (or press Ctrl+Enter / ⌘Enter). Only the checked files are committed, as they are on disk, and whatever else you staged stays staged.
**Push** shows the commits and where they go, and sends them after you confirm. Better Code never force-pushes and uses the sign-in that Git already has.

### Choose a model before your first message

Click **Claude** or the current model’s logo and name below the message box.
In the same menu, choose **Claude**, **Codex**, or **Kilo Code**, then select a model from the list fetched over ACP.
Selecting a model closes the menu. The button shows the model name and its developer’s logo, for example DeepSeek V3 through Kilo Code.
Closing the menu without choosing a model preserves your settings and draft.

Between turns, you can switch models within the same provider.
Choosing a model from another provider moves your draft to a new chat in the same project.
The original chat keeps its history. Better Code saves your latest selection in SQLite even before you send your first message.
New chats use that selection across app restarts.

A search box appears for long lists. Next to the model picker, you can choose a supported reasoning level and agent mode.
Examples include Manual / Accept edits / Auto for Claude, Read-only / Full access for Codex, and code / ask / plan for Kilo.
The agent supplies the lists, names, and descriptions. Available reasoning levels depend on the model.
Testing on macOS and Linux is still pending.

### Getting started

Download the latest builds for Windows and macOS from
[Releases](https://github.com/whoyoux/better-code-rust/releases).
Each package includes a `README.txt` with instructions. The checksum is available
as a separate `.sha256` file. On Windows, Better Code asks once after installation
whether to create a desktop shortcut. You can also change this in **Settings → General**.

Version `v0.2.0` introduced the Providers screen, model selection, and a signed,
notarized macOS app. Version `v0.2.1` added tool calls in chats, macOS menus and
keyboard shortcuts, and saved theme preferences. [Release notes](docs/wydania) are available in Polish
starting with `v0.5.0`.

Better Code uses the same fonts as T3 Code. The interface uses the system font
(SF) on macOS and the bundled Inter font on Windows and Linux
(SIL OFL, [`crates/bc-ui/fonts`](crates/bc-ui/fonts/OFL.txt)). For code, the app
uses the first available font in this order — SF Mono, Menlo, Consolas, Liberation Mono.

#### Set up a provider

1. On first launch, select a provider above the message box.
2. Review the file list and the provider’s terms, then confirm the download.
3. Sign in using the provider’s own tool. If a terminal opens, the command runs
   automatically after you confirm it.
4. Return to Better Code and click **Write a message**.

You can also open **Settings → Providers** using the Settings button at the bottom
of the sidebar or the keyboard shortcut Ctrl+, (⌘, on macOS).

On macOS and Windows, Claude and Kilo Code need no additional software. Better Code
downloads the official binaries from each provider’s releases. Codex requires
Node.js 22 or later with npm. Better Code opens [nodejs.org](https://nodejs.org/en/download)
for you to install Node.js and detects it automatically afterward. On Linux, all
three providers require Node.js.

Before you confirm, Better Code shows each file’s version, publisher, size,
destination folder, URL, and checksum, along with the provider’s terms. For npm
installs, it also shows the exact command. Downloads start only after confirmation.
Better Code pins versions and checksums in the source code and verifies each file
before extracting it. You can resume interrupted downloads. Proxy servers are
unsupported.

Each provider has its own folder under `agents/v2/<claude|codex|kilo>` in the
user data directory. Earlier npm installations still work, including the shared
installation in `agents/v1`. In **Settings → Providers**, you can check the version,
sign-in status, and Node.js status for npm installs. You can also sign in through
the provider’s tool or disable providers you don’t use.

Each agent handles authentication through Claude Code, a Codex/ChatGPT account,
or `kilo auth login`. For terminal sign-in, Better Code shows the command before
opening the terminal. It never reads the providers’ authentication files.

In **Settings → Providers**, you can save your own API key in the system keychain.
Changes apply to new connections. For Kilo Code, use a Kilo Gateway key. An
existing CLI sign-in takes precedence. When a key is saved, the Kilo adapter
ignores project configuration.

Better Code is independent of Anthropic, OpenAI, and Kilo Code. Prompts go
directly to your chosen provider under its terms.

#### Run from source

Run `cargo run -p bc-app` to start the app. To install all adapters from the
command line, run `cargo xtask install-agents`. To install specific adapters,
list their names, for example `cargo xtask install-agents claude kilo`. The
installer skips matching installations and refuses to overwrite a directory
with a different lockfile. Set `BETTER_CODE_AGENTS_DIR` to use a different
adapter directory, for example for a test installation.

#### Test agent connections

Run `cargo run -p bc-app --example acp_probe -- all` for a free connection check.
The probe supports the following options.

| Option | What it checks |
| --- | --- |
| `--providers` | Reports Node.js status, adapter versions, sign-in status, and advertised authentication methods without signing in or sending a prompt. |
| `--providers-deep` | Also tries to open a session. |
| `--install` | Installs adapters in `BETTER_CODE_AGENTS_DIR`. You must set this variable first. |
| `--live` | Runs a full turn and tests Stop. |
| `--permission` | Requests permission to read the README outside the session directory. The probe selects the first allow option. |
| `--resume` | Resumes a session and checks whether the agent remembers the previous turn. |
| `--settings` | Lists model, reasoning, and mode options, switches settings and back, then opens a new session with different settings without sending a prompt. |
| `--usage-live <model> [reasoning] [resume]` | Runs one live turn with the selected model in isolated directories and measures usage. This may incur charges. |

To test the full flow without Node.js, using a mock in place of Kilo Code, run
`cargo build -p bc-app --examples` followed by `bash scripts/tests/without-node.sh`.
The script also installs the TypeScript server behind the hints in the file editor
and checks it on a small project (`language_probe`). With a project, a file in it and a
word from the file as arguments, `language_probe` reports times and memory instead.
To test first launch with a clean profile on macOS or Windows, use a debug build
with `bc-ui/visual-test` enabled and run
`node scripts/tests/first-start.cjs target/debug/better-code`. On Windows, append
`.exe` to the executable name.

Set `BETTER_CODE_CLAUDE_MODEL`, `BETTER_CODE_CODEX_MODEL`, or
`BETTER_CODE_KILO_MODEL` to choose the default model for new chats.

#### Project settings

A `.better-code.json` file in the project folder sets what new chats start with:

```json
{
  "version": 1,
  "agents": {
    "claude": { "model": "opus", "effort": "high", "mode": "plan" },
    "codex": { "mode": "read-only" }
  }
}
```

The file cannot choose the agent, its program, or a mode with more rights: `plan`
for Claude and `read-only` for Codex are the only modes it can name. Anything else
is ignored and listed in **Settings → Project**, which also shows where each value
comes from. The same `agents` object in your own `settings.json` applies to every
project and wins over the file. Under `projects.<folder>.agents` it applies to one
project and wins over both.

#### Data and logs

Better Code stores chat history in `state.db` in the data directory. Chats without
a project use working directories under `scratch/` next to the database. You can
open the logs from **Settings → General**.

| Platform | Data directory | Log directory |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\BetterCode\data` | `%LOCALAPPDATA%\BetterCode\state\logs` |
| macOS | `~/Library/Application Support/BetterCode/data` | `~/Library/Application Support/BetterCode/state/logs` |
| Linux | `$XDG_DATA_HOME/better-code` | `$XDG_STATE_HOME/better-code/logs` |

Set `BETTER_CODE_DATA_DIR` to use a different data directory, for example for a
clean test profile. Logs then go in its `logs/` subdirectory. The probe writes
to the database only when this variable is set.

Better Code keeps up to five 1 MiB log files with UTC timestamps. Logs include
events, identifiers, and error categories. They exclude chat content, paths,
and keys. To log a new field, add it to `FIELDS` in
[logs.rs](crates/bc-app/src/logs.rs).

## Checks

Use stable Rust with a version of Cargo that supports the 2024 edition, the
`rustfmt` and `clippy` components, and a native linker. Run these commands
from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo test --locked -p bc-app --example install_agents
cargo xtask test-release
cargo build --locked -p bc-app --features bc-ui/visual-test --bin better-code --example acp_probe
```

[GitHub Actions](.github/workflows/ci.yml) runs these checks on Windows and macOS.
To run either the checks or the release workflow on Linux alone, start the workflow
manually and select `linux_only`. Core tests run offline without accounts.
Desktop and agent tests have separate acceptance criteria.

## Release builds

You can still build locally on Linux. If a valid update manifest omits the Linux
AppImage channel, AppImage v0.5.0 stays on the current version. Settings displays
“You have the latest version.” and the app skips the download.

All three platforms use [xtask](xtask/src/main.rs), a Rust tool. Run these
commands from the repository root. You do not need Python.

```sh
cargo xtask test-release
cargo xtask release
```

The `release` command tests and builds the entire workspace with `--release --locked`
for the host architecture of your Rust compiler. It writes an archive and a
`.sha256` checksum file to `dist/`. The filenames include the package version
and the Rust target triple.

The archive contains the `bc-app` executable and instructions. Install adapters
from Settings.

To build packages for automatic updates as well, install the .NET tool with
`dotnet tool install --global vpk --version 1.2.161`, then run
`cargo xtask release --velopack`. Make sure `vpk` is on your `PATH` or set
`VPK` to its path. If you installed .NET outside its default directory, set
`DOTNET_ROOT`. Linux also requires `mksquashfs` from the `squashfs-tools` package.

| Platform | Standard archive | Installation with automatic updates (`--velopack`) |
|---|---|---|
| Windows x64 | ZIP containing `better-code.exe` | Run `*-Setup.exe`. |
| macOS arm64 | ZIP containing `Better Code.app` and `MACOS.txt` | Extract the ZIP and move the app from `UpdateMac` to an Applications folder you can write to. |
| Linux x64 | tar.gz containing `better-code` | Save the `.AppImage` file in your home directory, make it executable (`chmod +x`), and run it. |

Each Velopack channel has its own `releases.<platform>.json` index and
`*-full.nupkg` package. After building, keep only one version's files in
`dist/`. To test app replacement without provider accounts, run
`bash scripts/tests/velopack-macos.sh` on macOS or
`bash scripts/tests/velopack-linux.sh` on Linux. See the [test scope](docs/testy/dsk-03g.md).

The manual [Linux update trial](.github/workflows/linux-update.yml) workflow
tests updates and rollbacks between two versions using a mounted AppImage.
To run the same test locally, use `scripts/tests/appimage-build.sh DIRECTORY`
and `scripts/tests/appimage-desktop.sh DIRECTORY RESULTS`.
See the [Linux test procedure](docs/testy/dsk-03i.md).

To test the message queue in a real app window, run
`node scripts/tests/queue-desktop.cjs target/debug/better-code RESULTS`.
On Windows and Linux, you can also start the
[Queue trial](.github/workflows/queue-trial.yml) workflow manually.
See the [queue test procedure](docs/testy/cmp-07b.md).

Windows and Linux builds do not yet have a publisher signature.

**macOS signing.** In CI, the [signing module](xtask/src/macos.rs) imports
the Developer ID Application certificate into a temporary keychain on the runner.
It signs `UpdateMac` first, then signs the app with the hardened runtime enabled.
After notarization, it staples Apple's ticket to the app and updates the package
and index. It then verifies the signature and runs `stapler validate` and
Gatekeeper (`spctl`) on copies extracted from both the final ZIP and the update package.

Tagged builds require notarization. For manual runs on `main`, choose `adhoc`,
`developer-id`, or `notarized`. The required repository secrets are `CSC_LINK`
(a Base64-encoded P12 file), `CSC_KEY_PASSWORD`, `APPLE_API_KEY_P8`,
`APPLE_API_KEY_ID`, and `APPLE_API_ISSUER`.

On a Mac, `cargo xtask release` signs the app locally with an ad hoc signature.
Use `cargo xtask release --macos-sign` to sign with the Developer ID in your
keychain. For notarization, run `cargo xtask release --notary-profile PROFILE_NAME`.
CI prepares and signs the app in separate steps. Only the prebuilt
`xtask sign-macos` executable receives secrets during signing.

### GitHub Actions

The [Release builds workflow](.github/workflows/release.yml) runs on pushes to
`main` (except changes limited to Markdown, `docs/`, or license files), on
`v*` tags, and on pull requests that change the release tooling, its workflow,
or the Cargo configuration. You can also select **Run workflow** to start a build
manually. To download a package, choose a run in the
[workflow history](https://github.com/whoyoux/better-code-rust/actions/workflows/release.yml)
and open **Artifacts**. Archives and checksums are available for 14 days.

Tagged builds require the `bc-app` package. The tag must match its version
exactly (`v<package-version>`). To run the same check locally, pass a tag such
as `--tag v0.1.0`.

Once the macOS and Windows packages build successfully for a tag, the `publish`
job uploads the archives and SHA-256 checksums to GitHub Releases.

- A `vX.Y.Z` tag creates a stable release with a signed `update-v1.json` manifest.
  Publishing stops if the `BC_UPDATE_SIGNING_KEY` secret is missing.
  Better Code only offers stable releases as updates.
- A tag with a suffix, such as `v0.3.0-rc.1`, creates a prerelease without a manifest.

**Updates** are automatic by default. To change this, open **Settings → Updates**.
Since `v0.3.1`, Better Code can replace the installed version automatically on
Windows (Setup.exe installations), macOS, and Linux (AppImage). In `v0.3.0`,
only Setup.exe installations supported automatic updates, so macOS and Linux
users upgrading from that version must install `v0.3.1` manually. The updater
does not use test builds from GitHub Actions.

Before installation, Better Code verifies the manifest’s Ed25519 signature,
the index, the version, and the package’s SHA-256 checksum. It keeps a signed
copy of the current package for recovery. After Better Code closes its sessions
and SQLite database, the installer waits for the process to exit. The app
restarts only if you choose to restart it. If the new version fails to start
twice, the next launch can restore the previous version from the local copy.

The `cargo xtask test-release` tests use temporary Cargo projects to check that
the unpacked program runs, checksums match, invalid tags are rejected, and
test failures stop the release.

## Initial core verification

On December 12, 2026, all five unit tests, formatting checks, Clippy, and the
build passed on Windows x86_64. Using Rust 1.100.1 on the same machine, we
also checked the library build and type-checked the tests for
`aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`.
The [first GitHub Actions run](https://github.com/whoyoux/better-code-rust/actions/runs/49000399544)
confirmed that the core tests passed on Windows, macOS, and Ubuntu.
