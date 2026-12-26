default:
    @just --list

build:
    cargo build

check:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test

fmt:
    cargo fmt

lint:
    cargo clippy --all-targets -- -D warnings

test *args:
    cargo test {{args}}

run *args:
    cargo run --release -- {{args}}

install:
    cargo install --path .
