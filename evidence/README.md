# Evidence index

All machine-readable results in this directory were written by the grader
(`tools/eval`) and the generator; none of the numbers were typed by hand.

| File | Produced by | Meaning |
| --- | --- | --- |
| `starter.json` | `make eval ARM=starter` (exit 1) | Functional checks pass, performance fails: the expected baseline outcome |
| `reference.json` | `make eval ARM=reference` (exit 0) | Full score and pass for `solution/reference.patch` |
| `bench/rounds.csv` | written by the reference evaluation | Per-round raw timings for both arms on both benchmark images, plus median rows |
| `mutants.json` | `make mutants` (exit 0) | Each wrong patch applied to the reference in a real git clone; hidden-test failures and engine hash change (`all_caught=true`) |
| `build.log` | clean anonymous clone (see `verification/` logs) | Build, test, fmt and clippy transcript for the published tree |
| `model-trial/` | independent model trial | Statement, prompt, model identity, raw answer, candidate patch, grader score and rerun log |
| `verification/` | clean-clone reruns | Logs for starter, reference, mutants and candidate runs executed from a fresh anonymous clone |

## Environment used for the recorded runs

* Rust 1.85.0 (rustc 1.85.0, cargo 1.85.0, rustfmt and clippy components), standard library only.
* Windows host: 13th Gen Intel Core i9-13900HX, 24 cores / 32 logical processors, 32 GiB RAM.
* The task package also ships `environment/Dockerfile` pinned to `rust:1.85-bookworm` for offline Linux use; the benchmark numbers above are from the native Windows run of the same Rust version.
* Load on the shared host varied between rounds; the grader runs baseline and arm back-to-back in alternating order and takes medians.

## Reproduce

```sh
make build && make test
make eval ARM=starter      # exit 1
make eval ARM=reference    # exit 0
make mutants               # exit 0
make eval ARM=candidate CAND=evidence/model-trial/candidate.patch
```
