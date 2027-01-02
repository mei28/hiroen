# hiroen

hiroen (広縁) shows the state of one git repository in the terminal and changes nothing.

<img src="docs/images/film.webp" width="612" alt="A recording of hiroen: the first screen, a diff opened in place, the way back to the same row, and a look into another worktree">

A 広縁 is the space by the window of a Japanese inn room, where two chairs face the view. You sit
down, look out and go back to what you were doing. (The same sound also means a wedding reception.
This is the one with the chairs.)

One screen lists, from top to bottom:

- **Changes**: every file that differs from the last commit, new files included. A small dot marks
  what is staged.
- **Commits**: the newest 8 of the current branch, or as many as the [configuration](#configuration) says.
  The row below them opens the whole history.
- **Branches**: how far each is from the base branch, or that it is merged.
- **Worktrees**: branch, number of changes, distance from the base branch, age of the last commit.

`→` opens the selected row in the same place: a diff, a commit, what a branch adds, or what a worktree
holds. `←` returns to the row you came from.

A worktree opens like its branch, with the changes that are not committed yet on top. You can look into
the worktree of another task without leaving the one you are in.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/diff-dark.png">
  <img src="docs/images/diff-light.png" width="612" alt="A diff with line numbers, syntax colors and the changed words marked">
</picture>

## Keys

These are the standard keys. The [configuration](#configuration) can change them.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j` | Move the selection. The view scrolls at its edge |
| `→`, `l`, `Enter` | Open |
| `H` | Open the history of the selected file, or of the function on the selected line of a diff |
| `←`, `h` | Back, to the row you came from |
| `Tab`, `Shift-Tab` | Next, previous heading or hunk |
| `PageUp`, `PageDown`, `Space` | One screen up or down |
| `g`, `G` | First, last row |
| `y` | Copy the path of a file or worktree, `path:line` in a diff or of a function, the full SHA of a commit, or the name of a branch |
| `r` | Read again now |
| `/` | [Find](#finding-something) a file, a commit, a branch or a worktree |
| `?` | Show every key that works now. `?` again leads back, and so do `←` and `Esc` |
| `Esc` | Back, or close on the first screen |
| `q`, `Ctrl-C` | Close |

A click selects a row, a click on the selected row opens it, and the wheel moves the selection.

`y` asks the terminal to set the clipboard (OSC 52) and starts no program. A terminal that does not
support OSC 52, such as macOS Terminal, ignores the request, and hiroen cannot tell.

### Finding something

`/` opens a search in the header, and the rule below it takes the color of the selection bar. Each letter you
type narrows the rows, and the right edge of the header says how many match. Upper and lower case count as the
same. Of several words, all have to match.

On the first screen `/` looks through more than the page shows:

- every file that git tracks and every new file, by path. Files with a match in the name come before those
  where only a folder matches
- every commit of the current branch, by title, body and author, and by the start of its SHA
- every branch by name, and every worktree by branch and path

On any other page it looks through the rows of that page, and on the page of a file through all of its commits,
also where the page shows only the newest. A diff has no search.

While you type, every character is text, `q` and `?` included. The arrows, `Enter`, `Tab` and keys with
`Ctrl` do what they do elsewhere. After `→` on a result, `←` leads back to the same text and row. `Esc` ends
the search and stays on the selected row if the page has it.

### One file, one function

`→` on a file that `/` has found opens a page about that file alone. It lists, from top to bottom:

- under `CHANGES`, what is not committed yet, if there is something
- under `COMMITS`, the commits that changed the file, also under earlier names. With functions below them the page
  has only the newest, as many as the first screen, and a row that opens all
- under `FUNCTIONS`, those of the last commit, each with its first line there. A function inside another one is not
  listed

`→` on a commit shows what it changed in that file. `→` on a function lists the commits that changed the function,
and there a commit shows what it did to that function alone. If the first change is below the screen, the diff
opens with that line selected and three lines above it, and `g` leads to the start of the function.

`H` opens the same pages from a change you are looking at:

- On a file in any list, the page of that file.
- In a diff, the page of the function that the selected line is in. If it is in none, the page of the file.
- On the page of a function, the page of its file. So two presses lead from a line to the history of the whole file.

`←` leads back to the row where you pressed it. A commit, a branch or another worktree can show the file under an
earlier name, and `H` finds the name that it has in the last commit. If `H` opens no page, or the last commit does not
have the function, the bottom of the screen says so.

The functions can come a moment after the commits. hiroen finds them with the definitions that color a diff and by
indentation, not with a parser for each language. It knows those of Rust, Python, Lua, TypeScript, JavaScript, Go,
C, C++ and shell scripts, among others. For a language where it finds none, the page has no such heading and lists
all commits.

## Installation

hiroen runs on macOS and Linux and needs git 2.45.1 or newer on `PATH`. An older git would ignore the
request not to fetch missing objects, so hiroen refuses to start with one.

### Homebrew

```sh
brew tap mei28/hiroen https://github.com/mei28/hiroen
brew install mei28/hiroen/hiroen
```

This downloads a built file, so you do not need Rust. Homebrew asks whether to trust the formula, because
it does not come from Homebrew itself. On macOS, Homebrew wants the Command Line Tools for your version of
macOS, and says so if yours are older. On Linux and on macOS 15 and older, it also installs git.

### cargo

```sh
cargo install --locked hiroen
```

This builds hiroen and needs Rust 1.88 or newer.

### Nix (flake)

Try it without installing:

```sh
nix run github:mei28/hiroen -- ~/src/x
```

Or add it to a flake:

```nix
# flake.nix
{
  inputs.hiroen.url = "github:mei28/hiroen";

  outputs = { hiroen, ... }: {
    # Add to your packages or environment
    environment.systemPackages = [ hiroen.packages.${system}.default ];
  };
}
```

### Build from source

```sh
git clone https://github.com/mei28/hiroen.git
cd hiroen
cargo install --path .
```

## Usage

```sh
hiroen          # the repository of the current directory
hiroen ~/src/x  # another one
```

Outside a repository, or with a mistake in its configuration, hiroen prints the reason and exits with
status 1.

## Configuration

hiroen reads `~/.config/hiroen/config.toml` when it starts, on macOS as well as on Linux. If
`XDG_CONFIG_HOME` is set, it reads `$XDG_CONFIG_HOME/hiroen/config.toml` instead. What the file does not
name stays as it is without a file.

This file adds two keys, sets two colors, lists more commits and refreshes less often:

```toml
[keys]
down = ["down", "j", "ctrl+n"]
up = ["up", "k", "ctrl+p"]

[colors]
heading = "#d9a93c"

[colors.dark]                       # only on a dark background
selection_background = "#333333"

[overview]
commits = 12

[refresh]
interval = 10
```

With a mistake in the file, hiroen does not start. It prints the file, the line and the reason:

```
hiroen: /home/you/.config/hiroen/config.toml:2: "ctrl+j" and "enter" are the same key in a terminal, write "enter"
```

### Setting keys

An action in the file has the keys of its line and no others, so repeat the standard keys that you want to
keep. An action that is not in the file keeps its standard keys, except those that the file gives to
another action. An empty list, as in `refresh = []`, leaves an action without a key. The hints at the
bottom of the screen show the first key of an action. The list that `?` opens shows all keys of every
action, and `no key` where there is none.

While you type into a [search](#finding-something), a character is text, also if the file gives it to an
action. Keep another key for the actions that you need there, such as `down`. `Esc` always ends a search and
`Backspace` always erases.

A key is one character, or one of `up`, `down`, `left`, `right`, `enter`, `esc`, `tab`, `space`,
`backspace`, `pageup` and `pagedown`. `ctrl+`, `alt+` and `shift+` can stand in front of it. For what
Shift types, write the character: `G` and `?`, not `shift+g` and `shift+/`. On macOS, `alt+` works only in
a terminal that sends Option as Alt.

A terminal sends the same for some keys, such as `ctrl+j` and `enter`, and sends others in a form that
hiroen cannot read, such as `ctrl+space`. hiroen refuses them, and names the key to write if there is one.
It also refuses a key that the file gives twice.

`Ctrl-C` always closes hiroen, and the file cannot change that.

### Setting colors

A color is written in one of three ways:

- A name: `"black"`, `"red"`, `"green"`, `"yellow"`, `"blue"`, `"magenta"`, `"cyan"` or `"white"`, or one of
  these with `bright_` in front. These are the 16 colors of your terminal.
- A number from 0 to 255, without quotes: a color of the terminal's palette. 0 to 15 are the 16 colors with
  a name.
- `"#rrggbb"`, with six hexadecimal digits: an RGB color. It counts only where `COLORTERM` is `truecolor` or
  `24bit`. Elsewhere hiroen acts as if the line were not there.

`[colors]` applies on every background. `[colors.dark]` applies only where the terminal's background is
darker than its text, and `[colors.light]` only where it is not. Both come before `[colors]`. hiroen asks
the terminal for the two colors that decide this. Without an answer, only `[colors]` applies.

The file changes the color and nothing else: headings stay bold, and the frame stays dimmed. A background
that the file sets with a name or a number also shows where hiroen [mixes none](#colors).

### Commits and refresh

`commits` is the number of commits on the first screen and on the page of a file that has functions, from 1 to
100. The row below them opens the whole history.

`interval` is the time between two refreshes in whole seconds, from 1 to 3600. hiroen waits at least this
long, and longer where that keeps it near 1% of one core, whatever the file says. [Refresh](#refresh) has
the rule. On a MacBook Air (M2) it made hiroen wait 4 to 9 seconds even in a repository with a single
commit, so a number below the standard changes little there. A larger one is kept.

### All settings

This is the standard configuration:

```toml
[keys]
up = ["up", "k"]
down = ["down", "j"]
page_up = ["pageup"]
page_down = ["pagedown", "space"]
first = ["g"]
last = ["G"]
next_section = ["tab"]              # the next heading or hunk
previous_section = ["shift+tab"]
open = ["right", "l", "enter"]
history = ["H"]                     # of the selected file or function
back = ["left", "h"]
back_or_close = ["esc"]             # closes hiroen on the first screen
close = ["q"]
copy = ["y"]
refresh = ["r"]
search = ["/"]                      # find something
help = ["?"]                        # every key that works now

[colors]
dim = "bright_black"                # counts, folders, ages, the hints at the bottom
heading = "yellow"                  # CHANGES, COMMITS and the other headings
hunk = "cyan"                       # the line above each hunk of a diff
frame = "bright_black"              # the two rules, and the brackets around a branch or tag
selection_bar = "red"               # the bar beside the selected row, and in a search the cursor and the upper rule
line_number = "bright_black"
added = "green"                     # added files and lines, and commits ahead
removed = "red"                     # deleted files and removed lines
modified = "blue"                   # the M beside a file
renamed = "magenta"                 # the R beside a file
staged = "cyan"                     # the dot beside a staged file
merge_commit = "magenta"            # the ◆ beside a merge commit
current = "green"                   # the branch and the worktree you are in
local_branch = "green"              # a branch in brackets beside a commit
remote_branch = "blue"              # the same for a branch such as origin/main
tag = "yellow"                      # the same for a tag
error = "red"                       # a message of git, or a worktree whose folder is gone
syntax_comment = "bright_black"     # the code in a diff, from here on
syntax_string = "green"
syntax_type = "yellow"
syntax_function = "blue"
syntax_keyword = "magenta"
syntax_constant = "cyan"

# The five backgrounds have no fixed standard: hiroen mixes them from the colors of your terminal.
# These are examples for a dark one.
# [colors.dark]
# selection_background = "#3a3230"      # the selected row, or its line number on a + or - line
# added_background = "#22301d"          # an added line of a diff
# removed_background = "#3a2020"        # a removed line
# added_words_background = "#3d5a30"    # the changed words in an added line
# removed_words_background = "#6e2c2a"  # the changed words in a removed line

[overview]
commits = 8

[refresh]
interval = 5                        # seconds, at least
```

## Rex

In the [Rex](https://www.superlogical.com/rex) terminal, `rex/hiroen.lua` adds the action **Toggle hiroen**
to the command palette. It opens hiroen in a pane that floats over the window, for the repository of the
focused pane. Running it again closes that pane, and so does `q`.

Install hiroen as above, then add the action with [rexpkg](https://github.com/bedirhangull/rexpkg), which
installs what the [Rex plugin marketplace](https://rexpluginmarketplace.com/plugins/hiroen) lists. If you do
not have rexpkg yet, set it up once:

```sh
brew install bedirhangull/tap/rexpkg
rexpkg init
```

Then:

```sh
rexpkg install hiroen
```

This binds no key. To bind one, name it in `key`, the only option, in `~/.config/rex/rexpkg/options.lua`, and
run `rex config reload`:

```lua
return {
  ["hiroen"] = { key = "ctrl+alt+g" },
}
```

Without rexpkg, download the file yourself:

```sh
curl -fsSL --create-dirs -o ~/.config/rex/plugins/hiroen/init.lua https://raw.githubusercontent.com/mei28/hiroen/main/rex/hiroen.lua
```

Load it in `~/.config/rex/init.lua`, with the key if you want one, and run `rex config reload`:

```lua
require("plugins.hiroen").setup({ key = "ctrl+alt+g" })
```

The action needs hiroen and git on the `PATH` that your shell sets. To read it, the first run after a
reload starts your shell once (`$SHELL -l -i`) and waits for it. If hiroen is not on that `PATH`, or the
pane's folder is not in a repository, the floating pane says so and what to do next.

The action was tested with Rex 1.0.1 on macOS. It opens folders on the computer where Rex loaded the file.
In a session on another machine it fails with a message.

## What it does not touch

hiroen reads through the `git` program and starts nothing else itself. It tells git not to refresh the
index, not to fetch the missing objects of a partial clone, and not to run a file system monitor, an
external diff or a text conversion. A test opens every page, those of a second worktree included, presses
every key and then compares both worktrees and `.git` byte by byte.

git still runs the clean filters of your configuration (`filter.<name>.clean`), because a diff against
the work tree would be wrong without them.

## Refresh

hiroen reads when it opens and then every 5 seconds, or at the interval of the
[configuration](#commits-and-refresh). Where reading costs more, it reads less often: it waits at least
100 times the CPU time of the last refresh, to stay near 1% of one core. A page that is open is read as
well, so the wait is longer there. In a repository of 1339 commits on a MacBook Air (M2) it was about 10
seconds on the first screen and 19 to 35 on the page of a worktree. `r` reads at once. hiroen does not
watch the file system.

## Colors

Text uses the 16 colors of your terminal. The backgrounds of a diff and of the selected row are mixed
from the terminal's own colors, which hiroen asks for when it starts. If the terminal does not answer,
`COLORTERM` is not `truecolor` or `24bit`, or `NO_COLOR` is set, hiroen mixes none: the selected row is in
reverse video and changed words are underlined. After a switch between light and dark, open hiroen again.

The [configuration](#setting-colors) can give each kind of text and each background another color. With
`NO_COLOR` set, hiroen leaves those out too.

The film at the top was recorded in a theme with few colors. This is the first screen in another theme:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/overview-dark.png">
  <img src="docs/images/overview-light.png" width="612" alt="The first screen: changes, commits, branches and worktrees of a repository named ryokan">
</picture>

## Limits

- A branch counts as merged when its tip is in the history of the base branch. A squash-merged branch
  still shows the commits it is ahead, and a new branch without a commit of its own shows as merged.
- The base branch is the default branch of `origin`, or else `main`, or else `master`. git does not
  record which branch another one was started from.
- Long lines are cut at the right edge, those of a commit message included.
- The header of a search keeps 20 columns free for your text, so a long path loses its start there. The number of
  matches goes when your text reaches it.
- `/` finds no deleted file by its name, and it does not look into files or diffs.
- The history of a file ends where the file began as a copy of another one. It leaves out a merge that brings a
  new name from another branch and changes the file as well. git older than 2.56 also leaves out edits that
  another branch made under the old name after the rename.
- The functions of a file are those of its last commit. While the file has changes, a function can be on another
  line on disk. hiroen looks for none in a file above 512 KiB.
- Some functions are not found, such as a Go function with type parameters, the `constructor` of a TypeScript
  class, or a Swift `init`. The table in [docs/decisions.md](docs/decisions.md#how-well-they-are-found) says how
  many. In code without indentation a function ends at its first line.
- The history of a function ends where the function was moved from another place or another file, and where one
  commit renamed it and rewrote half of it or more. If git takes its first line for that of another function
  with the same words, its history goes on with that of the other one.
- git can lose the first or the last lines of a function in a commit that rewrote them. Older diffs then show only
  a part of the function.
- If a file was renamed and a new one was written under its old name, `H` on an older commit opens the history of the
  new one. That history has the commit too.
- If a file has several functions of one name, such as methods of two classes, and the one on the line was rewritten
  since, `H` can open another of them or say that the last commit does not have it.
- A merge that changed only a neighbor of a function can be in its history. Its diff then says `No differences`. The
  commit that added the function can show removed lines of what stood in its place, such as another function.
- A repository that is only found through `GIT_DIR` does not open. hiroen drops the inherited `GIT_`
  variables that could redirect git or make it write a trace.
- A repository whose `core.worktree` names a folder below the one that holds `.git` shows git's error.
- In a partial clone, a commit whose files were never fetched shows git's error.
- The configuration does not set the mouse. hiroen reads it when it starts, so a change needs a new start.
- Several repositories on one screen and the history as a graph are planned but not there yet.

## Development

```sh
just check          # fmt, clippy and tests
just check-nix      # the same through the flake, and nix build
just check-linux    # the same on Linux, in Docker
just bench ~/src/x  # times opening, moving and idling on a repository
just formula 0.1.0  # writes the URLs and sums of a release into the Homebrew formula
```

[docs/decisions.md](docs/decisions.md) records the choices behind hiroen and what was measured.
[docs/film](docs/film) makes the film at the top.

## Credits

The look of the diffs and the way pages open and close follow
[DiffDeck](https://github.com/sab1tm/diffdeck). hiroen shares no code with it.

## License

MIT
