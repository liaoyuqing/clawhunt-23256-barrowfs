# BarrowFS task package. Run every target from the repository root.
CARGO ?= cargo
ARM ?= reference
CAND ?=
ROOT := $(CURDIR)

.PHONY: build test fmt clippy gen-tiny eval mutants clean

build:
	$(CARGO) build --release --offline --locked --manifest-path environment/Cargo.toml

test:
	$(CARGO) test --release --offline --locked --manifest-path environment/Cargo.toml

fmt:
	$(CARGO) fmt --check --manifest-path environment/Cargo.toml

clippy:
	$(CARGO) clippy --release --offline --locked --manifest-path environment/Cargo.toml --all-targets -- -D warnings

gen-tiny:
	$(CARGO) run --release --offline --locked --manifest-path environment/Cargo.toml --bin bfsgen -- tiny 7 fixtures/tiny.img

eval:
	$(CARGO) run --release --offline --locked --manifest-path tools/eval/Cargo.toml -- run --arm $(ARM) --cand "$(CAND)" --root "$(ROOT)"

mutants:
	$(CARGO) run --release --offline --locked --manifest-path tools/eval/Cargo.toml -- mutants --root "$(ROOT)"

clean:
	$(CARGO) clean --manifest-path environment/Cargo.toml
	$(CARGO) clean --manifest-path tools/eval/Cargo.toml
