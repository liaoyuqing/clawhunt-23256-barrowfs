# BarrowFS offline parallel fsck — a Harbor-style performance task

BarrowFS is an original read-only filesystem image format (4 KiB blocks, fixed
128-byte inodes, allocation bitmap, directory-entry blocks with CRC32C). This
repository is a complete, offline, reproducible **filesystem performance
optimization** task for AI model evaluation and training: a correct but slow
Rust checker (`environment/`) must be made fast without changing its
byte-identical diagnostics and report format. Everything needed to grade,
reproduce and audit the task is here: task statement, starter, deterministic
image generator, reference solution, hidden tests, three deliberately wrong
implementations, machine-readable rubric and blocking criteria, an executable
grader, recorded evidence, and provenance/licence notes.

* Solver-facing statement: `instruction.md`
* Scoring: `rubric/rubric.yaml` and zero-tolerance rules in `rubric/blocking.yaml`
* Evidence from the recorded runs: `evidence/`

## Layout

| Path | What it is |
| --- | --- |
| `instruction.md` | Task statement: format, diagnostics, behavioural contract, change scope, performance gate, scoring, commands |
| `environment/` | Crate `barrowfs` (Rust 1.85, std only): `src/format.rs` (frozen format + report encoding), `src/engine/mod.rs` (starter), `src/image_gen.rs` (fixed-seed generator), CLIs `bfsck`/`bfsgen`, public tests, `Dockerfile` pinned to `rust:1.85-bookworm` and installing `rustfmt`/`clippy` via `rustup component add` |
| `solution/reference.patch` | Reference optimization (only `src/engine/**` + an added black-box test file) |
| `tests/hidden/` | Grader-only suites: contract/corruption matrix (15 tests), deep traversal (4), determinism/skew (3) |
| `tests/mutants/` | Three wrong patches against the reference plus `manifest.json` |
| `tools/eval/` | `barrowfs-grader` executable grader and `bench/bench_main.rs` counting/benchmark harness |
| `bench/` | `seeds.json` and the generated `rounds.csv` (raw per-round timings and medians) |
| `evidence/` | Machine-readable results: `starter.json`, `reference.json`, `mutants.json`, `build.log`, `model-trial/`, `verification/` (including target-container logs) |
| `licenses/` | MIT (code), CC BY 4.0 (prose), full licence texts and source/provenance notes |
| `Makefile` | `build test fmt clippy gen-tiny eval mutants clean` |

## Requirements

* Rust 1.85 (the recorded evidence uses Rust 1.85.1 inside `rust:1.85-bookworm`)
  with rustfmt and clippy; GNU Make; git (the grader applies every patch inside a
  real `.git` work tree and checks the engine hash changed).
* No network at run time and no third-party crates: `environment/Cargo.toml`
  declares no dependencies and `Cargo.lock` contains only `barrowfs`.
* The pinned image builds the environment offline and ships both style tools:
  `docker build -t barrowfs-task:1.85 environment/`. The Dockerfile runs
  `rustup component add rustfmt clippy` because the official image's default
  profile does not include them; the build step needs network once.

## Quick start

```sh
make build
make test
make gen-tiny
./environment/target/release/bfsck fixtures/tiny.img    # exit 0 for the tiny image
make eval ARM=starter       # functional pass, performance fail (grader exit 1; make reports 2)
make eval ARM=reference     # all checks pass (exit 0); refreshes bench/rounds.csv
make eval ARM=candidate CAND=evidence/model-trial/candidate.patch
make mutants                # writes evidence/mutants.json, exit 0 when all are caught
```

On Windows prepend `%USERPROFILE%\.cargo\bin` to `PATH` and set
`RUSTUP_TOOLCHAIN=1.85.0` before invoking `make`. If disk space is tight, set
`BARROWFS_GRADER_TARGET` to a directory on another drive; all Cargo target
directories and generated benchmark images then live there.

### Target-container run

```sh
docker build -t barrowfs-task:1.85 environment/
# put the repository in a Docker volume (not on a Windows bind mount): binder
# mounts make the starter's millions of small pread calls artificially slow.
docker run --rm --network none --cpus=4 --memory=4g -v <repo-volume>:/work -w /work \
  barrowfs-task:1.85 sh -c "make eval ARM=reference"
```

## How the grader works

`barrowfs-grader run --arm starter|reference|candidate [--cand patch]` copies
`environment/` into `target/grader/arms/<arm>`, initializes a git repository,
commits the starter, applies the arm patch with `git apply` and verifies that
the engine files changed (CRC before/after). It then runs, in the arm tree:

1. `cargo fmt --check` and `cargo clippy --release --all-targets -- -D warnings`;
2. the arm's own tests (public plus candidate tests under `tests/`);
3. mutation scoring: the candidate's test files are run against each of the
   three reference mutants (the reference's own added test is removed first, so
   it cannot score for a candidate);
