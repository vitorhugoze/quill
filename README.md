# quill

A terminal text and code editor written from scratch in Rust with zero external dependencies (standard library only).

## Features

- **Editing & Buffers**: Multi-buffer tabs, horizontal/vertical splits, undo/redo with grouping, auto-indent, bracket/quote closing, line operations, and system clipboard / OSC 52 support.
- **Search & Navigation**: Literal and regex-lite find/replace, project-wide grep, fuzzy file finder (`Ctrl+P`), command palette (`Ctrl+Alt+P`), command line (`:`), bookmarks, marks, and macros.
- **Code & Text**: Syntax highlighting for 15+ languages, word/path completion, snippets with tab stops, LCS diff, English spell checker, visual line wrapping, and text statistics.
- **Files & UI**: UTF-8/Latin-1/UTF-16 encoding and LF/CRLF detection, atomic saves with optional `.bak` backup, 6 color themes, SGR mouse support, and cell-diff rendering.

## Build & Run

Requires stable Rust (`cargo`) on Linux/macOS (or WSL on Windows).

```bash
cargo build --release
./target/release/quill file.txt
```

Common flags:

```bash
quill +42 src/main.rs       # open at line 42
quill --restore             # reopen previous session
quill --init-config         # create ~/.config/quill/config.toml
quill --theme ocean x.txt   # override theme
```

## Key Bindings

| Key | Action |
|---|---|
| `Ctrl+S` / `Ctrl+Q` | Save / Quit |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo |
| `Ctrl+F` / `Alt+H` | Find / Replace |
| `Ctrl+P` / `Ctrl+Alt+P` | Fuzzy open / Command palette |
| `Ctrl+N` / `Ctrl+W` | New / Close buffer |
| `Ctrl+Space` | Autocomplete |
| `F1` | Built-in help |

## Tests

```bash
cargo test
```
