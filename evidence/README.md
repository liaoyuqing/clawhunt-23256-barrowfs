# Evidence index

All machine-readable results in this directory were written by the grader
(`tools/eval`) and the generator; none of the numbers were typed by hand. The
current `starter.json`, `reference.json`, `mutants.json`, `model-trial/score.json`
and `bench/rounds.csv` were produced inside the task image (`barrowfs-task:1.85`,
Rust 1.85.1) with `--network none --cpus=4 --memory=4g` from a repository copy in
a Docker volume.

| File | Produced by | Meaning |
| --- | --- | --- |
| `starter.json` | `make eval ARM=starter` (grader exit 1) | Functional checks pass, performance fails: the expected baseline outcome (score 53) |
| `reference.json` | `make eval ARM=reference` (exit 0) | Full score 100 and pass for `solution/reference.patch` in the target container |
| `bench/rounds.csv` | written by the reference evaluation | Per-round raw timings for both arms on both benchmark images, plus median rows |
| `mutants.json` | `make mutants` (exit 0) | Each wrong patch applied to the reference in a real git clone; hidden-test failures and engine CRC change (`all_caught=true`) |
| `build.log` | starter tree, Rust 1.85.0 host | Build, test, fmt and clippy transcript for the starter |
| `model-trial/` | independent model trial | Statement, prompt, model identity, raw answer, candidate patch, container grader score and rerun log |
| `verification/` | clean-clone and target-container reruns | Logs for starter, reference, mutants and candidate runs; `container-image.txt` records the image build and run commands |

## Environment used for the recorded runs

* Target image: `docker build -t barrowfs-task:1.85 environment/` from
  `rust:1.85-bookworm` (rustc/cargo 1.85.1) with `rustup component add rustfmt
  clippy` in the Dockerfile; rustfmt 1.8.0-stable, clippy 0.1.85, git 2.39.5,
  GNU Make 4.3.
* Container run: `docker run --rm --network none --cpus=4 --memory=4g -v
  <repo-volume>:/work -w /work barrowfs-task:1.85 sh -c "<command>"`.
* The repository was copied into a Docker volume (container ext4). A Windows
  bind mount was tried first and rejected for measurements: the starter's
  millions of small pread calls become artificially slow through the mount.
* Shared-host load varied between rounds; the grader runs baseline and arm
  back-to-back in alternating order and takes medians. The performance gate was
  calibrated to 0.30× (mixed) / 0.40× (skewed) on this target; see README.md.

## Reproduce (inside the task image, repo in /work)

```sh
make test
make eval ARM=starter      # grader exit 1, make reports 2
make eval ARM=reference    # exit 0, refreshes bench/rounds.csv
make mutants               # exit 0
make eval ARM=candidate CAND=evidence/model-trial/candidate.patch
```
