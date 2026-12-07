# VS Code

In repo-root mode (the default) VS Code needs only clangd: it finds `compile_commands.json` and
`.clangd` at the repository root by itself.

## 1. clangd

1. Install the **clangd** extension (`llvm-vs-code-extensions.vscode-clangd`). It downloads clangd
   when there is none.
2. When it asks, let it turn off IntelliSense of Microsoft's C/C++ extension; two language servers
   on the same files disagree.
3. In the repository: `lazymsbuild init`, then `lazymsbuild sync` (or a rebuild from the TUI).
4. Open a `.cpp` file. *Go to Definition* and the diagnostics use the solution's include paths and
   defines.

clangd reads a changed `compile_commands.json` again the next time it needs a compile command (the
next edit of an open file). After `lazymsbuild switch "<Configuration|Platform>"`, run
*clangd: Restart language server* so clangd opens that configuration's retained background index.

## 2. Building from VS Code

`lazymsbuild build -q` prints only errors and warnings, in the MSVC format VS Code's `$msCompile`
problem matcher reads, so they appear in *Problems* with links to their place. Put this in
`.vscode/tasks.json`:

```json
{
  "version": "2.0.0",
  "tasks": [
    {
      "label": "lazymsbuild: build",
      "type": "process",
      "command": "lazymsbuild",
      "args": ["build", "-q"],
      "problemMatcher": "$msCompile",
      "group": { "kind": "build", "isDefault": true }
    },
    {
      "label": "lazymsbuild: rebuild",
      "type": "process",
      "command": "lazymsbuild",
      "args": ["build", "--rebuild", "-q"],
      "problemMatcher": "$msCompile",
      "group": "build"
    },
    {
      "label": "lazymsbuild: sync",
      "type": "process",
      "command": "lazymsbuild",
      "args": ["sync"],
      "problemMatcher": []
    },
    {
      "label": "lazymsbuild",
      "type": "process",
      "command": "lazymsbuild",
      "problemMatcher": [],
      "presentation": { "panel": "dedicated", "focus": true }
    }
  ]
}
```

`Ctrl+Shift+B` runs the build; the last task starts the TUI in a terminal panel. The errors of
the last build, however it was started, are also in `errors.txt` in the state directory
(`lazymsbuild path --state`).

## External mode

With the default per-configuration index, `lazymsbuild init --mode external` writes the
repository-specific block in `%LOCALAPPDATA%\clangd\config.yaml` itself: files below the
repository read the active configuration's database, and each configuration keeps its own
index. Nothing is needed in VS Code's settings.

Do not put `--compile-commands-dir` in `clangd.arguments`. A command-line option is stronger
than `config.yaml`: every file in the window would read that one database (other
repositories of a multi-root workspace included), and the index would no longer follow the
configuration.

With `[clangd] index = "shared"`, add the block printed by `init` to `config.yaml` manually.
Only when you cannot use `config.yaml` at all, and the window holds this one repository, give
clangd the directory that `lazymsbuild path --db` prints:

```json
{ "clangd.arguments": ["--compile-commands-dir=C:\\Users\\you\\AppData\\Local\\lazymsbuild\\repo-1a2b3c4d\\active"] }
```
