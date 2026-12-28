# The film of hiroen

This folder makes the film at the top of the [README](../../README.md) and a longer cut for social media. The
screens in it are recordings of hiroen on a sample repository. The edit decides how long a screen stays and
what is around it, never what is on it.

## Making it again

It takes macOS with Google Chrome, [Nix](https://nixos.org) and [just](https://just.systems). Remotion draws the
frames in that Chrome. The other tools come from the nixpkgs of hiroen's `flake.lock`.

```sh
cd docs/film
just setup   # once: installs Remotion in node_modules/
just record  # runs hiroen and records its screens
just readme  # renders docs/images/film.webp
just social  # renders build/social.mp4
```

Run `just record` again when hiroen looks different. The commits of the sample repository get new dates then, so
their SHAs change and their ages stay.

Commit `docs/images/film.webp` only when the film should change. Each version adds about 4 MB to the history of
the repository.

## Changing it

- `make-ryokan.sh` builds the sample repository.
- `sitting.tape` holds the size of the terminal and the keys. `record.sh` records it in both themes, and
  `pack.mjs` keeps the screens hiroen came to rest on. It stops when there is not one per key, or when a screen
  shows a home folder or an e-mail address.
- `themes/` holds the two terminal themes. hiroen draws with the 16 colors of the terminal, so a theme changes its
  colors and nothing else. `yellow` is what hiroen mixes the selected row from, and `brightYellow` is what VHS
  draws the bold headings in.
- `src/Film.tsx` holds the two cuts: when a key is pressed, where the camera is, which rows stand out and the
  words. Its `KEYS` and rows follow `sitting.tape`, so change them together.
- `src/stage.tsx` draws the screen, the captions and the keys. `src/cards.tsx` draws the scenes without a
  recording.

## Licenses

- [Remotion](https://github.com/remotion-dev/remotion/blob/main/LICENSE.md) has a license of its own. It is free
  for individuals, non-profits and companies of up to 3 employees. Others need a paid one. This concerns making the
  film, not using hiroen.
- [Figtree](https://github.com/google/fonts/tree/main/ofl/figtree), the font of the captions, is under the
  [SIL Open Font License 1.1](public/fonts/Figtree-OFL.txt).
- [HackGen Console NF](https://github.com/yuru7/HackGen), the font of the terminal, is under the same license.
  `just record` copies it from nixpkgs, and it is not in this repository.

The film has no music and no stock images. Its few colors, one feature per scene and short bold captions follow
[the film of Nolu](https://x.com/ta1yo1022/status/2137174581765079490) and
[one of a Japanese input method](https://x.com/__ely1111/status/2127950015805247758). It uses nothing from either.
