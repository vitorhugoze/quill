# quill

A terminal text editor written **from scratch in Rust**, with no external
dependencies (standard library only). Terminal access uses ANSI escape
sequences and the system `stty` utility; pattern search, syntax
highlighting, themes, diffing, spell checking, and code completion are
all implemented inside the project itself.

## Building and running

Requirement: stable Rust (`cargo`). On Linux/macOS:

```bash
cargo build --release
./target/release/quill file.txt
```

Other ways to start it:

```bash
quill                       # open an empty buffer
quill +42 src/main.rs       # open already at line 42
quill a.txt b.txt           # several buffers (tabs)
quill --restore             # reopen the previous session's files
quill --init-config         # create ~/.config/quill/config.toml
quill --theme ocean x.txt   # theme for this run only
quill --help
```

Tests (420 unit tests):

```bash
cargo test
```

## Features

- **Editing**: insert/delete, line breaks with auto-indent, automatic
  closing of brackets and quotes, undo/redo with typing grouping and
  transactions, selection with Shift+arrows or mouse,
  copy/cut/paste (system clipboard via `xclip`/`xsel`/`wl-copy`/
  `pbcopy` when available, plus OSC 52), bracketed paste,
  duplicate/move/delete lines, comment/uncomment, indent/outdent
  selection, join lines, sort lines, format (trim whitespace,
  normalize indentation).
- **Buffers and panes**: several files in tabs, buffer list,
  horizontal/vertical split, saved and restorable session, recent
  files.
- **Search**: find in file with match highlighting, next/previous,
  replace all, search across all project files (grep), go to
  definition, rename symbol in file. The built-in pattern engine
  accepts literals and a regex subset
  (`. * + ? {m,n} [classes] ^ $ \d \w \s (groups) alternation`).
- **Navigation**: fuzzy file finder (Ctrl+P), command palette
  (Ctrl+Alt+P), command line with `:` at the start of a line, go to
  line, bookmarks (Alt+M / Alt+N / Alt+B), marks, registers and kill
  ring, recordable macros (F9/F10).
- **Code**: syntax highlighting for Rust, Python, JavaScript/
  TypeScript, C/C++, Go, Java, shell, HTML, CSS, JSON, TOML, YAML,
  Markdown, and SQL; matching bracket; indent guides; word/key
  completion (Ctrl+Space) and snippets with tab stops (Tab jumps
  between them); diff against the saved version.
- **Text**: English spell checker with suggestions, statistics (words,
  reading time, frequencies), visual wrapping of long lines (Alt+Z),
  absolute or relative line numbers, visible whitespace.
- **Files**: encoding detection (UTF-8, UTF-8 with BOM, Latin-1,
  UTF-16 LE/BE) and line-ending detection (LF/CRLF/CR), atomic saves
  with optional `.bak` backup, configurable autosave, warning when
  the file changes on disk, read-only mode.
- **Interface**: 6 color themes, clickable tab bar, status bar,
  built-in help generated from the actual key bindings (F1), mouse
  (click positions the cursor, drag selects, double-click selects a
  word, wheel scrolls), cell-diff rendering (no flicker).

## Main key bindings

| Key | Action |
|---|---|
| Ctrl+S / Ctrl+Q | save / quit |
| Ctrl+Z / Ctrl+Y | undo / redo |
| Ctrl+C / Ctrl+X / Ctrl+V | copy / cut / paste |
| Ctrl+F / F3 / Alt+P | find / next / previous |
| Alt+H | replace |
| Ctrl+P | open file (fuzzy) |
| Ctrl+Alt+P | command palette |
| Ctrl+O | open file by path |
| Ctrl+N / Ctrl+W | new buffer / close buffer |
| Alt+. / Alt+, | next / previous buffer |
| Ctrl+B | buffer list |
| Ctrl+G | go to line |
| Ctrl+Alt+G | search project files |
| Ctrl+A / Ctrl+D / Ctrl+L | select all / word / line |
| Ctrl+K / Alt+D | delete line / duplicate line |
| Alt+K / Alt+J | move line up / down |
| Ctrl+/ | comment/uncomment |
| Ctrl+Space | complete |
| Tab / Shift+Tab | indent / outdent (or next snippet tab stop) |
| Alt+Z / Alt+L / Alt+W | visual wrap / line numbers / visible whitespace |
| Alt+T | next theme |
| Ctrl+Alt+H / Ctrl+Alt+V | split horizontally / vertically |
| F6 | focus the other pane |
| F9 / F10 | record / replay macro |
| F12 / F2 | go to definition / rename symbol |
| F1 | help |
| Esc | cancel / close overlay / clear selection |

