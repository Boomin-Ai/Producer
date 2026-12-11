.PHONY: setup dev check check-macos-engine
.DEFAULT_GOAL := setup

desktop_manifest := crates/production-runtime/desktop/Cargo.toml

setup:
	bash scripts/prepare-macos-engine.sh --arm64

dev:
	@if [ "$$(uname -s)" = Darwin ] && [ -x "$${PRODUCER_DEV_HOME:-$$HOME/Documents/Codex/Producer Dev}/Producer Dev.app/Contents/MacOS/producer" ]; then \
		bash scripts/open-dev-macos.sh; \
	else \
		$(MAKE) dev-source; \
	fi

.PHONY: dev-source dev-compat
dev-compat:
	bash scripts/open-dev-macos.sh compatibility

dev-source:
	cargo run --locked --manifest-path $(desktop_manifest)

check:
	cargo test --locked --manifest-path $(desktop_manifest)

check-macos-engine:
	bash scripts/check-macos-engine.sh "$$(bash scripts/prepare-macos-engine.sh --arm64 --print-path)" arm64
