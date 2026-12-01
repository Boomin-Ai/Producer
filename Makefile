.PHONY: setup dev check check-macos-engine
.DEFAULT_GOAL := setup

desktop_manifest := crates/production-runtime/desktop/Cargo.toml

setup:
	bash scripts/prepare-macos-engine.sh --arm64

dev:
	cargo run --locked --manifest-path $(desktop_manifest)

check:
	cargo test --locked --manifest-path $(desktop_manifest)

check-macos-engine:
	bash scripts/check-macos-engine.sh "$$(bash scripts/prepare-macos-engine.sh --arm64 --print-path)" arm64
