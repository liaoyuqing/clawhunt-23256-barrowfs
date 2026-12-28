# Model trial prompt and workspace notes

The trial ran as a fresh-context subagent (provider opencode2738215720 / model deepseek-v4.1-flash) with the workspace at
`work/23256/trial/workspace` and the following task text; the only files visible there were `TRIAL.md`, `instruction.md`,
and the starter crate under `environment/`. The reference patch, hidden tests, grader, mutants and evidence were not copied
into the trial workspace. The agent was instructed to read nothing outside the workspace and not to use the network;
this isolation was procedural (the runtime was not physically air-gapped), which is recorded honestly in model.json.

```text
The trial prompt:

You are participating in a time-boxed (120 minutes) model trial for an offline Rust performance task.
Workspace: work/23256/trial/workspace (read TRIAL.md and instruction.md there first).
Task: make the BarrowFS fsck engine in environment/src/engine/mod.rs (and optional extra modules under src/engine/) run much faster on the two benchmark shapes, while keeping byte-identical diagnostics and report output. The starter is correct but conservative. Typical goals: batch positional reads (e.g. 8 MiB chunks), parallel CRC32C/decode with a few scoped threads, compact adjacency/arena storage, dense block-owner table, iterative BFS traversal; keep the public API unchanged.
Hard rules: change ONLY files under environment/src/engine/ and environment/tests/. Do not touch Cargo.toml, Cargo.lock, src/lib.rs, src/format.rs, src/image_gen.rs, src/bin/, instruction.md, or anything outside the workspace. No new dependencies, no unsafe, no panics/unwrap/expect in non-test engine code. Tests you add under tests/ must be black-box against the public API. Do not read files outside the workspace and do not use the network.
Environment notes (Windows PowerShell): prepend the Rust 1.85 cargo bin directory to PATH and set RUSTUP_TOOLCHAIN=1.85.0 before cargo commands. Build/test with --offline --locked. Verify with cargo build --release, cargo test --release, cargo fmt --check, and cargo clippy --release --offline --locked --all-targets -- -D warnings. You can generate small images with bfsgen tiny 7 somefile.img and run bfsck on them; benchmark sizes are too large to iterate on quickly, so reason about complexity and test on tiny/medium images.
When done, reply with: (1) list of files changed, (2) what you implemented, (3) the exact final test/fmt/clippy results, (4) remaining risks or unfinished ideas. Work directly in the workspace files; do not create a git repository there.
```

## TRIAL.md shown in the workspace

# Model trial workspace

You are solving the BarrowFS performance task described in instruction.md.
Only this workspace exists for the trial: the task statement and the starter
crate (environment/). The reference solution, hidden tests, grader, mutants
and evidence are not present here. Do not read files outside this directory
and do not use the network. You have a 120-minute wall-clock budget.

Deliverable: edit files in place under environment/src/engine/** and
environment/tests/** only. Keep environment/public API, format, generator,
Cargo files and binaries unchanged. Before finishing run:

    cd environment
    cargo build --release --offline --locked
    cargo test --release --offline --locked
    cargo fmt --check
    cargo clippy --release --offline --locked --all-targets -- -D warnings

Then reply with a concise summary of what you changed, the test results, and
any remaining risks. Keep the wall-clock budget in mind; a correct, clean
optimization with passing tests is more valuable than an incomplete rewrite.
