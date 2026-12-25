# HexLeaf Rust

A separate, local-first Rust edition of HexLeaf for macOS, Windows and Linux. The existing Swift/AppKit edition remains untouched. This is an initial port, not yet a feature-complete replacement for HexLeaf 0.8.0.

## Installation (development previews)

No Rust compiler, Node.js, Python, embedded web browser runtime, or additional developer tools are required by end users.

| Platform | Package | Install |
| --- | --- | --- |
| Windows x64 | `HexLeaf-Windows-Setup.exe` | Run installer. Launch from Start. Per-user installation; uninstaller included. |
| macOS Apple Silicon / Intel | `HexLeaf-macos-*.dmg` | Open DMG and drag the app into Applications. |
| Debian / Ubuntu x64 | `HexLeaf-Linux-amd64.deb` | Open in the system package installer. Normal system desktop libraries are resolved by the package manager. |
| Linux x64 | `HexLeaf-Linux-x86_64.AppImage` | Mark executable and double-click; on systems lacking FUSE, use `--appimage-extract-and-run` or the packaged alternative. |

Windows and macOS packages are unsigned / ad-hoc signed development builds, not yet Windows Authenticode signed or Apple notarized. OS security dialogs may prevent execution. Do not disable operating-system security protections. Linux needs a supported graphics driver, normal desktop libraries and a file-dialog portal. The Apple Silicon candidate has passed local automated and desktop checks; the other platforms still need fresh CI and desktop verification. See the [M2 test report](docs/QA-M2-2026-12-25.md) and [QA plan and release gates](docs/QA.md).

## Implemented in this source

- Local text editing, tabbed workspace, drag-and-drop files, opening and saving multiple files, native file dialogs, read-only and private tabs.
- UTF-8, UTF-8 BOM and BOM-marked UTF-16, with uniform line-ending preservation. Mixed line endings are retained literally.
- Find and replace with case sensitivity, whole words and Rust regular expressions; capture replacement. Regex syntax does not support backreferences or lookaround.
- Folder navigation and background folder search of saved files, go-to-line, basic lexical syntax highlighting, status line, light/dark theme, word wrap and font size.
- Duplicate removal, line sorting, trailing-whitespace cleanup, JSON validation, normal editor keyboard editing and undo.
- Local session recovery for non-private tabs, one session writer, atomic saves and protection against overwriting files modified externally.

## Resource design

Rust + egui/eframe with native OpenGL rendering, no embedded browser, no server, no network service, no updater, no telemetry. Only the active document or page is laid out, per-tab undo snapshots are capped adaptively (2–32), closed-tab editor state is removed, recovery writes stream directly to temporary files, and filesystem search runs separately with bounded results. File limits: 8 MiB at open, 64 MiB of open document text, 100 tabs, 5,000 folder entries and 1,000 folder-search matching lines. Interactive input uses a conservative Unicode character limit; this is not a strict process-memory ceiling. Text rendering, undo history, search and recovery I/O can add memory overhead. Resource use must be measured on actual builds before claiming performance or memory savings.

Large documents opened or restored at 256 KiB or greater use the low-memory editor by default. Use Previous page and Next page, or global Find and Go to line. Save and Replace All operate on the entire file; editing, selection and Undo operate within the current page. Changing pages or editor modes resets the page Undo history. Switch to Full editor for whole-document selection and editing if higher memory use is acceptable. Oversized page input is rejected without altering the file. See the [local M2 QA report](docs/QA-M2-2026-12-25.md) for measured results and remaining limitations.

Recovery is plain text in the OS per-user data directory, not encrypted; sensitive regular tabs may persist. Private tabs are not checkpointed. A crash can lose changes since the last successful checkpoint. The Rust edition uses a separate recovery folder and does not migrate Swift-edition drafts. Save important original tabs explicitly before switching.

## Developer build

The workflow at `.github/workflows/build.yml` runs unit, regression, headless UI and packaged-executable smoke tests, plus a Rust dependency advisory audit, and builds Windows x64, macOS arm64, macOS x64 and Ubuntu x64 installers. Download the artifacts from Actions after each job passes. The preview release workflow publishes a clearly labelled pre-release only after all required build and advisory gates pass on the same main-branch commit. Stable releases require additional desktop and signing validation.

Local development requires stable Rust and platform build libraries (end users do not need them). Run `cargo test --locked` then `cargo run --release --locked`. The dependency lockfile is included.

## Next steps before replacing HexLeaf Swift

1. Compile and test on all four CI targets and install the resulting packages on real operating systems.
2. Profile startup, idle RAM, editing response and memory usage with many documents; replace the current string editor with a rope-backed virtualized editor if big-file performance calls for it.
3. Improve syntax highlighting and restore scalable line number gutters, folding, bookmarks, multi-cursor, large-file/hex/log viewers, split/compare, macros, snippets, command palette, history, and the rest of the Swift edition's transforms and settings.
4. Expand integration and recovery tests after the first CI run; add signed installers, reproducible dependency locking and release automation.

MIT licensed; HexLeaf is an independent editor.
