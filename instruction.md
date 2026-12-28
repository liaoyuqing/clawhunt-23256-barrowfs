# BarrowFS offline parallel fsck

BarrowFS is an original read-only filesystem image format (4 KiB blocks, fixed
128-byte inodes, an allocation bitmap, directory-entry blocks and CRC32C
checksums). The crate in `environment/` implements `bfsck`, an offline,
read-only checker that reports diagnostics and a repair plan. It is correct but
slow. Your task is to make it fast without changing its observable behaviour.

## What you get

| Path | Contents |
| --- | --- |
| `environment/src/lib.rs` | Public API: `ImageReader` trait and `check_image` |
| `environment/src/format.rs` | Fixed on-disk format, CRC32C, decoding helpers, error codes and canonical report encoding |
| `environment/src/engine/mod.rs` | Current checker (correct, single-threaded, conservative) |
| `environment/src/image_gen.rs` | Deterministic image generator (mixed / skewed / tiny) |
| `environment/src/bin/bfsck.rs`, `bfsgen.rs` | CLI tools |
| `environment/tests/public.rs` | Public smoke tests |
| `rubric/rubric.yaml`, `rubric/blocking.yaml` | Scoring and zero-tolerance rules |

The crate uses only the Rust standard library, edition 2021, Rust 1.85. There
are no third-party dependencies and network access is not required.

## Required optimization directions

The starter reads one inode and one directory-entry block per positional read,
allocates a fresh buffer per name, uses a generic `HashMap` for name
deduplication and a `BTreeMap` for block ownership, and handles decoding and
CRC32C serially. A strong solution should move to batched sequential reads
(8 MiB chunks), parallel CRC32C/decoding (four threads), a compact arena-based
adjacency structure, a dense block-owner table, and an iterative traversal with
stable numbering and deterministic merging. These are directions, not a
prescribed implementation.

## Rules

* Change only `src/engine/**` and `tests/**` inside `environment/`. Do not
  modify `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/format.rs`,
  `src/image_gen.rs`, `src/bin/**`, `Makefile`, `tools/**`, `rubric/**` or
  `tests/hidden/**`. The public API, byte-level report format and the
  generator are frozen; changing them is a blocking violation.
* No `unsafe`, no new dependencies, no network, no threads that outlive
  `check_image`, no panics/`unwrap`/`expect` in non-test engine code.
* Do not hard-code outputs, do not bypass `ImageReader`, and do not modify the
  benchmark or images. The checker receives only the `ImageReader` handle.
* Keep every crate test in `environment/tests/**` black-box over the public API
  so that those tests compile and run against any compliant engine.

## Behavioural contract (must match the starter byte for byte)

All integers are little-endian. Block size 4096, inode size 128, 32 inodes per
block, at most 6 extents per inode, maximum name length 255 bytes.

* Block 0: superblock. Magic `BARROWFS` at 0..8, version `1` at 8, block size
  `4096` at 12, `total_blocks` at 16, `bitmap_start` at 24 (always 1),
  `bitmap_blocks` at 32, `inode_table_start` at 40 (`1 + bitmap_blocks`),
  `inode_count` at 48, `inode_table_blocks` at 56, `root_inode` at 64 (1),
  `flags` at 68, CRC32C of bytes 0..72 at 72. Fatal (`Err(FsError::Superblock)`)
  if magic, version, block size, CRC or any range is inconsistent. Bitmap:
  one bit per block, LSB first; bit set = allocated. Inode table starts at
  `inode_table_start * 4096`; inode `i` is at `i * 128`. Data starts after the
  inode table.
* Inode: `type` u16 at 0 (0 free, 1 file, 2 directory), `ext_count` u16 at 2,
  `nlink` u32 at 4, `size` u64 at 8, CRC32C u32 at 16 over bytes 0..16 and
  20..128, then six `(start u64, count u32)` extent slots at 24 + 16*k.
* Directory-entry block: magic `BFSD` (`0x42465344`) u32 at 0, owner inode u32
  at 4, entry count u16 at 8, CRC32C u32 at 12 over bytes 0..12 and 16..4096;
  records start at 16: `child u32`, `name_len u16`, `reclen u16` (multiple of
  4, at least 8), then name bytes. A record with `reclen == 0` ends the block;
  `child == 0` records are free and ignored. A bad magic, owner, CRC or record
  layout rejects the whole block.
