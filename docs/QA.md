# HexLeaf Rust — engineering QA plan

**Status:** Apple Silicon development candidate passed 42 automated regressions and 7 packaged smoke checks. See [M2 acceptance evidence](QA-M2-2026-12-25.md). Full cross-platform validation is pending; the stable release remains blocked.

## Quality gates

| Area | Automated gate | Additional verification |
| --- | --- | --- |
| Build | Four native runner targets build and run Rust tests | Inspect errors and fix before retest |
| Data integrity | Encoding/newline round trips, corrupt input, atomic-save failure, external modification | Real files with permissions, non-ASCII names, multi-tab save/close |
| Functional | Search, regex, replace, Unicode offsets, transforms, tab lifecycle, recovery and private tabs | Keyboard access, dialogs, focus, undo/redo, drag/drop, folder search |
| UI | Headless egui layout smoke for small/large windows and light/dark themes | Actual desktop screenshots and visual review on every platform |
| Installers | Silent install/run/uninstall on Windows; run mounted DMG; run AppImage and extracted deb | Fresh standard-user desktops, Start/Applications menu, installer UI, permissions |
| Security | Rust advisory audit; private data exclusion and invalid/bounded input tests | Review dependencies and workflow supply chain; code signing/notarization before public stable release |
| Resource use | Explicit memory limits and bounded search/replace tests; per-package size and self-test timing | Measure real GUI idle RSS, launch-to-first-frame, idle CPU and editing responsiveness |
| Recovery | Corrupted session, saved-vs-dirty recovery, private-tab exclusion | Kill/relaunch from a disposable profile, low disk space, permission errors |

## Test data and evidence

Tests use temporary directories and invented text only (no personal files or production data). Each packaged executable supports `--self-test <report.json>`, which performs local file I/O and verifies search, encoding, recovery and conflict guards. It writes a JSON report with platform, architecture and elapsed time; this does **not** measure GUI startup or idle RAM. Workflow artifacts include installer packages, reports and checksums. The dependency audit is separate from packaging; both must pass.

## Performance targets (not measured)

- Aim for under 20 MB installer; report actual compressed sizes by OS; avoid stripping needed components for the sake of size.
- Aim for under 50 MB idle resident memory and under 1% idle CPU; record at least 3 idle measurements after warm-up on each OS.
- Aim for first editable frame within 1 second (cold and warm measured separately); repeat at least 5 times, report median and slowest.
- Test 1 KiB, 128 KiB, 1 MiB, 4 MiB, and editable-boundary documents; repeated open/close, large paste, undo/redo, and 100-tab limit. Measure before/during/after, record any sustained growth.
- Benchmark native MacBook M2 and comparable Windows/Linux desktops; CI shared-runners are useful for regressions, not absolute latency/RAM claims.

## Release criteria

1. All required tests, package smoke and audit pass on the same commit; no skipped or failed platform silently treated as a pass.
2. No unresolved critical/high data-loss, crash, privacy, or installer defects; record reproducible defects and add regression cases before fixes.
3. Interactive acceptance tests on fresh Windows, macOS and Linux desktops. Verify packaging, OS security behavior, launch, edit, save, recovery and uninstall.
4. Verify file sizes, signatures where applicable, checksums, README, and release notes. Resolve the dependency lockfile on CI and commit it before stable release; pin third-party action and packaging tool versions for reproducibility.
5. Do not auto-publish from development workflow. Keep stable release blocked until interactive and performance evidence is reviewed.

## Current known limitations

First port is not feature-complete versus the Swift app; no real desktop test has yet passed. Mac package is ad-hoc signed and Windows package unsigned. AppImage and deb packaging require platform validation. Self-test covers the application logic and bundled binary, but cannot prove UI behavior, performance, or dependency-free execution on every distribution.
