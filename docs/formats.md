# Public formats

Editors and scripts may read these. Each has a `format_version`. Adding a field is backwards
compatible and keeps the version; renaming, removing or changing the meaning of a field raises it,
and is listed in `CHANGELOG.md`. Readers should ignore fields they do not know.

Paths are absolute, times are RFC 3339 with the local offset (`2026-10-23T12:00:00.000+09:00`),
files are UTF-8 without a BOM.

## `lazymsbuild path`

Where things are, so that an editor never computes lazymsbuild's directories itself.

| Command | Prints |
|---|---|
| `lazymsbuild path --db` | The directory of the published `compile_commands.json` (clangd's `--compile-commands-dir`) |
| `lazymsbuild path --state` | The state directory (`status.json`, `errors.txt`, `logs\`) |
| `lazymsbuild path --config` | The user configuration directory |
| `lazymsbuild --json path` | All of them: |

```json
{
  "format_version": 1,
  "solution": "C:\\src\\repo\\MySolution.sln",
  "root": "C:\\src\\repo",
  "mode": "repo-root",
  "profile": "Debug|x64",
  "db": "C:\\src\\repo",
  "db_file": "C:\\src\\repo\\compile_commands.json",
  "state": "C:\\Users\\you\\AppData\\Local\\lazymsbuild\\repo-1a2b3c4d",
  "redirect": null,
  "status": "C:\\Users\\you\\AppData\\Local\\lazymsbuild\\repo-1a2b3c4d\\status.json",
  "errors": "C:\\Users\\you\\AppData\\Local\\lazymsbuild\\repo-1a2b3c4d\\errors.txt",
  "config": "C:\\Users\\you\\AppData\\Roaming\\lazymsbuild"
}
```

All of them take `-C <dir>` to ask about another directory's project. With several solutions in a
repository, the one used last is chosen. `redirect` is the redirect file when the state is in
another folder (below), otherwise `null`.

## `lazymsbuild relocate` and the redirect

A tool that keeps everything it makes for a repository in one folder of its own moves
lazymsbuild's state for the repository there:

```
lazymsbuild -C <repo> relocate --state-dir <DIR> [--mode external] [--binlog configuration] [--owner <name>] [--no-move]
lazymsbuild -C <repo> relocate --default
```

It needs a Git repository (the state is per repository root). It refuses while a build or sync
holds `build.lock`, and moves only into a new or empty folder (`--no-move` points at a folder as it
is, and leaves the current one alone). Across volumes it copies, then removes the old folder. It
then writes the redirect, `%LOCALAPPDATA%\lazymsbuild\redirects\<repo>-<hash>.json` (under
`%LAZYMSBUILD_STATE_DIR%` when that is set), which every later run reads:

```json
{
  "format_version": 1,
  "root": "C:\\src\\repo",
  "state_dir": "D:\\repoprobe\\repos\\repo-3f9c2a\\compdb",
  "owner": "repoprobe",
  "output_mode": "external",
  "binlog": "configuration"
}
```

`output_mode` and `binlog` (`build.keep_binlog` with `build.binlog_place`) are what the folder's
owner needs; they apply over the configuration files. relocate's `--mode` also becomes the
repository's mode, over the one `init --mode` chose (a later `init --mode` decides again). When the redirect's folder's parent does not exist (a drive that is not connected),
lazymsbuild stops with an error instead of starting over in the default place;
`relocate --default` still works then and forgets the folder.

After the move, relocate puts right what named the old place: clangd's managed block points at the
same configuration folder under the new one (in external mode, a repository without a block gets
the active configuration's, as `switch` writes it: clangd finds the database only through the
block), and in external mode the databases lazymsbuild had
published into the repository are removed (not one that changed since lazymsbuild wrote it, or
that Git tracks). `--json` prints:

```json
{
  "format_version": 1,
  "root": "C:\\src\\repo",
  "from": "C:\\Users\\you\\AppData\\Local\\lazymsbuild\\repo-1a2b3c4d",
  "to": "D:\\repoprobe\\repos\\repo-3f9c2a\\compdb",
  "moved": "rename",
  "redirect": "C:\\Users\\you\\AppData\\Local\\lazymsbuild\\redirects\\repo-1a2b3c4d.json",
  "mode": "external",
  "removed_outputs": ["C:\\src\\repo\\compile_commands.json"],
  "kept_outputs": [],
  "clangd_config": "C:\\Users\\you\\AppData\\Local\\clangd\\config.yaml",
  "warnings": []
}
```

`moved` is `rename`, `copy`, or `null` when nothing moved (already there, nothing to move, or
`--no-move`). Running it again with the same folder changes nothing.

## `sync --json` and `build --json`

The completed operation has these fields:

```json
{
  "state": "succeeded",
  "exit_code": 0,
  "solution": "C:\\src\\repo\\MySolution.sln",
  "profile": "Release|x64",
  "active": "Debug|x64",
  "published": false,
  "publish_error": null,
  "db": {},
  "started_at": "2026-10-23T12:00:00.000+09:00",
  "finished_at": "2026-10-23T12:00:04.000+09:00"
}
```

`profile` is the configuration the command worked on. `active` is the active configuration after
the command, or `null`. `published` says whether this operation wrote the published
`compile_commands.json`; deliberately not publishing with `--keep-active` is not an error and
leaves `publish_error` as `null`. The output also includes diagnostics, errors and warnings, notes,
the log path, and `binlog`: the binary log the build wrote (`build.keep_binlog`), or `null`.

## `status.json`

In the state directory. Written when a build or sync starts, every second while it runs, at every
state change, and when it ends. It is always replaced as a whole (a new file renamed over the old
one), so watch the **directory** for changes to `status.json`, not the file itself.

```json
{
  "format_version": 1,
  "state": "building",
  "profile": "Debug|x64",
  "target": "Libs\\MyApp_Core",
  "verb": "Build",
  "solution": "C:\\src\\repo\\MySolution.sln",
  "started_at": "2026-10-23T12:00:00.000+09:00",
  "finished_at": null,
  "errors": 0,
  "warnings": 3,
  "pid": 12345,
  "log": "C:\\Users\\you\\AppData\\Local\\lazymsbuild\\repo-1a2b3c4d\\logs\\20261023-120000.log",
  "db": {
    "path": "C:\\src\\repo\\compile_commands.json",
    "updated_at": "2026-10-23T11:58:02.114+09:00",
    "entries": 342,
    "delta": 2,
    "coverage": [342, 350],
    "stale_projects": []
  }
}
```

| Field | |
|---|---|
| `state` | `idle`, `syncing`, `building` (running), `succeeded`, `failed`, `cancelled` (ended) |
| `profile` | The configuration, `Configuration\|Platform` |
| `target` | The project's solution target name; `null` for the whole solution |
| `verb` | `Build`, `Rebuild`, `Clean` or `Sync` |
| `errors`, `warnings` | Counts so far, final once the run has ended |
| `pid` | The lazymsbuild process that runs it |
| `db` | The database after the last change: `delta` is the change in entries, `coverage` is [sources with an entry, sources compiled], `stale_projects` are the projects changed since their entries were captured. Missing before the first database exists |

A run has ended when `state` is not `syncing` or `building`. A new run has a new `started_at`;
compare it too, since a short run can start and end between two looks.

## `check --json`

One report is emitted for the requested profile, or the active profile by default:

| Field | Meaning |
|---|---|
| `profile` | The checked solution configuration |
| `database` | The absolute path to that configuration's database |
| `output` | The published `compile_commands.json` path |
| `database_exists` | Whether the profile database exists |
| `entries` | Number of compilation-database entries |
| `updated_at` | The database's last update time, or `null` |
| `methods` | Entry counts by capture method |
| `coverage` | Compiled sources covered by database entries, with missing paths |
| `stale` | Projects whose inputs changed after their entries were captured |
| `orphans` | Database entries that no project lists |
| `duplicates` | Sources built by more than one project |
| `sync` | Whether the published database matches (`in-sync`, `out-of-sync`, `no-output`, or `no-database`) |
| `other_databases` | Other `compile_commands.json` files clangd may read, and whether they shadow ours |
| `ignored` | Whether generated files are ignored by Git |
| `unresolved` | Project item specifications lazymsbuild could not resolve |
| `unreadable` | Project files lazymsbuild could not read |
| `problems` | Human-readable checks that make the report fail |
| `ok` | `true` when `problems` is empty |
| `projects` | Readable C/C++ projects in solution order |

Each `projects` item contains the solution `name`, the absolute `.vcxproj` `path`, whether the
solution configuration `builds` it, the mapped project's `configuration_type` (or `null`), and the
absolute `sources`, `excluded`, and `headers` item paths for the mapped project configuration.
`--all-profiles --json` emits an array of these same reports in solution configuration order;
text output prints one report after another. `--all-profiles` cannot be combined with `--profile`.

## `errors.txt`

In the state directory: the last build's errors, then its warnings, one per line, in the MSVC
format that Neovim's default `errorformat` and VS Code's `$msCompile` read:

```text
C:\src\repo\src\Core\core.cpp(19,23): error C2065: 'undeclared_name': undeclared identifier
LINK : error LNK1104: cannot open file 'x.lib'
```

A fatal error is written as `error` (its code, `C1xxx`, says it is fatal); a message without a
place starts with its tool (`LINK`, `MSBUILD`).

## The databases

`compile_commands.json` follows the [JSON Compilation Database](https://clang.llvm.org/docs/JSONCompilationDatabase.html)
specification: `directory`, `file` (absolute), `arguments` (or `command` with
`output.format = "command"`), and `output` when known. Entries are sorted by file, so the same
database always gives the same bytes.

Each configuration's master copy is `profiles\<solution>-<hash>\<Config>_<Platform>.json` in the
state directory, next to its `.meta.json`:

```json
{
  "format_version": 1,
  "solution": "C:\\src\\repo\\MySolution.sln",
  "profile": "Debug|x64",
  "updated_at": "2026-10-23T12:01:05.000+09:00",
  "entries": {
    "c:\\src\\repo\\src\\core\\core.cpp": {
      "project": "C:\\src\\repo\\src\\Core\\MyApp.Core.vcxproj",
      "method": "build",
      "updated_at": "2026-10-23T12:01:05.000+09:00"
    }
  },
  "projects": {
    "c:\\src\\repo\\src\\core\\myapp.core.vcxproj": {
      "path": "C:\\src\\repo\\src\\Core\\MyApp.Core.vcxproj",
      "captured_at": "2026-10-23T12:00:00.000+09:00",
      "method": "build"
    }
  },
  "last_build": {
    "verb": "Build", "target": null, "result": "succeeded",
    "started_at": "2026-10-23T12:00:00.000+09:00", "finished_at": "2026-10-23T12:01:05.000+09:00",
    "errors": 0, "warnings": 3
  }
}
```

Keys are lower-case normalized paths. `method` is `design-time` (sync) or `build`. A meta file
of a newer format version is not misread: lazymsbuild starts its bookkeeping over (the entries
stay) until the next sync or build.

## The build logger's events

`LazyMsBuild.Logger.dll` writes one JSON object per line to the file lazymsbuild gives it; the
first line is `{"t":"hello","v":1,"msbuild":"17.14.51.32402"}`, and lazymsbuild refuses another
`v`. The lines are listed in `logger/CompileCommandLogger.cs`. This format is internal to a
lazymsbuild release (the DLL ships with the exe), so it may change between releases.
