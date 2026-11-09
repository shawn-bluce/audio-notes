# AudioNotes — macOS menu bar recorder + transcription + AI notes
#
#   make bundle    build dist/AudioNotes.app (release, signed)
#   make install   copy it to /Applications
#   make help      list all targets

CARGO         ?= cargo
SIGN_IDENTITY ?= AudioNotes Dev
VERSION       := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
RELEASE       := target/release/audio-notes
APP           := dist/AudioNotes.app
INSTALL_DIR   ?= /Applications

.DEFAULT_GOAL := help
.PHONY: help build bundle install uninstall run dev test lint fmt check cert clean

help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "}; {printf "  \033[36m%-10s\033[0m %s\n", $$1, $$2}'

build: ## Build the release binary
	$(CARGO) build --release -p audio-notes

bundle: build ## Build and sign dist/AudioNotes.app (SIGN_IDENTITY="AudioNotes Dev")
	scripts/bundle.sh $(RELEASE) $(VERSION) "$(SIGN_IDENTITY)"

install: bundle ## Install AudioNotes.app into /Applications
	@pkill -x audio-notes 2>/dev/null; sleep 1; true
	rm -rf "$(INSTALL_DIR)/AudioNotes.app"
	ditto "$(APP)" "$(INSTALL_DIR)/AudioNotes.app"
	@echo "Installed $(INSTALL_DIR)/AudioNotes.app"

uninstall: ## Remove the installed app
	rm -rf "$(INSTALL_DIR)/AudioNotes.app"

run: bundle ## Build the bundle and open it
	open "$(APP)"

dev: ## Run the debug binary against a scratch library (no iCloud)
	AUDIO_NOTES_LIBRARY=$(CURDIR)/target/dev-library AUDIO_NOTES_LOCAL=$(CURDIR)/target/dev-local \
		RUST_LOG=info $(CARGO) run -p audio-notes --features snapshot

test: ## Run all unit and integration tests
	$(CARGO) test --workspace

lint: ## Clippy with warnings as errors
	$(CARGO) clippy --workspace --all-targets -- -D warnings

fmt: ## Format the code
	$(CARGO) fmt --all

check: lint test ## Lint and test

cert: ## Create the self-signed "AudioNotes Dev" signing certificate
	scripts/create-signing-cert.sh "$(SIGN_IDENTITY)"

clean: ## Remove build artifacts
	$(CARGO) clean
	rm -rf dist
