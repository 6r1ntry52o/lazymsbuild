# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). The public formats
(`status.json`, the output of `lazymsbuild path`, the database and meta files, the build logger's
events) carry a `format_version` and follow the same rules.

## [Unreleased]

### Changed

- The build logger records its PDB and source paths under `/_/logger/` (`PathMap`), not the folder
  it was built in.

## [0.2.1] - 2026-12-14

The first release since 0.1.2: 0.2.0 was tagged, but its release build stopped before it published
anything.

### Added

- A Windows GUI (`lazymsbuild-gui`) for switching configurations and running build operations, in
  English and Japanese.
- Per-configuration compilation database directories and retained clangd background indexes.
- `lazymsbuild switch` and `lazymsbuild status`, with `--all-solutions` status and JSON output.
- Managed repository-specific clangd user configuration blocks for `[clangd] index =
  "per-configuration"` (the default).
- `sync --keep-active` and `build --keep-active` to work on a configuration without making it
  active or publishing it.
- `LAZYMSBUILD_CLANGD_CONFIG` to redirect lazymsbuild's clangd user configuration path for tests
  and sandboxes.
- `check --json` reports per-project files and configuration types, and `check --all-profiles`
  checks every solution configuration with one project-file load.
- `lazymsbuild relocate`: keeps a repository's state in another folder (a tool's own, such as
  repoprobe's), moving what is there (across drives too), and remembers it in a redirect
  (`redirects\<repo>-<hash>.json`) that every run reads. The redirect can carry the output mode and
  the binary log the folder's owner needs; in external mode relocate removes the databases
  lazymsbuild had published into the repository and makes sure clangd's block names the active
  configuration. `--mode` becomes the repository's mode. `path --json` reports `redirect`.
- `build.binlog_place = "configuration"`: the newest build of each configuration keeps its binary
  log as `build.binlog` in the configuration's folder. `build --json` and `status.json` report
  `binlog`.

### Changed

- Profile databases and metadata now live under a directory for each configuration; existing flat
  state files are renamed in place.
- With the per-configuration index, `init` no longer suggests `--compile-commands-dir` for external
  mode: clangd finds the database through its `config.yaml`, and the option would override that for
  every file of the window. Remove it from `clangd.arguments` if you added it.
