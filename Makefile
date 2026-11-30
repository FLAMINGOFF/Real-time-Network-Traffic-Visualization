SHELL := /bin/sh
CONFIGURATION ?= Debug
CBINDGEN_VERSION := 0.29.2
HEADER_UNDER_TEST ?= crates/ng-ffi/include/NetGlobeCore.h
XCODE = xcodebuild -project apps/macos/NetGlobe.xcodeproj -scheme NetGlobe \
	-configuration "$(CONFIGURATION)" -derivedDataPath build/DerivedData \
	-destination "platform=macOS,arch=$$(uname -m)"

.PHONY: rust bootstrap bootstrap-app bootstrap-bindings bootstrap-metal xcframework project helper app run test rust-test swift-test \
	lint check-header fuzz-smoke e2e-capture bench swift-bench dev-helper assets dbip release

rust:
	cargo build --workspace --locked

bootstrap-bindings:
	@if [ "$$(cbindgen --version 2>/dev/null)" != "cbindgen $(CBINDGEN_VERSION)" ]; then \
		cargo install cbindgen --locked --version $(CBINDGEN_VERSION); \
	fi

bootstrap-metal:
	@xcrun --sdk macosx metal -v >/dev/null 2>&1 || xcodebuild -downloadComponent MetalToolchain

bootstrap-app: bootstrap-bindings bootstrap-metal
	@command -v xcodegen >/dev/null || brew install xcodegen

bootstrap: bootstrap-app
	rustup target add aarch64-apple-darwin x86_64-apple-darwin
	@set -e; for tool in cargo-deny cargo-fuzz cargo-about cargo-llvm-cov; do \
		command -v "$$tool" >/dev/null || brew install "$$tool"; \
	done

xcframework: bootstrap-bindings
	CONFIGURATION="$(CONFIGURATION)" bash scripts/build-xcframework.sh

project: bootstrap-app xcframework
	xcodegen generate --spec apps/macos/project.yml

app: project
	$(XCODE) build

run: app
	open "build/DerivedData/Build/Products/$(CONFIGURATION)/NetGlobe.app"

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

e2e-capture:
	bash scripts/e2e-capture.sh

FUZZ_SECONDS ?= 60
fuzz-smoke:
	FUZZ_SECONDS=$(FUZZ_SECONDS) bash scripts/fuzz-smoke.sh

bench:
	cargo bench --workspace --locked

swift-bench: project
	@set -eu; mkdir -p build; touch build/measure-native-views; \
		trap 'rm -f build/measure-native-views' EXIT; \
		$(XCODE) test -only-testing:NetGlobeTests/PerfTests

helper:
	CONFIGURATION="$(CONFIGURATION)" bash scripts/build-helper.sh

dev-helper: helper
	sudo build/helper/Debug/netglobe-helper run --dev

dbip:
	bash scripts/fetch-dbip.sh

assets:
	sh tools/assetgen/build.sh

release:
	VERSION="$(VERSION)" bash scripts/release.sh
