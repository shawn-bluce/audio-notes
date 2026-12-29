# AudioNotes — macOS menu bar recorder + transcription + AI notes
#
#   make bundle    build dist/AudioNotes.app (release, signed)
#   make install   copy it to /Applications
#   make help      list all targets

# Every recipe runs with the Rust toolchain pinned in mise.toml.
SHELL         := /bin/bash
CARGO         ?= . scripts/rust-env.sh && cargo
SWIFT_FORMAT  := xcrun swift-format
SIGN_IDENTITY ?= AudioNotes Dev
VERSION       := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
RELEASE       := target/swift/release/audio-notes
MCP           := target/release/audionotes-mcp
APP           := dist/AudioNotes.app
INSTALL_DIR   ?= /Applications

.DEFAULT_GOAL := help
.PHONY: help build bundle install uninstall run dev test lint fmt check cert clean

help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "}; {printf "  \033[36m%-10s\033[0m %s\n", $$1, $$2}'

build: ## Build the release binary (Rust library, Swift bindings, SwiftUI app, MCP server)
	scripts/build-app.sh release

bundle: build ## Build and sign dist/AudioNotes.app (SIGN_IDENTITY="AudioNotes Dev")
	scripts/bundle.sh $(RELEASE) $(MCP) $(VERSION) "$(SIGN_IDENTITY)"

install: bundle ## Install AudioNotes.app into /Applications
	@pkill -x audio-notes 2>/dev/null; sleep 1; true
	rm -rf "$(INSTALL_DIR)/AudioNotes.app"
	ditto "$(APP)" "$(INSTALL_DIR)/AudioNotes.app"
	@echo "Installed $(INSTALL_DIR)/AudioNotes.app"

uninstall: ## Remove the installed app
	rm -rf "$(INSTALL_DIR)/AudioNotes.app"

run: bundle ## Build the bundle and open it
	open "$(APP)"

dev: ## Run the debug build against a scratch library (no iCloud)
	scripts/build-app.sh debug
	RUST_LOG=info scripts/dev-run.sh

test: ## Run all unit and integration tests
	$(CARGO) test --workspace

lint: ## Clippy with warnings as errors, Swift format check
	$(CARGO) clippy --workspace --all-targets -- -D warnings
	$(SWIFT_FORMAT) lint --strict --recursive macos/Package.swift macos/Sources

fmt: ## Format the code
	$(CARGO) fmt --all
	$(SWIFT_FORMAT) format --in-place --recursive macos/Package.swift macos/Sources

check: lint test ## Lint and test

cert: ## Create the self-signed "AudioNotes Dev" signing certificate
	scripts/create-signing-cert.sh "$(SIGN_IDENTITY)"

clean: ## Remove build artifacts
	$(CARGO) clean
	rm -rf dist macos/Generated
