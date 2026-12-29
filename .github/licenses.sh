#!/usr/bin/env bash
# Collects the licenses of what is linked into hiroen, because most of them ask for their notice to
# go with a binary.
#
#   .github/licenses.sh TARGET DIRECTORY
#
# It takes them from the sources that Cargo.lock names, each time, so there is no list that could get
# old. A crate that ships no license file stops it.
set -euo pipefail
shopt -s nullglob nocaseglob

target=$1
directory=$2
mkdir "$directory"

sources=$(mktemp -d)
cargo vendor --quiet --locked --versioned-dirs "$sources" > /dev/null

# The crates in the file for this target. Macros run during the build and are not in it.
crates=$(cargo tree --locked --edges normal,no-proc-macro --target "$target" --prefix none --format '{p}' |
    awk '$1 != "hiroen" { print $1 "-" substr($2, 2) }' | sort -u)
for crate in $crates; do
    files=("$sources/$crate"/{licen[cs]e,copying,copyright,notice,unlicense}*)
    if [ ${#files[@]} -eq 0 ]; then
        echo "$crate has no license file" >&2
        exit 1
    fi
    mkdir "$directory/$crate"
    cp -R "${files[@]}" "$directory/$crate/"
done

# two-face packs syntax definitions of many authors and has their licenses in a form that only its
# own code can read.
cargo run --quiet --release --locked --target "$target" --example syntax-licenses \
    > "$directory/syntax-definitions.md"

# Rust's standard library is linked in as well. rustup installs its notices with the compiler.
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" \
    "$directory/rust-standard-library.html"

rm -r "$sources"