4. the hidden suites (`hidden_contract`, `hidden_deep`, `hidden_determinism`)
   copied in only after the arm's own tests;
5. the benchmark: for each image, one warmup round, then five measured rounds
   alternating baseline (pristine starter) and arm, order flipped each round;
   medians are compared (mixed ≤ 0.30×, skewed ≤ 0.40×, read calls ≤ 4096,
   peak RSS ≤ 1 GiB, zero diagnostics).

The score is code quality 20 (hidden functional 12, no `unsafe` 4, no
panic/`unwrap`/`expect` paths 4), test quality 20 (own tests pass 10, mutants
killed 10), change scope 5 (also a blocking criterion), style 10, performance
45 (mixed 20, skewed 15, read calls 5, RSS 5). Pass requires ≥ 90 and no
blocking violation.

Two calibrations are recorded here. The proposal listed the scope weight as 15,
which sums to 110 with the other categories; the executable rubric normalizes
scope to 5 so the rubric totals exactly 100 and scope violations remain
blocking. The original performance gate (mixed 0.20×, skewed 0.25×) was set
from a 24-core Windows host where the starter paid for 7,050,003 small reads;
inside the official 4-core Linux container the starter's pread calls are cheap
(mixed median ≈ 2–7 s, skewed ≈ 0.4–0.9 s), so the reference measured 0.149× /
0.232× with a worst single round of 0.233× / 0.334× — too little headroom for a
shared host. The gate is therefore calibrated to **0.30× / 0.40×** in
`rubric/rubric.yaml`, `instruction.md`, `bench/seeds.json` and the grader; the
reference keeps ≈ 2× headroom on the medians and every observed single round is
inside the gate.

## Recorded results (target container)

Recorded from a fresh clone copied into a Docker volume and run with
`--network none --cpus=4 --memory=4g` on `barrowfs-task:1.85`
(Rust 1.85.1, rustfmt 1.8.0-stable, clippy 0.1.85):

| Arm | Functional (hidden 22) | Own tests | Mutants killed | fmt/clippy | Mixed median | Skewed median | Read calls (mixed / skewed) | Peak RSS (mixed) | Score | Pass |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| starter | 22/22 pass | 4/4 | 1/3 | pass | 100% (2.80 s) | 100% (0.565 s) | 7,050,003 / 1,318,945 | 267 MB | 53 | no (exit 1) |
| reference | 22/22 pass | 11/11 | 3/3 | pass | 0.149× (1.05 s vs 7.03 s) | 0.232× (0.156 s vs 0.672 s) | 43 / 11 | 182 MB | 100 | yes (exit 0) |
| model-trial candidate | 22/22 pass | 15/15 | 3/3 | pass | 0.105× (0.22 s vs 2.05 s) | 0.162× (0.066 s vs 0.409 s) | 43 / 11 | 141 MB | 100 | yes (exit 0) |

Numbers come from `evidence/starter.json`, `evidence/reference.json`,
`evidence/model-trial/score.json` and `bench/rounds.csv` (written by
the grader; the shared host was loaded during some rounds). The reference
patch changes only `src/engine/mod.rs` and adds `tests/engine_contract.rs`:
8 MiB sequential reads, four-thread slicing-by-16 CRC32C/parsing, a compact
fast hasher for per-directory name deduplication, inlined directory-entry
parsing without per-block allocations, a dense block-owner table, an arena
adjacency structure and iterative breadth-first traversal.

The three wrong implementations are built by applying a mutant patch on top of
the reference inside a real git clone; in each case the engine CRC changed and
hidden tests failed (`evidence/mutants.json`, `all_caught=true`):

* `m1_cross_dir_dup` — duplicate-name state is not reset between directories,
  so equal names in different directories are misreported;
* `m2_first_owner` — the block-owner table keeps only the first owner and misses
  `BLOCK_DUP_OWNER`;
* `m3_depth_truncate` — traversal stops expanding directories beyond depth 64,
  missing deep cycles and unreachable inodes.

## Model trial

See `evidence/model-trial/README.md` for the isolated trial protocol, model
identity, input digest, raw answer, candidate patch, rubric score and rerun
log. The candidate patch is scored with the same grader in the target container
and the same gate.

## Provenance and licences

All code, format, images, tests, rubric and prose are original synthetic work
by IronForge (2026), released under MIT for code and CC BY 4.0 for
documentation, rubric and evidence; both licences allow AI training,
evaluation, rewriting and redistribution with attribution. No real disk images,
user data, credentials, personal data or third-party content are included.
Details: `licenses/SOURCES.md`, `licenses/MIT.txt`, `licenses/CC-BY-4.0.txt`.
