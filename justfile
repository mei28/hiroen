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

# Writes the URLs and the SHA-256 sums of a release into the Homebrew formula, after the release is
# out. `base` is for a trial with local files: a file:// URL of a folder that holds v<version>/.
formula version base="https://github.com/mei28/hiroen/releases/download":
    #!/usr/bin/env bash
    set -euo pipefail
    formula=Formula/hiroen.rb
    targets=(aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl)
    text=$(cat "$formula")
    for target in "${targets[@]}"; do
        url="{{base}}/v{{version}}/hiroen-{{version}}-$target.tar.gz"
        sum=$(curl -fsSL "$url.sha256")
        sum=${sum%% *}
        if ! [[ $sum =~ ^[0-9a-f]{64}$ ]]; then
            echo "$url.sha256 does not start with a SHA-256 sum" >&2
            exit 1
        fi
        # A target counts only if its url line is followed by its sha256 line, exactly once.
        if ! text=$(awk -v target="$target" -v url="$url" -v sum="$sum" '
            $1 == "url" && index($0, "-" target ".tar.gz\"") {
                sub(/url .*/, ""); print $0 "url \"" url "\""; next_line = NR + 1; next
            }
            NR == next_line && $1 == "sha256" {
                sub(/sha256 .*/, ""); print $0 "sha256 \"" sum "\""; found++; next
            }
            { print }
            END { exit found != 1 }
        ' <<< "$text"); then
            echo "$formula does not have one url and sha256 for $target" >&2
            exit 1
        fi
    done
    # Written once, after all four are known, so a failure leaves the file as it was.
    printf '%s\n' "$text" > "$formula"

# Times opening a page, going back and idling, on a real repository.
bench directory=".":
    cargo bench --bench latency -- {{directory}}

# What CI runs, on the files git knows: fmt, clippy, tests and nix build.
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