The full list, already reflecting your customizations, is in the
built-in help (F1).

## Command line

Type `:` at the start of a line (or use the palette) followed by a
command: `:save`, `:save-as name`, `:quit`, `:open file`, `:goto 42`
(or just `:42`), `:find term`, `:replace /old/new/`, `:grep TODO`,
`:theme ocean`, `:set tab_width=2`, `:wrap`, `:sort`, `:trim`,
`:stats`, `:diff`, `:spell`, `:macros`, `:marks`, `:registers`,
`:reload`, `:encoding latin1`, `:eol crlf`, `:session-save`,
`:shell cargo test`, `:help`.

## Configuration

`~/.config/quill/config.toml` (create it with `quill --init-config`):

```toml
tab_width = 4
use_spaces = true
line_numbers = true
relative_line_numbers = false
word_wrap = false
theme = "quill-dark"
autosave_seconds = 0
backup = true
trim_trailing_on_save = false
ensure_final_newline = true
highlight = true
show_whitespace = false
scroll_margin = 3
mouse = true
indent_guides = true
auto_indent = true
auto_close_brackets = true

[keybindings]
ctrl+b = "next_buffer"
```

Themes: `quill-dark`, `quill-light`, `ocean`, `forest`, `sunset`,
`mono`. Actions available for key bindings are listed in the help
(F1).

## Architecture

Each module has one responsibility and its own tests:

| Module | Responsibility |
|---|---|
| `main.rs` | command-line arguments and startup |
| `app.rs` | editor state, event loop, actions, overlays, screen drawing |
| `buffer.rs` | document (lines) and editing operations |
| `cursor.rs` | positions, movement, words (character columns) |
| `selection.rs` | character/line/block selection |
| `history.rs` | undo/redo with grouping and transactions |
| `terminal.rs` | raw mode via `stty`, key reading and decoding |
| `mouse.rs` | SGR mouse events and clickable regions |
| `render.rs` | cell buffer and diff rendering (ANSI) |
| `highlight.rs` | tokenizer and per-language syntax highlighting |
| `theme.rs` | colors, ANSI styles, and themes |
| `search.rs` | find/replace and pattern engine (regex-lite) |
| `fuzzy.rs` | fuzzy match scoring |
| `diff.rs` | line diff (LCS) and unified format |
| `completion.rs` | word, key, and path completion |
| `snippets.rs` | snippets with tab stops |
| `indent.rs` | auto-indent, brackets, comments |
| `wrap.rs` | visual wrapping and logical/visual line mapping |
| `config.rs` | configuration file and validation |
| `keymap.rs` | keys, default bindings, and customization |
| `commands.rs` | command line and palette |
| `help.rs` | built-in help generated from the actual bindings |
| `prompt.rs` | editable minibuffer with history and path completion |
| `encoding.rs` | UTF-8/Latin-1/UTF-16, BOM, LF/CRLF, binary detection |
| `fileio.rs` | atomic load/save, backup, metadata |
| `workspace.rs` | file listing, project grep, project root |
| `session.rs` | session and recent files |
| `clipboard.rs` | clipboard (external, OSC 52, internal) |
| `unicode_width.rs` | visual character width (CJK, emoji, combining marks) |
| `spell.rs` | English spell checker and edit-distance suggestions |
| `macros.rs` | macro recording and replay |
| `registers.rs` | named registers and kill ring |
| `marks.rs` | marks and bookmarks |
| `statistics.rs` | text statistics |

## Known limitations

- Built for Linux/macOS (uses `stty`); on Windows, WSL only.
- No language server (LSP): "go to definition" and "rename" use smart
  text search, not semantic analysis.
- Highlighting of block comments that start far above the visible
  area is approximate (scans back up to 500 lines).
- Very large files work, but syntax highlighting and search cost is
  proportional to file size.
- Some key bindings depend on the terminal sending the expected
  sequence (e.g. Ctrl+Tab, Ctrl+/); the default map has alternatives.
- Split view shows two panes; there are no per-pane tabs and no
  interactive pane resizing.
- The spell checker uses a lean built-in English dictionary;
  technical words may be flagged as errors.

## License

MIT — see `LICENSE`.
