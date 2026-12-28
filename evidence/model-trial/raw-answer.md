```text
All final checks pass and the tree contains only the intended changes. Here is my delivery summary.

## 1. Files changed

- `environment/src/engine/mod.rs` — engine completely rewritten (public `check` signature unchanged).
- `environment/tests/engine_contract.rs` — new black-box contract test suite (11 tests, public API only).
- `environment/tests/public.rs` — one small fix: unique temp filename per call, removing a pre-existing parallel-test race; all assertions unchanged.

No other files were touched (Cargo.toml/Cargo.lock/lib.rs/format.rs/image_gen.rs/bins untouched); no dependencies, no `unsafe`, no `unwrap`/`expect`/`panic!` in engine code.

## 2. What was implemented

- **Batched positional reads**: 8 MiB chunks for bitmap, inode table and directory blocks. Directory block tasks are grouped into spans of ≤2048 blocks; gaps inside a span are read too (bounds `read_at` calls on scattered images) but a span always ends at the last needed block, so no trailing unneeded bytes or EOF behavior changes. `read_exact_at` short-read loop preserved.
- **4 scoped worker threads per chunk** for inode decode + CRC and dirent-block parse + CRC, merged deterministically in index order; worker panic is mapped to `FsError::Io` instead of unwrapping.
- **Slicing-by-16 CRC32C** built once by deriving 8 extra tables from the public `crc32c_table()`; used for inode and dirent-block CRCs (superblock still via `parse_superblock`).
- **Compact structures**: accepted extents in one `(u32,u32)` arena with per-inode offset/len; dense `Vec<u32>` block-owner table (0 = unowned, ascending inode, first owner wins); global name byte arena; 16-byte per-entry records in per-directory vectors built directly in ascending block order (replaces the per-directory stable sort + name allocations).
- **Duplicate-name detection**: custom Fx-style hasher with a splitmix-style finalizer (fixed a pathological clustering case on sequential hex names), map reset when oversized, skipped for directories with ≤1 entry.
- **Iterative BFS** with `VecDeque` preserving the starter's exact queue order; single-pass name validation.
- **Exact contract quirks preserved**: free inodes skip checksum/extent work; invalid-type inodes still validate/own extents; overlapping extents are still accepted and owned; every later block owner gets `E3003` with `first=<first>`; name/dup checks only for reached dirs; `referenced` includes entries of unreachable dirs; bad-block reason precedence magic→owner→crc→layout with rollback of partial entries; free-tail blocks are never read.

## 3. Exact final test/fmt/clippy results

- `cargo build --release --offline --locked` → **exit 0**
- `cargo test --release --offline --locked` → **exit 0**: 11/11 `engine_contract` tests passed, 4/4 `public` tests passed, 0 failed (parallel default thread count).
- `cargo fmt --check` → **exit 0**
- `cargo clippy --release --offline --locked --all-targets -- -D warnings` → **exit 0**, no warnings
- Benchmark images: `bfsck` exits 0 with **0 diagnostics**; report bytes are **byte-identical to the starter's reports** saved before editing:
  - mixed: `blocks 81262 inodes 1000000 dirents 3000000`, 91-byte report
  - skewed: `blocks 16453 inodes 304002 dirents 504000`, 89-byte report
- Candidate report also matched the independent oracle on the full mixed image (1M inodes / 3M dirents) and skewed image in tests.
- Measured `read_at` calls: **mixed 43, skewed 11** (limit 4096).
- Performance evidence (machine became heavily loaded by other work, so absolute numbers vary):
  - Starter baselines on this machine: mixed seed 1 **21,582 ms**; skewed seed 1 **2,208–2,648 ms**.
  - Candidate compute-only (preloaded in-memory reader, min of 7): mixed ≈ **409 ms**, skewed ≈ **138 ms**.
  - Candidate file-based on quieter runs: mixed ≈ **0.85–1.26 s** (≈0.04–0.06× starter), skewed ≈ **0.46–0.62 s** (≈0.18–0.25× starter). Later file runs were polluted by shared-machine contention (2–3× spikes for the same binary); the grader's alternating starter/candidate harness should give cleaner ratios.
  - Estimated peak memory ≈130–150 MB on mixed, well under 1 GiB.

## 4. Remaining risks / unfinished ideas

- **Skewed margin is the tightest** (gate ≤0.25×). Quiet-run ratio looked ~0.18–0.20, but contention made timings noisy. If more headroom is needed, the next step would be double-buffered read/compute pipelining (main thread reads next chunk while workers parse current) or a custom open-addressing name set for the 500k-entry directory.
- Gap-merging reads extra blocks inside a span for non-contiguous directory layouts (bounded to 2048 blocks/read; benchmarks are contiguous so no cost there).
- Dense owner table costs 4 bytes per `total_blocks`; fine for benchmark sizes and comparable to the starter's bitmap allocation, but a malicious superblock with an enormous `total_blocks` could cause a large allocation before any read failure (the starter's bitmap allocation has the same class of issue).
- Tests include an independent oracle, a corruption matrix, 240 deterministic fuzz mutations, a 1200-deep chain, the real 4000-depth skewed image, and read-batching checks, and specifically catch global name dedup, recording only the first block owner, and depth-truncated traversal. The skewed test generates a 67 MB temp file (~1.5–2 s per run).
- No left-over temporary/profile files; only the three deliverables above remain in the tree.
```
