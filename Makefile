SHELL := /bin/sh
CONFIGURATION ?= Debug
CBINDGEN_VERSION := 0.29.2
HEADER_UNDER_TEST ?= crates/ng-ffi/include/NetGlobeCore.h
XCODE = xcodebuild -project apps/macos/NetGlobe.xcodeproj -scheme NetGlobe \
	-configuration "$(CONFIGURATION)" -derivedDataPath build/DerivedData \
	-destination "platform=macOS,arch=$$(uname -m)"

.PHONY: rust bootstrap bootstrap-bindings xcframework project helper app test rust-test swift-test \
	lint check-header fuzz-smoke e2e-capture bench dev-helper assets dbip release

rust:
	cargo build --workspace --locked

bootstrap-bindings:
	@if [ "$$(cbindgen --version 2>/dev/null)" != "cbindgen $(CBINDGEN_VERSION)" ]; then \
		cargo install cbindgen --locked --version $(CBINDGEN_VERSION); \
	fi

bootstrap: bootstrap-bindings
	rustup target add aarch64-apple-darwin x86_64-apple-darwin
	@set -e; for tool in xcodegen cargo-deny cargo-fuzz cargo-about cargo-llvm-cov; do \
		command -v "$$tool" >/dev/null || brew install "$$tool"; \
	done

xcframework:
	CONFIGURATION="$(CONFIGURATION)" bash scripts/build-xcframework.sh

project: xcframework
	xcodegen generate --spec apps/macos/project.yml

app: project
	$(XCODE) build

test: rust-test swift-test

rust-test:
	cargo test --workspace --locked

swift-test: project
	$(XCODE) test $(TEST_SELECTION)

check-header:
	@set -eu; header=$$(mktemp); trap 'rm -f "$$header"' EXIT; \
	cbindgen --config crates/ng-ffi/cbindgen.toml --crate ng-ffi --output "$$header"; \
	diff -u "$(HEADER_UNDER_TEST)" "$$header"

lint: check-header
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --locked -- -D warnings
	cargo deny --locked check
	xcrun swift-format lint --strict -r apps/macos/NetGlobe apps/macos/NetGlobeTests apps/macos/NetGlobeUITests
	sh scripts/check-network-calls.sh

e2e-capture fuzz-smoke:
	@echo "not implemented until M1"

bench:
	@echo "not implemented until M2"

dev-helper helper:
	@echo "not implemented until M3"

dbip assets:
	@echo "not implemented until M4"

release:
	@echo "not implemented until M7"
