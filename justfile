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

# Times opening a page, going back and idling, on a real repository.
bench directory=".":
    cargo bench --bench latency -- {{directory}}

# What CI would run, on the files git knows: fmt, clippy, tests and nix build.
check-nix:
    nix flake check -L
    nix build

# The same on Linux, in Docker. The volume keeps the Nix store between runs. Extra options go to
# `docker run`, such as `--dns 1.1.1.1` where the local resolver loses cache.nixos.org.
check-linux *options:
    docker run --rm {{options}} -v "$PWD":/source:ro -v hiroen-nix:/nix nixos/nix sh -c '\
        git config --global --add safe.directory "*" && git clone -q /source /work && cd /work && \
        nix --extra-experimental-features "nix-command flakes" flake check -L && \
        nix --extra-experimental-features "nix-command flakes" build -L'
