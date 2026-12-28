# Sources, provenance and licensing

This task package is an original, synthetic work. Nothing in the JSON-heavy
fixtures, images or evidence comes from a production filesystem, a user
directory, a real customer or a third-party dataset.

## Original materials (author: IronForge, 2026)

| Material | Where | License |
| --- | --- | --- |
| Rust crate: format, starter engine, image generator, CLIs, public tests | environment/ | MIT (licenses/MIT.txt) |
| Reference solution and black-box tests | solution/reference.patch | MIT |
| Hidden test suites and wrong-implementation patches | tests/hidden/, tests/mutants/ | MIT |
| Grader, benchmark harness | tools/eval/ | MIT |
| Task statement, README, rubric, blocking criteria, evidence prose | instruction.md, README.md, rubric/, evidence/ | CC BY 4.0 (licenses/CC-BY-4.0.txt) |

The BarrowFS name, format, fixed-seed images, corruption fixtures, starter,
reference patch, tests, rubric and the three wrong patches were invented for
this task. The images are generated deterministically by image_gen.rs from
integer counts and a seed; no real disk image, person, address, credential or
production datum was copied, sampled or redacted.

## Third-party tooling (not vendored)

| Component | Version | License | Use |
| --- | --- | --- | --- |
| Rust toolchain (rustc, cargo, rustfmt, clippy) | 1.85.0 | MIT OR Apache-2.0 | Builds and lints the crate; not redistributed |
| rust:1.85-bookworm container image | tag 1.85 | Debian package licenses; Rust components MIT/Apache-2.0 | Pinned build/run environment named in instruction.md; not bundled in this repository |
| GNU Make | host tool | GPL-3.0-or-later | Convenience targets; not bundled |

The crate declares no third-party Rust dependencies: Cargo.toml has an empty
[dependencies] section and Cargo.lock lists only the barrowfs package itself.

## Permissions granted

All original code is released under MIT; all original prose, task statement,
rubric and evidence are released under CC BY 4.0. Both licenses permit use,
reproduction, modification, redistribution and commercial use, including for
AI model training, evaluation and rewriting. Attribution: IronForge, BarrowFS
fsck task package, 2026. No paid assets, stock media, trademarks, personal data
or third-party content outside the tooling listed above is included.
