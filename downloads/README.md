# HexLeaf Rust — Apple Silicon development preview

[Download the tested macOS ARM64 ZIP](https://github.com/manoharkannepalli/HexLeaf-Rust/raw/main/downloads/HexLeaf-macos-arm64-paged-candidate.zip).

Built and locally tested on a MacBook Air M2 on December 25, 2026. The ZIP is ad-hoc signed, not Apple notarized. Extract the ZIP and move the application to Applications if permitted by macOS. Do not bypass operating system security protections. This is a development candidate, not a stable release.

See the [M2 acceptance report](../docs/QA-M2-2026-12-25.md), [packaged self-test](paged-self-test.json), and [checksum](SHA256SUMS.txt).

The [source commit](https://github.com/manoharkannepalli/HexLeaf-Rust/commit/83bbf3e567564b19bbd0410d4b086fd7b56d4201) is undergoing [cross-platform CI](https://github.com/manoharkannepalli/HexLeaf-Rust/actions/runs/51755568613). Windows, Linux and Intel macOS packages will be eligible for a prerelease only after all required CI gates pass.