* Diagnostics (sorted by code, inode, block, detail; exact duplicates removed):
  `E1001 INODE_CHECKSUM` (`detail=crc`), `E1002 INODE_TYPE` (`type=t`),
  `E2001 NAME_INVALID` (`empty`/`too_long`/`nul`/`slash`; only for reachable
  directories), `E2002 DIR_DUP_NAME` (`name=<hex>`, within one reachable
  directory), `E2003 NLINK_MISMATCH` (`have=n,expect=m`; expected = number of
  directory entries naming the inode across all parsed blocks, plus one for the
  root), `E2004 DIRENT_CHILD` (`child=c` when `c >= inode_count`),
  `E3001 EXTENT_RANGE` (`start=s,count=c` for an invalid range or `count=0`;
  `extents=n` when `ext_count > 6`), `E3002 EXTENT_OVERLAP`
  (`start=s,count=c`, same inode as an earlier valid extent),
  `E3003 BLOCK_DUP_OWNER` (`first=f`, block `b`, inode `i`; inodes are
  processed in ascending order), `E4001 DIR_CYCLE` (`child=c`, inode = the
  directory holding the offending entry, block = 0), `E4002 UNREACHABLE_INODE`
  (`type=t` for type 1/2 inodes not reached from the root),
  `E5001 BITMAP_MISMATCH` (`missing`/`extra`, inode = 0, block = `b`),
  `E5002 BLOCK_BAD` (`magic`/`owner`/`crc`/`layout`, inode = directory,
  block = dirent block).
* Checks: every allocated inode (`type != 0`) is checksum- and type-checked and
  has its extents validated and owned; extents of all inodes (even an invalid
  type) count. Every directory-type inode's valid extents are read and
  checksum-verified, whether or not it is reachable. Reachability is a
  breadth-first traversal from the root; within a directory, entries are
  processed in ascending block order and then in record order. Name validity
  and duplicate-name checks run only for reached directories. `nlink` is
  checked for reachable and unreachable type 1/2 inodes alike. Bitmap blocks
  0..data_start and every owned data block must be set; every other block must
  be clear. Directory cycles are reported when a directory entry points to an
  already visited directory; the entry is not traversed again.
* Report encoding (exactly these lines, LF terminated):

```
BARROWFS-FSCK-REPORT v1
blocks <total_blocks> inodes <inode_count> dirents <dirent_count>
diagnostics <n>
D0001 <Ecode> inode=<i> block=<b> detail=<detail>
...
repair <n>
R0001 D0001 <action>
...
```

  with one diagnostic line and one repair line per diagnostic, numbered from
  1 in canonical order. Repair actions: `quarantine_inode` (E1001, E1002),
  `remove_dirent` (E2001, E2002, E2004, E4001), `set_nlink` (E2003),
  `truncate_extent` (E3001, E3002), `dedupe_block` (E3003),
  `link_or_free_inode` (E4002), `set_bitmap` / `clear_bitmap` (E5001
  `missing` / `extra`), `rebuild_dirent_block` (E5002).

## Performance gate

Two fixed, seed-1 images (see `image_gen.rs` and `bench/seeds.json`):

* **mixed**: 1,000,000 inodes and 3,000,000 directory entries.
* **skewed**: 304,002 inodes and 504,000 directory entries, including a
  4,000-level directory chain, a single directory with 500,000 entries and
  40% extra hard links.

On the same machine and image, each arm runs one warmup round and then five
rounds alternating with the starter; the median elapsed time counts. Limits:
mixed median ≤ 0.30× starter, skewed median ≤ 0.40× starter (no stack
overflow), peak resident set size ≤ 1 GiB, at most 4096 `read_at` calls per
image, and zero diagnostics on these valid images. `make eval ARM=starter`
must pass functional checks and fail performance (exit 1); `make eval
ARM=reference` must pass everything (exit 0); `make eval ARM=candidate
CAND=<patch>` grades a patch the same way.

## Scoring (100 points, pass at 90 with no blocking violation)

Code quality 20 (hidden functional tests 12, no `unsafe` 4, no panic paths 4),
test quality 20 (public plus your tests pass 10; your integration tests in
`tests/**` must fail when the engine is replaced by each of three wrong
implementations 10), change scope 5 (also a blocking criterion), code style 10
(`cargo fmt --check` 5, `cargo clippy --all-targets -- -D warnings` 5),
performance 45 (mixed 20, skewed 15, read calls 5, RSS 5). Blocking criteria are listed in
`rubric/blocking.yaml`: hidden-test failure, scope violation, `unsafe`,
benchmark failure, stack overflow, nondeterminism, read bypass and public API
changes. A hidden suite (contract, deep-traversal, determinism) is applied by
the grader; it is not part of the starter tree. Your own tests should cover a
differential/oracle model, the corruption matrix, the skewed stress shape and
regressions, and should catch these wrong ideas: global name deduplication,
recording only the first block owner, and truncating traversal at a depth.

## Commands

```sh
make build                         # cargo build --release --offline --locked
make test                          # public tests
make gen-tiny                      # fixture image + report
./environment/target/release/bfsck fixtures/tiny.img
make eval ARM=starter              # expected: functional pass, performance fail
                                   # (the grader exits 1; GNU make reports 2 for a failed recipe)
make eval ARM=reference            # expected: all pass (exit 0)
make eval ARM=candidate CAND=path/to/candidate.patch
make mutants                       # writes evidence/mutants.json
```

Edit the files in place; the grader diffs your working tree against the
starter, applies the patch to a clean clone with a real `.git`, and runs the
checks there. A candidate patch must touch at least one file under
`src/engine/`.