- `doctor` checks that clangd's managed block points at the active configuration. Set `[clangd]
  index = "shared"` to retain the previous published-database index behaviour.
- In `sync --json` and `build --json`, `profile` is the configuration the command worked on, and
  `active` is the active configuration after the command.

### Fixed

- Managed clangd configuration blocks now end YAML documents with `...`, avoiding empty-document
  config errors between managed and user settings.
- Build-time compile entries now add `-ferror-limit=0` like design-time entries, preventing clangd
  from stopping at clang's default limit of 20 errors.
- `status --all-solutions` now reports every solution when the repository contains several.
- Design-time databases now omit entries from projects that the selected solution configuration
  does not build.

## [0.1.2] - 2026-11-01

### Added

- The TUI lists the solutions at startup when a repository has several (the whole repository, three
  levels down), starting on the one used last. `--solution` and the `solution` setting skip the list.

### Changed

- From the repository root, a remembered solution in a subdirectory now goes before a solution at
  the root, so that commands and editors use what was chosen in the TUI. A solution in the directory
  a command runs in still goes first.

## [0.1.1] - 2026-10-25

### Changed

- LazyVim plugin file: `<leader>mb` / `<leader>me` say that lazymsbuild is not on `PATH` (with
  `vim.g.lazymsbuild_install_hint` telling how to install it) instead of opening a terminal that
  fails.

### Fixed

- `/WX-` after `/WX` in every entry. clang warns about more than cl.exe, so with `/WX` (and
  `/external:W4`, which reaches into the Windows SDK and the standard library) clangd stopped at its
  error limit and reported errors that are not in the code. The build's `/WX` stays in the entry.

## [0.1.0] - 2026-10-25

### Added

- `.sln` and `.slnx` parsing: C++ projects, nested solution folders, configuration mapping
  (including the `.slnx` rules of Microsoft.VisualStudio.SolutionPersistence), and MSBuild target
  names (`Libs\MyApp_Core`, collisions resolved like MSBuild).
- MSBuild discovery through vswhere, limited to installations with the C++ build tools, preferring
  the solution's Visual Studio version, and using the 64-bit MSBuild for Visual Studio 2022 and later.
- Builds in a Job Object (cancel ends the whole process tree), with `status.json`, `errors.txt` and
  per-build logs in the state directory, and `build.lock` against concurrent builds.
- The build logger (`LazyMsBuild.Logger.dll`) and method B: compile commands of every build,
  batches split per file, with the target architecture and `IncludePath` /
  `ExternalIncludePath` added.
- `/Y-` after precompiled-header options in every entry, so that clang-tidy (which does not read
  `.clangd`) works on sources that use a precompiled header.
- Method A: `sync` through msbuild-extractor-sample, following `msbuild-extractor.json`.
- One database per configuration, with upsert, rebuild replacement, and garbage collection by the
  project's source list; published atomically to `compile_commands.json`.
- Sources a target adds while the build runs (not listed in the project file) keep their entries
  and are not reported as orphans.
- The first configuration is Debug on this machine's platform when the solution has one.
- Paths are compared case-insensitively and with 8.3 short names (`C:\Users\RUNNER~1`) written in
  full, so a solution opened through `%TEMP%` matches what MSBuild reports.
- `init`, `sync`, `build`, `check`, `doctor`, `path` and `completions` commands, with `--json`,
  `-C`, `--solution`, `-q` and `-v`.
- `check`: coverage, stale projects, entries of deleted files, duplicates, whether
  `compile_commands.json` is the published database, other databases clangd would read, and
  whether the generated files are kept out of Git.
- `doctor`: the solution, MSBuild, the design-time extractor (and its `hostfxr.dll`), the build
  logger, clangd and its configuration, `.clangd`, Git and the database, and the tools alone when
  no solution can be chosen (`clangd --check` with `--check-locations=false`, at most 120 s per
  file); `--report` masks paths and leaves out project, file and
  configuration names, for bug reports.
- `--solution` is remembered: later commands and editors use the same solution.
- The TUI: targets as a tree of solution folders, configurations as a table of configuration and
  platform (without those no C++ project builds in), actions, log and errors, and
  the database status; lazygit keys, all configurable in `[keys]`; filter, menu and help;
  builds run in the background and can be cancelled; `e` opens an error in the editor at its
  line (`ui.edit_at_line`, `LAZYMSBUILD_EDITOR`); one pane at a time below 70 columns.
- Configuration in `config.toml` and the repository's `.lazymsbuild.toml`, with unknown keys
  reported as warnings, and `schema/config.schema.json` for editor completion.
- Editor guides: LazyVim (`docs/editors/lazyvim.md`: clangd, `:CompileCommands`, quickfix, a
  notification when a build ends, the TUI in a floating terminal) and VS Code
  (`docs/editors/vscode.md`).
- `docs/formats.md`: the public formats (`lazymsbuild path`, `status.json`, `errors.txt`, the
  database and meta files, the build logger's events).
- `scripts/install-extractor.ps1`: installs a pinned msbuild-extractor-sample, checked by its
  SHA256, and the `hostfxr.dll` it needs.
- Release archives for x64 and ARM64 with the build logger, `SHA256SUMS`, the third-party
  licenses, and cargo-binstall metadata.
- `README.ja.md`.

[Unreleased]: https://github.com/6r1ntry52o/lazymsbuild/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/6r1ntry52o/lazymsbuild/compare/v0.1.2...v0.2.1
[0.1.2]: https://github.com/6r1ntry52o/lazymsbuild/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/6r1ntry52o/lazymsbuild/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/6r1ntry52o/lazymsbuild/releases/tag/v0.1.0
