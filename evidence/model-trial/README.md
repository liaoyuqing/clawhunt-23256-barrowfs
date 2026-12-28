# Model trial

An independent, fresh-context strong-model attempt was run on the task before
any reference or hidden test was shown to it.

- **Model**: DeepSeek V4.1 Flash (`opencode2738215720/deepseek-v4.1-flash`),
  a fresh-context subagent with no prior conversation, reference solution or
  hidden-test knowledge.
- **Context**: an isolated workspace containing only `instruction.md` and the
  starter crate `environment/` (plus `TRIAL.md`). The reference patch, hidden
  tests, grader, mutants and evidence were not present there.
- **Budget**: 120 minutes wall-clock; the attempt took about 51 minutes.
- **Isolation honesty**: the runtime was not physically air-gapped; the agent
  was instructed not to use the network and no network use was observed. This
  is recorded in `model.json` rather than claimed as a hard sandbox.

## Files

| File | Contents |
| --- | --- |
| `prompt.md` | Trial instructions and the workspace note |
| `model.json` | Model identity, context, input files, input digest, timestamps |
| `raw-answer.md` | Verbatim final answer from the model |
| `candidate.patch` | Final patch extracted from the trial workspace (`src/engine/mod.rs`, `tests/engine_contract.rs`) |
| `score.json` | Target-container grader output for the candidate patch (same gate as every arm) |
| `rerun.log` | Grader lines from the container run |

The trial workspace also received a small unique-temp-filename fix in
`tests/public.rs`; the same fix already ships in the published starter, so it
is omitted from `candidate.patch` (the patch applies cleanly to the starter).

## Result (target container)

The candidate patch scored **100 / 100 and passed** the same gate inside
`barrowfs-task:1.85` (`--network none --cpus=4 --memory=4g`): own tests 15/15
(4 public + 11 added), hidden suites 22/22, all three mutants killed by its own
tests, fmt and clippy clean, mixed median 0.105× starter (215 ms vs 2,050 ms),
skewed median 0.162× (66 ms vs 409 ms), 43 / 11 read calls, peak RSS 141 MB /
67 MB, zero diagnostics on both benchmark images. The model rewrote the engine
with 8 MiB batched reads, four scoped workers per chunk, slicing-by-16 CRC32C,
compact arena storage, a dense owner table and iterative BFS, and added an
independent-oracle contract suite. It was not told the reference implementation
or the hidden test contents.

The trial also reports its own view of remaining risks (skewed margin under a
loaded host, gap-filled spans for non-contiguous directory layouts, dense owner
table allocation bounded by the superblock) in `raw-answer.md`.
