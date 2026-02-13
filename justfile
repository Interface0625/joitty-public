# Joitty - Terminal Emulator

# Default recipe: build debug
default: build

# Build debug binary
build:
    cargo build

# Build optimized release binary (LTO + strip)
release:
    cargo build --release

# Run the terminal emulator
run *ARGS:
    cargo run -- {{ARGS}}

# Run with debug logging
run-debug *ARGS:
    RUST_LOG=debug cargo run -- {{ARGS}}

# Run with trace logging
run-trace *ARGS:
    RUST_LOG=trace cargo run -- {{ARGS}}

# Run all tests
test:
    cargo test

# Run tests for a specific crate
test-crate CRATE:
    cargo test -p {{CRATE}}

# Quick syntax check (faster than build)
check:
    cargo check --all-targets

# Lint with clippy
clippy:
    cargo clippy --all-targets -- -D warnings

# Format code
fmt:
    cargo fmt

# Check formatting without changes
fmt-check:
    cargo fmt --check

# Generate and open documentation
doc:
    cargo doc --open --no-deps

# Clean build artifacts
clean:
    cargo clean

# Full CI check: fmt, clippy, test, build
ci: fmt-check clippy test build

# Count lines of code (requires tokei)
loc:
    tokei crates/

# Show dependency tree
deps:
    cargo tree

# Check for outdated dependencies (requires cargo-outdated)
outdated:
    cargo outdated -R

# Watch for changes and rebuild (requires cargo-watch)
watch:
    cargo watch -x check

# Watch for changes and run tests (requires cargo-watch)
watch-test:
    cargo watch -x test
