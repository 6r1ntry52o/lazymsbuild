# lazymsbuild

English | [日本語](README.ja.md)

A [lazygit](https://github.com/jesseduffield/lazygit)-style terminal UI for MSBuild that keeps
`compile_commands.json` complete, so that clangd (and clang-tidy, and every editor that uses them)
understands a Visual Studio C++ solution: its include paths, its defines, all of its files.

```text
╭[1] Solution & Targets────────────╮╭[0] Log | Errors (E:0 W:0)────────────────────────────────╮
│> [Solution] Demo.sln ●           ││  core.cpp                                                │
│  ├─ Libs/                        ││  engine.cpp                                              │
│  │   └─ CoreEngine               ││  CoreEngine.vcxproj -> C:\src\demo\x64\Debug\CoreEngine.l│
│  ├─ Tools/                       ││ib                                                        │
│  │   └─ Updater                  ││  updater.c                                               │
│  └─ ControlApp                   ││  Updater.vcxproj -> C:\src\demo\x64\Debug\Updater.exe    │
│                                  ││  pch.cpp                                                 │
╰ target: [Solution] Demo.sln ─────╯│  main.cpp                                                │
╭[2] Configuration / Platform──────╮│  window.cpp                                              │
│          Win32  x64  ARM64       ││  ControlApp.vcxproj -> C:\src\demo\x64\Debug\ControlApp.e│
│ Debug      ·     ●     ·         ││xe                                                        │
│ Release    ·     ◆               ││Rebuild succeeded in 8.4s: 0 error(s), 0 warning(s)       │
╰ ● active  ◆ database ────────────╯╰──────────────────────────────────────────────────────────╯
╭[3] Actions & Options─────────────╮╭clangd DB Status──────────────────────────────────────────╮
│ b Build                          ││Profile  : Debug|x64            Mode     : repo-root      │
│ r Rebuild                        ││Entries  : 6 (+6)               Coverage : 6/6            │
│ c Clean                          ││Stale    : none                 Updated  : 12:03:11       │
│ s Sync (no build)                ││Source   : build 6              Output   : ✔ published    │
│ m Parallel (-m) : ON             ││File     : compile_commands.json                          │
╰──────────────────────────────────╯╰──────────────────────────────────────────────────────────╯
b build · r rebuild · c clean · s sync · x menu · ? help · q quit
```

- **Builds like Visual Studio.** The solution is always the entry point, so the solution's
  configuration mapping applies; a single project is built through its solution target.
  Visual Studio 2022's 64-bit MSBuild and compiler are used, as the IDE does.
- **A complete database without building.** `lazymsbuild sync` fills it from a design-time
  evaluation of every project. After that, every build refreshes the entries of the files it
  compiled, with the exact command lines MSBuild ran.
- **Found where clang tools look.** `compile_commands.json` goes to the repository root, where
  clangd and clang-tidy find it by themselves, and it never shows up in `git status`.
- **Fast, complete configuration switches.** Each configuration keeps its own database and clangd
  background index; `lazymsbuild switch` selects both.
- **Answers "is it up to date?".** `lazymsbuild check` reports coverage, stale projects and
  anything clangd would read instead; `lazymsbuild doctor` checks the whole path to clangd.
- **The build runs on its own.** Its state is in `status.json`, so an editor can show it and
  notify you when the build ends, whether the TUI is visible or hidden.
- **Nothing leaves your machine.** No telemetry, no network access, no automatic updates.

## Requirements

- Windows 10 or 11 (x64 or ARM64)
- Visual Studio 2019 or later, or the Build Tools, with *Desktop development with C++* (tested
  with Visual Studio 2022)
- C++ projects (`.vcxproj`) in a `.sln` or `.slnx`; x86, x64 and ARM64 platforms
- For `sync`: Microsoft's [msbuild-extractor-sample](https://github.com/microsoft/msbuild-extractor-sample)
  (`scripts/install-extractor.ps1` installs it). Without it, a rebuild fills the database instead.
- clangd, to use the result

## Install

- **GitHub Releases**: download `lazymsbuild-v<version>-x86_64-pc-windows-msvc.zip` (or
  `aarch64-pc-windows-msvc`), check it against `SHA256SUMS`
  (`Get-FileHash <zip> -Algorithm SHA256`), and put `lazymsbuild.exe` and
  `LazyMsBuild.Logger.dll` (it must stay next to the exe) in a directory on your `PATH`. The
  archive also has `install-extractor.ps1`, for `sync`.
- **cargo**: `cargo binstall lazymsbuild` downloads the release's exe, `cargo install lazymsbuild`
  builds it; both install `lazymsbuild.exe` only. For builds to update the database, also put
  `LazyMsBuild.Logger.dll` next to it (from the release archive), or build the logger with
  `dotnet build logger -c Release` in a clone and point `extractor.logger` at it
  (see [docs/config.md](docs/config.md)). `lazymsbuild doctor` says whether it is found.
- **[dotfiles-windows](https://github.com/6r1ntry52o/dotfiles-windows)**: `install.ps1` installs a
  pinned release and sets up Neovim.

## Getting started

In the repository that has your solution:

1. `lazymsbuild init` writes a `.clangd` (unless there is one) and keeps the generated files out
   of Git (`.git/info/exclude`; `--ignore gitignore` uses `.gitignore` instead, after asking).
2. `lazymsbuild sync` fills the database for the active configuration without building. Without
   the design-time extractor, start the TUI (`lazymsbuild`) and rebuild the whole solution once.
3. `lazymsbuild check` should report full coverage and no stale project.
4. Turn on clangd in your editor. Nothing else to configure: clangd finds the database at the
   root. See [`docs/editors/`](docs/editors/) for LazyVim and VS Code.
5. `lazymsbuild doctor` should show no failure.

From then on, build from the TUI or with `lazymsbuild build`, and the database follows.

## The TUI

`lazymsbuild` with no command starts it. Pick a target in pane 1 (the whole solution, or one
project; it is shown under the list) and a configuration in pane 2, then build. The keys follow
lazygit; every one can be changed in `[keys]` of the configuration.

When the repository has several solutions, it first lists them, starting on the one used last.
`--solution` or the `solution` setting skips the list.

| Key | Action |
|---|---|
| `1`-`3`, `Tab`, `Shift+Tab`, `h`, `l` | Switch the panes on the left |
| `0`, `Esc` | Go to the log (Log / Errors), and back |
| `j`, `k`, `↑`, `↓`, `g`, `G`, `<`, `>`, `,`, `.` | Move, page (in the configuration table: down a platform's column, then on to the next) |
| `J`, `K`, `Ctrl+d`, `Ctrl+u`, `PgDn`, `PgUp` | Scroll the log from any pane |
| `[`, `]` | Switch tabs in a pane (Log / Errors) |
| `Enter`, `Space` | Select the target or the configuration |
| `/` | Filter the list |
| `?` | Show all keys |
| `x` | Menu with every action |
| `b`, `r`, `c` | Build, Rebuild, Clean (Clean asks first) |
| `s` | Sync (fill the database without building) |
| `m` | Toggle parallel builds (`-m`) |
| `e` | Open the selected error in your editor at its line (`ui.edit_at_line`, else `$EDITOR`, `$VISUAL`, the default application) |
| `Ctrl+c` | Cancel the build (asks first); quit when idle |
| `Esc` | Close a filter or a menu; leave the log |
| `q` | Quit (asks first during a build) |

While a build runs you can move around, scroll the log and read the database status; another
build, a configuration switch, Clean and Sync wait until it ends.

## GUI

Run `lazymsbuild-gui.exe -C <repository>` to open the Windows GUI, or add
`--solution <file>` when the solution must be explicit. From Python's `tkinter`, start it without
opening a console:

```python
subprocess.Popen([exe, "-C", root])
```

`-C` may name any folder in the repository: the GUI finds its root (and lists the solutions when
there are several).
Choose English or Japanese at the top right; the expanded **How to use** section explains the
configuration, database, build, and clangd workflow.

The GUI shows a table of every configuration's database (present, entries, coverage, stale
projects, updated) and can switch configurations, Build, Rebuild, Clean, Sync, Refresh, follow the build log,
show diagnostics, and cancel a running operation. Click a diagnostic to open its source in the
configured editor.

## Commands

| Command | What it does |
|---|---|
| `lazymsbuild` | Start the TUI |
| `lazymsbuild init [--mode repo-root\|external] [--ignore exclude\|gitignore\|none]` | Write `.clangd` and keep generated files out of Git |
| `lazymsbuild sync [--profile C\|P] [--keep-active]` | Fill the database without building |
| `lazymsbuild build [--target T] [--profile C\|P] [--rebuild\|--clean] [--keep-active]` | Build without the TUI and update the database |
| `lazymsbuild check [--profile C\|P]` | Is the database complete and current? |
| `lazymsbuild switch <C\|P> [--force]` | Make the configuration active and point clangd at its database/index |
| `lazymsbuild status [--all-solutions]` | Show every configuration's database state without switching |
| `lazymsbuild doctor [--report]` | Is everything in place for clangd? (`--report` masks paths, for issues) |
| `lazymsbuild path [--db\|--state\|--config]` | Where things are (editors call this instead of computing paths) |
| `lazymsbuild relocate --state-dir DIR [--mode external] [--binlog configuration] [--owner N] [--no-move]` or `relocate --default` | Keep the repository's state in another folder (a tool's own), moving what is there ([formats](docs/formats.md#lazymsbuild-relocate-and-the-redirect)) |
| `lazymsbuild completions <shell>` | Shell completion script (powershell, bash, zsh, fish, elvish) |

Common options: `--json` (machine-readable output), `-C <dir>` (as `git -C`), `--solution <file>`
(when a repository has several; later commands and editors then use the same one), `-q`, `-v`. Exit codes: `0` success, `1` failure (a failed build,
problems found), `2` wrong usage. Configurations are written `Configuration|Platform`; quote them
in a shell (`--profile "Release|x64"`). `--profile` also makes that configuration the active one.
With `--keep-active` (requires `--profile`), the command updates only that configuration's database:
when it differs from the active configuration or solution last used, the active selection,
published database and clangd managed block stay unchanged.

## Where things go

In the repository (repo-root mode, the default):

| File | |
|---|---|
| `compile_commands.json` | The active configuration's database. `output.path` can move it, e.g. to `build/`: clangd finds it there too, clang-tidy then needs `-p build` |
| `.clangd` | Written by `init` when missing; tells clangd to drop MSVC precompiled-header flags |
| `%LOCALAPPDATA%\clangd\config.yaml` | A managed, repository-specific block points clangd at the active configuration's folder |

`init` lists these in `.git/info/exclude`, which is local to your clone and changes no tracked
file. A `compile_commands.json` or `.clangd` that is already tracked is never written.

If nothing may be written into the repository, `lazymsbuild init --mode external` keeps the
database in the state directory instead; clangd still finds it through the repository's block in
`%LOCALAPPDATA%\clangd\config.yaml` (do not add `--compile-commands-dir`, which would override
that block for every file of the window), and clang-tidy does not find it.

Outside the repository:

| Path | |
|---|---|
| `%APPDATA%\lazymsbuild\config.toml` | Your settings (or `%XDG_CONFIG_HOME%\lazymsbuild`, or `%LAZYMSBUILD_CONFIG_DIR%`) |
| `.lazymsbuild.toml` at the repository root | Settings shared with the team (optional, committed) |
| `%LOCALAPPDATA%\lazymsbuild\<repo>-<hash>\profiles\<solution>-<hash>\<C>_<P>\` | One configuration's `compile_commands.json`, `meta.json` and clangd index. Safe to delete |
| `%LOCALAPPDATA%\lazymsbuild\<repo>-<hash>\` | Other state: `status.json`, `errors.txt`, logs. Safe to delete |

Set `LAZYMSBUILD_STATE_DIR` to override the state root and `LAZYMSBUILD_CONFIG_DIR` to override the
lazymsbuild user configuration directory. Set `LAZYMSBUILD_CLANGD_CONFIG` to the clangd user
`config.yaml` path for tests and sandboxes; clangd itself still reads the real file.

With the default `[clangd] index = "per-configuration"`, `lazymsbuild init` and `switch` maintain a
marked block in clangd's user `config.yaml`. Only that repository's `PathMatch` section is changed;
other user settings are preserved. Each managed YAML document ends with `...` (not `---`), so a
following human-written document is separate and valid. Restart clangd after switching so it opens the
configuration's index. Set `[clangd] index = "shared"` to remove the managed block and use the
published `compile_commands.json` with clangd's previous shared-index behaviour.

## How the database stays complete

There are two ways to get compile commands out of MSBuild, and lazymsbuild uses both:

- **Design-time (`sync`)**: Microsoft's msbuild-extractor-sample evaluates every project without
  building. Complete, but only as current as its last run.
- **Build-time**: lazymsbuild's MSBuild logger records the command lines of every build. Exact
  and free, but a build only compiles what changed.

`sync` builds the database of a configuration; each build then updates the entries of the files
it compiled, replaces a project's entries when the project was rebuilt successfully, and drops
the entries of files that left their project. MSBuild hands cl.exe some settings outside the
command line (the *VC++ Directories*, the target architecture); lazymsbuild adds them to the
entries so clang tools see what the compiler saw. Clang tools cannot use MSVC's precompiled
headers, so entries that use one also get `/Y-`, and clang-tidy works on them too. Clang warns
about more than cl.exe, so entries with `/WX` also get `/WX-`: warnings stay warnings instead of
stopping clang with errors that are not in the code.
`docs/design.md` has the details and the measurements behind them.

## Privacy

lazymsbuild makes no network connection, collects nothing and never updates itself. Its logs stay
in the state directory. When you report an issue, attach `lazymsbuild doctor --report` (paths
masked, no project names) and a minimal solution that reproduces it, never your company's logs or
solutions.

## Troubleshooting

- **`doctor` warns about hostfxr.dll**: the design-time extractor needs the .NET `hostfxr.dll` next
  to it when it cannot find Visual Studio's MSBuild; `scripts/install-extractor.ps1` puts it there.
- **"... is tracked by Git"**: the repository commits its own `compile_commands.json`; use
  `lazymsbuild init --mode external`, or stop tracking the file.
- **"... was not written by lazymsbuild"**: another tool wrote `compile_commands.json`. Pass
  `--force` (the TUI asks) to replace it.
- **"other databases"** in `check`: an older `build/compile_commands.json` (for example from a
  `:CompileCommands` setup) that clangd may read; delete it.
- **A project cannot be built on its own** in some configuration: the solution configuration does
  not build it, so MSBuild has no target for it.

## Documentation

- [docs/config.md](docs/config.md): every setting, key and environment variable
- [docs/editors/lazyvim.md](docs/editors/lazyvim.md): LazyVim: clangd, `:CompileCommands`,
  quickfix, a notification when a build ends, the TUI in a floating terminal
- [docs/editors/vscode.md](docs/editors/vscode.md): VS Code with the clangd extension and a build task
- [docs/formats.md](docs/formats.md): `lazymsbuild path`, `status.json`, `errors.txt` and the
  database files, for editor integrations and scripts
- [docs/design.md](docs/design.md): how it works and why, with the measurements behind it

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). The test solutions in `tests/fixtures/` are synthetic; please
keep it that way.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT)
at your option. Third-party notices: [THIRD_PARTY.md](THIRD_PARTY.md).
