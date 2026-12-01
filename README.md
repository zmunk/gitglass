# gitglass

A Git porcelain TUI combining status and partial-content staging in a single
binary.

## Usage

```bash
gitglass status              # Interactive git status with configurable keybindings
gitglass status --inline     # Content-sized status panel, preserving scrollback
gitglass branch              # List and switch branches
gitglass branch --inline     # Content-sized branch panel
gitglass log --inline        # Content-sized log panel
gitglass diff <file>         # Stage/unstage content changes line-by-line or by hunk
```

## Installation

```bash
cargo install --path .
```

Requires a recent Rust toolchain and Git CLI (2.31+).

## Default command

To run `gitglass status` when invoking `gitglass` without arguments, add this
at the top of `$XDG_CONFIG_HOME/gitglass/config.toml` (or
`~/.config/gitglass/config.toml`), before any table headers:

```toml
default_command = "status"
```

Supported defaults are `status`, `log`, and `branch`. Without this setting, `gitglass`
shows help. Explicit subcommands and `--help` / `-h` always take precedence.

### Default inline mode and height

Set inline defaults independently for each viewer:

```toml
default_command = "status"

[status]
inline = true
inline_max_height = 20
hint_background = "#383838"

[log]
inline = true
inline_max_height = 30

[branch]
inline = true
inline_max_height = 15
```

`inline` defaults to `false`. `--inline` and `--fullscreen` override the viewer's
configured mode (for example, `gitglass status --fullscreen`). With a configured
`default_command`, `gitglass --fullscreen` and `gitglass --inline` apply to that
command. `default_command` remains a command name without flags.

`inline_max_height` is an optional positive integer (1–65535) limiting the entire
inline panel, including hints and messages, in terminal rows. The panel still
fits its contents and never exceeds the terminal height. Omit the setting to
allow the full terminal height; fullscreen mode ignores the cap.

`status.hint_background` sets the hint line background in both modes. It accepts
named colors or `#RRGGBB` (default: `#383838`); use `"reset"` for the terminal background.

## Subcommands

### `gitglass status`

Displays `git status -s` output with Git's configured colours.  Navigate with
`j`/`k`, scroll with `Ctrl-D`/`Ctrl-U`, and press `?` to toggle the keybinding
help.

Use `gitglass status --inline` to stay in the main terminal buffer instead of
opening a fullscreen alternate screen. The panel grows and shrinks with the
status rows, help, and feedback messages, up to the full terminal height. Longer
lists scroll normally.

Configure custom keybindings in `$XDG_CONFIG_HOME/gitglass/config.toml`
(falling back to `~/.config/gitglass/config.toml`):

```toml
[status]
[[status.keybindings]]
key = "e"
command = 'nvim -- "$FILE"'
description = "Edit focused file"

[[status.keybindings]]
key = "s"
command = 'git add -- "$FILE"'
description = "Stage focused file"

[[status.keybindings]]
key = "g"
command = 'lazygit'
description = "Open lazygit"
```

Keys support `ctrl-`, `alt-`, and `shift-` modifiers.  Commands run through
`sh -c` with the focused file path exported as `$FILE`.  See the expanded
help (`?`) for the full key reference.

Log commands support the same options under `[[log.keybindings]]`, with the
selected commit's full hash exported as `$HASH`:

```toml
[[log.keybindings]]
key = "y"
command = 'copy "$HASH"'
description = "Copy commit hash"
success_message = "Commit hash copied"
```

The `copy` command must be available to `sh -c`. Press `i` in the log to toggle
commit details. See [log documentation](log/README.md) for selection behavior
and command options. Use `gitglass log --inline` for a content-sized main-screen
panel with no top padding. It resizes with log entries and the open side pane,
up to full terminal height, and clears hints on quit. The
repository footer appears only when the panel reaches the terminal's full height.

### `gitglass branch`

Use `gitglass branch --inline` for a dynamically sized panel, up to full terminal
height. Inline mode omits the path footer and clears hints/help on quit, leaving
the branch list in scrollback.

Lists local branches first, followed by grey remote branches. Each group uses
the log branch menu's most-recent-commit-first order. The current branch is
green and marked `*`; the cursor is
marked `>`. Navigate with `j`/`k` or arrows, scroll with `Ctrl-D`/`Ctrl-U`,
toggle help with `?`, and quit with `q` or `Esc`.

Press Space to switch to the selected branch. Switching is refused if there
are staged, unstaged, or untracked changes (including dirty submodules).
Remote branches remain selectable for custom actions, but Space does nothing
when a remote branch is selected. Git failures appear in the footer without closing
the list.

Custom actions use the same options as status/log under `[[branch.keybindings]]`.
The selected branch's name is exported as `$BRANCH` (e.g. `topic` or
`origin/topic`, without the `refs/heads/` or `refs/remotes/` prefix):

```toml
[[branch.keybindings]]
key = "y"
command = 'copy "$BRANCH"'
description = "Copy branch name"
success_message = "Branch name copied"
suspend = false
```

Quote `"$BRANCH"` in commands to keep branch names as shell data. The list
refreshes periodically and after actions, preserving the selected branch.

### `gitglass diff <file>`

Open a single tracked file for partial-content staging.  Three tabs are
available:

| Tab | Compares | Actions |
| --- | --- | --- |
| **Working** | Index ↔ working tree | Stage, discard |
| **Staged** | HEAD ↔ index | Unstage |
| **Preview** | Index content | Read-only |

Use `gitglass diff --staged-if-clean <file>` to start on Staged when that file
has at least one staged content change and no unstaged content changes.
Otherwise, `diff` starts on Working.

Navigate changes with `j`/`k`, toggle line/hunk mode with `Tab`, and use
`v` for anchored multi-line selection. While selecting, `o` swaps the cursor
and anchor so you can adjust the other end without changing the selected range.
Changes apply immediately — there is
no commit step.  See the on-screen footer for the full control reference.

Configure the removed-line and line-number colors in `$XDG_CONFIG_HOME/gitglass/config.toml`
(or `~/.config/gitglass/config.toml`):

```toml
[diff]
removed_color = "#e06c75"
line_number_color = "darkgray"
```

The default is `"red"` (your terminal's ANSI red). Named colors such as
`"lightred"` and `"magenta"`, or hex colors in `"#RRGGBB"` format, are supported.
`removed_color` affects removed lines in both Working and Staged diffs.
`line_number_color` affects only the numbers in all three tabs, preserving
selection backgrounds and content colors. When omitted, numbers inherit the
line's color as before.

## Workspace structure

```
gitglass/           ← workspace root & main binary
├── core/           ← shared terminal init, signal handling
├── status/         ← gitglass-status library (git status TUI)
├── branch/         ← gitglass-branch library (branch switching TUI)
├── diff/           ← gitglass-diff library (partial staging TUI)
└── src/main.rs     ← subcommand dispatch
```

## License

MIT
