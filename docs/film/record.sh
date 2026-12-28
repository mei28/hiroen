#!/usr/bin/env bash
# Runs hiroen on a new sample repository and records sitting.tape with VHS, once per theme. `just record` calls it
# with VHS on PATH. Everything it makes is in build/ and public/, which git ignores.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD

hiroen=$(nix build --no-link --print-out-paths ../..#hiroen)/bin/hiroen
fonts=$(nix build --no-link --print-out-paths --inputs-from ../.. nixpkgs#hackgen-nf-font)/share/fonts/hackgen-nf

# VHS draws with another font, and says nothing, when it does not find the one it is asked for. It looks in HOME,
# so it gets one of its own and nothing is installed on this machine.
mkdir -p build/home/Library/Fonts
for style in Regular Bold; do
  font=$fonts/HackGenConsoleNF-$style.ttf
  [[ -f $font ]] || { echo "no $font" >&2; exit 1; }
  ln -sf "$font" build/home/Library/Fonts/
  install -m 644 "$font" public/fonts/
done

rm -rf build/inn
./make-ryokan.sh build/inn

record() {
  local ground=$1
  rm -rf "build/$ground" && mkdir -p "build/$ground"
  {
    echo "Output frames/" # It must not exist yet. VHS would drop the frames without a word.
    echo "Output screens.txt"
    echo 'Set Shell bash'
    echo 'Set FontFamily "HackGen Console NF"'
    echo 'Set LetterSpacing 0'
    echo 'Set Padding 0'
    echo 'Set Framerate 30'
    echo "Set Theme $(cat "themes/$ground.json")"
    grep '^Set ' sitting.tape
    echo 'Env COLORTERM "truecolor"'
    echo "Env HOME \"$here/build/inn\""
    echo 'Hide'
    echo "Type \"cd ~/ryokan && clear && exec $hiroen\""
    echo 'Enter'
    echo 'Wait+Screen /WORKTREES/'
    echo 'Sleep 300ms'
    echo 'Show'
    grep -v -e '^Set ' -e '^#' sitting.tape
  } > "build/$ground/full.tape"
  (cd "build/$ground" && HOME=$here/build/home vhs full.tape > vhs.log 2>&1) || { cat "build/$ground/vhs.log" >&2; exit 1; }
}

record light & light=$!
record dark & dark=$!
wait "$light"
wait "$dark"
node pack.mjs light dark
