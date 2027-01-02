# Implementation decisions

The contracts for the first version, the worktree page, the configuration file, the list of keys and the search
left some choices to the implementation. This file records each one, its reason, and the measurement behind it
where there is one.

All measurements were taken on a MacBook Air (Apple M2, 8 cores, 24 GB), macOS 27.3, git 2.56.1, on
2026-12-26 unless a section gives another date. "dotfiles" has 473 files, 1335 commits and 5 branches. "ketcher" has 20,677 files and
5062 commits.

## git is read through the `git` program

Wall time, median of 15 runs in one process:

| Read | Repository | `git` | libgit2 (git2 0.20.4) | gix 0.89.0 |
|---|---|---|---|---|
| status with untracked files | dotfiles | 13.5 ms | 8.7 ms | 5.7 ms |
| status with untracked files | ketcher | 83 ms | 550 ms | 282 ms |
| lines changed since HEAD | dotfiles | 8.3 ms | 9.0 ms | not measured |
| lines changed since HEAD | ketcher | 34 ms | 528 ms | not measured |
| whole history | dotfiles | 17 ms | 12.7 ms | 10.1 ms |
| whole history | ketcher | 74 ms | 88 ms | 100 ms |

The six reads of the overview, started together, took 16 ms on dotfiles and 131 ms on ketcher.

On a small repository a library saves a few milliseconds that nobody can see. On a larger one the
libraries were 3 to 15 times slower at the reads that run on every refresh. The `git` program also
follows the user's configuration, clean filters included, so hiroen shows what `git diff` shows.

## A refresh reads history only when a ref moved

CPU time (user + system) of the reads of one refresh, median of 12 runs, one right after the other:

| Reads | dotfiles | ketcher |
|---|---|---|
| status, diff, refs, worktrees | 30 ms | 246 ms |
| the same plus log, commit count, ahead/behind | 61 ms | 322 ms |

At one refresh every 5 seconds, 61 ms is 1.2% of a core and 30 ms is 0.6%. The target is 1%. So the
second group runs only when HEAD or another ref differs from the last refresh.

The wait before the next refresh is the larger of the interval and 100 times the CPU time of the last
one. The interval is 5 seconds unless the configuration file sets another one. On ketcher the wait is about
25 seconds.

In the running program git rests between two refreshes and then needs about three times the CPU time (see
[What it costs](#what-it-costs)). There one refresh of the overview on dotfiles took 99 to 102 ms on
2026-12-27, so the wait is about 10 seconds and not 5.

## Only a closed list of reads can reach git

`src/git/command.rs` has the one `Command::new` of the crate. It takes an enum of reads, not
arguments, so a command that writes cannot be expressed. Every start also closes what a configuration
could open: index refresh, fsmonitor, untracked cache, external diffs, textconv, signature checks,
trace files and the lazy fetch of partial clones.

Two things stay open on purpose or for lack of a way:

- Clean filters run, because a diff against the work tree is wrong without them. A filter that writes
  by itself, as git-lfs can, still could.
- With a split index, git's source updates the modification time of the shared index file on every
  read. Its bytes stay the same. This comes from reading the source and was not tested.

## git 2.45.1 is the oldest version accepted

The release notes name 2.45.0 as the first with `GIT_NO_LAZY_FETCH`. The read-only test, run with a real
2.45.0, still connected to the remote of a partial clone through `git show` and `git diff`. With 2.45.1
it did not.

## What counts as a change, a base and a merge

- A change is a file whose content differs from the last commit. A file whose times alone changed, or
  that was staged and then restored, is not listed.
- The base branch is the default branch of `origin`, or else `main`, or else `master`. The branch a
  worktree was started from is not recorded by git, so worktrees are compared with the base too.
- "Merged" means that the tip is in the history of the base. A squash merge leaves no such trace.
  Finding one would need a comparison of patches, which hiroen does not do. A new branch without a
  commit of its own shows as merged too, because git cannot tell it from one that was fast-forwarded.

## A worktree's page

- A diff that reads files on disk names the worktree they are in, and a diff between two commits names
  none. The worktree hiroen was started in is named like any other, so its page needs no case of its own.
- The page and the page of a branch share one description of what led to a tip: the distance from the
  base, the commits, and the files changed since. A detached worktree has a tip and no branch, so the
  description does not contain a branch.
- The branch and HEAD of the worktree come from the `git status` that lists its changes. No further
  program is started for them.
- The header has the name, the distance from the base and then the path. A narrow terminal cuts the end of
  the line, and the distance says more than the end of a path. The order is also that of the branch page.
- The history of a worktree on the base branch has the heading `COMMITS` and a count. Without it the
  commits would read as part of `CHANGES`, and `Tab` would not reach them. The base branch's own page
  has only the history and stays without that heading.
- The same file can be under `CHANGES` and under `CHANGED SINCE MAIN`. A row is told apart by its list as
  well as its path, so each opens its own diff, and the selection stays on it after a refresh.
- The overview counts the entries of `git status` for the other worktrees, and the page lists the files
  whose content differs from the last commit. A file that was staged and then changed back is in the count
  and not on the page. Comparing the content in every worktree would cost each refresh one more program
  per worktree.
- The text that says why a worktree does not open names the folder and its `.git` file, because git reports
  the loss of either in the same way.
- A refresh reads the overview and the page on top. After `←` from a diff, the page below it shows what it
  showed before until the next refresh. The branch page has worked like this from the start.

### What it costs

Measured on 2026-12-27 on two repositories. "dotfiles" has only its main worktree, whose page lists the
whole history, now 1339 commits. "diverged" is a clone of it with a second worktree, 2 commits ahead of
`main` and 40 behind, and one changed file in each. `just bench`, 20 runs, 120 columns and 40 rows, load average 2.5, from
the key to the last byte of the frame:

| Action | median | min | max |
|---|---|---|---|
| `→` on the worktree, dotfiles | 37.7 ms | 37.0 ms | 53.1 ms |
| `→` on the worktree, diverged | 57.9 ms | 55.2 ms | 61.1 ms |

A refresh with the page open starts 11 programs on "diverged", against 5 on the overview alone and 9 with
the branch's page open. Left alone, each refresh and the wait after it were read from the CPU time of the
process and its children:

| Page | CPU time of one refresh | wait until the next | share of one core |
|---|---|---|---|
| worktree, dotfiles (5 refreshes) | 185 to 209 ms | 19 to 21 s | 0.99% |
| worktree, diverged (2 refreshes) | 342 to 348 ms | 34 to 35 s | 1.00% |

The share holds from the start of one refresh to the start of the next. A window that ends soon after a
refresh shows more: 1.03% over 208 seconds in one run on dotfiles.

A pause makes git more expensive. `git status` on dotfiles took 9 ms of CPU time when run 12 times in a row
and 34 ms with 2 seconds between the runs. So one refresh of the running program costs more than the sum of
its reads measured in a row.

The log, the merge base and the files since the base are read on every refresh, although they stay the same
until a ref moves. Keeping them would shorten the wait on this page and on the branch's page. It was left
out, because the page is within its limits without it and `r` reads at once.

## git may not look above a worktree for a repository

A worktree can be inside the repository it belongs to, as in `~/dotfiles/.bonsai/tea-corner`. While
`git worktree remove` runs, its `.git` file can be gone and its folder still there. git then searches the
folders above, finds the outer repository and answers for that one with status 0. The overview showed the
branch and the changes of the wrong worktree without an error.

So every read except the one that finds the repository sets `GIT_CEILING_DIRECTORIES` to the folder above
the worktree, and git fails instead. This has two costs:

- A repository whose `core.worktree` names a folder below the one that holds `.git` no longer opens. git
  needs the search to find it.
- A worktree with a colon in its path is still answered by the outer repository, because the variable is a
  list separated by colons.

## The configuration file

- The file lists the keys of each action, not the action of each key. A line then says everything about its
  action, and its first key is the one for the footer. The cost is that adding a key means repeating the
  standard ones, so the README lists them all. A test compares that list with the program.
- A mistake ends hiroen before it starts git and before it takes the screen. Skipping the line instead
  would look like a key that does not work, and the message would be lost behind the first screen.
- A key is accepted only if a terminal sends it as itself. `src/terminal/input.rs` can turn a key into the
  bytes a terminal sends for it, and the configuration passes them through the parser that reads the
  keyboard. If another key comes out, such as `enter` for `ctrl+j`, the message names it. If none or more
  than one comes out, as for `ctrl+space` and `alt+esc`, the key is refused. The parser decides, so there
  is no list of exceptions that could fall behind it.
- The bytes are those of the encoding that terminals start with, as kitty's documentation of the
  [keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/#legacy-key-event-encoding) lists
  it. Some terminals can tell more keys apart after a program asks them to. hiroen does not ask, because
  the keys of a file would then depend on the terminal.
- The names are those of the keys that the parser reads. Home, End and the function keys would need more
  of it and are left out.
- `Ctrl-C` is not part of the table of keys, so no file can leave hiroen without a key that closes it.
- Shift with an arrow or a page key does what the key does alone, as it did before there was a file. It is
  a key of its own only when the file names it.
- Only a file that is not there means the standard settings. A file that cannot be read is an error, and so
  is a link that leads to nothing, for the file and for the folder `hiroen` it is in. Such a file is often a
  link into a repository of settings, and after a move hiroen would otherwise start with the standard
  settings and not say why.
- What is above that folder is not about hiroen. Where the folder cannot be seen, there is no file: with
  `HOME=/dev/null`, as services have it, or in the home of another person, as after `sudo -u`. hiroen started
  there before it had a file, and it still does.
- The path is the same on macOS, where git reads `~/.config/git` too. A folder that is not absolute does
  not count. The XDG specification says so for its variable, and with an empty `HOME` hiroen would read a
  file of the repository it shows.
- The file is read with the crate `toml`, without its support for serde. hiroen goes through the parsed
  table itself, so it decides which mistake comes first and what the message says. This adds five crates:
  `toml`, `toml_parser`, `toml_datetime`, `serde_spanned` and `winnow`.
- `run`, `App::new`, `Theme::new` and `Repository::discover` mean the standard configuration. `run_with`,
  `App::with_keys`, `Theme::with_colors` and `Repository::with_recent_commits` take another one. The tests
  from before the file call the first four. They passed unchanged when the file came, which showed that
  hiroen without a file was what it had been.
- The first mistake in the file is the one that is told. `[colors.dark]` can be far below `[colors]`, so
  hiroen checks all sections and then takes the mistake that is highest up.

### Colors

- The 28 parts have the names of what is on the screen, so that `added` is the text and `added_background`
  the line behind it. One table in `src/theme.rs` has the names, the parts and the standard colors.
- Each of the 16 colors has one name. The names are those of the palette, `black` to `white`, and the same
  after `bright_`. Other words for the same color, such as `gray`, are refused with the list of names.
- `[colors.dark]` and `[colors.light]` exist because a terminal can switch between two themes, and one RGB
  color seldom suits both. The terminal is dark when it reports a background darker than its foreground. The
  selected row was already mixed by this rule, and both uses now share one function.
- Until the terminal has reported both colors, only `[colors]` applies. An answer that comes after the first
  frame changes the colors on the screen.
- Where a terminal does not show RGB, an RGB color counts as not set. A file can then have an RGB color in
  `[colors.dark]` and a number for all other cases in `[colors]`.
- hiroen asks a terminal without RGB for its colors only when the file has a color for one background. It
  could not choose between the two sections otherwise. The first frame waits for the answer for at most
  200 ms, as it does with RGB.
- Each background is set, mixed or missing on its own. Without its own background, a selected line of a diff
  takes that of the selected row, so that the selection can always be seen.
- With `NO_COLOR`, hiroen checks the file and then uses no color at all, not even the standard ones. crossterm
  would leave them out, but it writes a reset in place of each one, and that ended the reverse video of the
  selected row and the bold of the headings.
- A file that sets a standard color is equal to one that does not name it. The test that compares the README
  with the program needs this.

### Commits and interval

- `commits` ends at 100, because the row below the commits opens all of them. It starts at 1, because a
  detached HEAD gets its name from the first commit in the list.
- `interval` can make hiroen read less often and never raises its share of a core above about 1%. Below the
  standard it does little. On 2026-12-29, in a repository with a single commit, 4.4 to 9.0 seconds passed
  between two refreshes with an interval of 1 second and 5.0 to 9.3 with the standard one (7 waits each).
  Left alone for 90 seconds on dotfiles, hiroen used 0.96% of a core with 1 second and 1.00% with the
  standard.
- `interval` ends at an hour. The limit catches a number that was meant as milliseconds, such as 5000.

## The list of keys

- The list that `?` opens lies over the pages and is not one of them. The pages load and refresh below it
  as if it were not open. A page that was loading has its rows when the list closes, and a refresh reads
  the page below the list too. As a page of its own, the list would have needed a case in each place that
  asks git.
- Nothing on the list can be selected, so there is nothing to open, to copy or to click.
- The text of an action is its name in the configuration file with spaces. A person who wants to change a
  key reads there what to write, and no second table of texts can fall behind the first.
- `Ctrl-C` always stands beside `close`, because no file can take it away. Any other action without a key
  says `no key`.
- `Esc` closes the list on the first screen too, where it otherwise closes hiroen.
- The list has 22 rows, and a terminal of 24 lines shows 20 of a page. There, and in a smaller one, it scrolls.
  `search` and `help` are the rows below the edge. The footer of most pages names both, and whoever sees the list
  has just used `help`. `history` stands beside `open` and so above the edge, because most footers have no room
  for it.
- `? keys` took the place of `Tab next section` in the footer. With both, the standard hints of an opened
  page take 74 columns. A terminal of 80 columns has 70 for them beside `100%`, so the end of `q close`
  would be cut. `Tab` is in the list.

## The search

- `/` reads the names of all files and the messages of all commits once, and each letter narrows them in
  memory. The other way was to ask git again for each letter. That starts programs on a key that opens
  nothing, and `git log --grep` cannot say that each word may be in the title, the body, the author or the SHA.
- The read happens on `/` and not before, so hiroen costs the same as before for a person who never searches.
  Letters show at once while git still answers.
- Every commit now comes with its body, also where nothing searches it. On a repository of 5,000 commits
  `git log` took 39.5 ms without the bodies and 39.2 ms with them (median of 12). A commit is then found by the
  same four things on every page.
- With nothing typed the page keeps its rows. The first screen changes to files and commits with the first
  letter.
- `/` works on every page except a diff. The contract names the first screen, the history and the page of a
  file. The page of a commit, a branch or a worktree has the same kinds of rows, so the same code narrows them.
- A SHA counts from its start, as a person copies it. Anywhere in it, two letters such as `fe` would find about
  every seventh commit.
- A file counts by its path, a branch by its name, a worktree by its branch and the path that the row shows. The
  title beside a branch does not count, because its commit is found under `COMMITS`.
- Files with more of the words in their name come first, and otherwise files are in the order of their paths.
  Everything else keeps its order.
- After each change of the text the first row is selected, so that `Enter` opens the best match.
- `Esc` ends the search and Backspace erases, whatever the configuration says. Without a fixed key a file could
  leave a person in a search with no way out but `Ctrl-C`. Any other key that is no text does what the file says.
  A letter that a file gives to an action is text during a search, and the footer then names another key of
  that action.
- `Esc` goes to the selected row if the page has it. A file from the search is the same file under `CHANGES`.
- During a search hiroen asks the terminal to mark pasted text (bracketed paste). A line break in it would
  otherwise be `Enter` and open a row. hiroen turns this off again when the search ends, so a paste elsewhere is
  what it was before.
- The hidden cursor stands at the end of the text, in the cell of the cursor that hiroen draws, for terminals that
  show there what an input method is still composing. The place of the cursor is tested. It was not tried with an
  input method.

### Where the search is

- The search is in the header, behind the name of the page. At first it had a line of its own above the rows, a
  dim slash and a thin mark. That was hard to notice, and nothing said what can be typed. A box was as clear as the
  header, but takes lines from the list.
- So the list has as many lines as without a search, and no row moves when the search opens or when `Esc` ends one in
  which nothing was typed.
- The header leaves out its notes meanwhile, such as the branch on the first screen or the age of a commit. They say
  nothing about the search, and the text needs the room.
- The number counts the rows that match, and neither headings nor `all 60 commits ›`. It waits for every answer of
  git. On the page of a file these are the commits and the functions. With the commits alone the number would be too
  small for a moment.
- 20 columns are kept free for the text from the start. In a narrow terminal the name of the page loses its start for
  them, and then the word `Search` goes. If the name gave way only to the letters, the text would move while a person
  types.
- The hint shows where it fits whole. The number shows wherever it fits beside the typed text, also in the columns
  that are kept free, and goes when the text reaches it. Nothing else moves then. If it went before the name is cut,
  a page with a path of 35 columns would have no number in a terminal of 80, beside 18 free columns.
- Less than 10 columns of a name are not shown, because `….lua` says nothing.
- A terminal of one or two lines has no header. The search takes the first line there, and it is the only place where
  the list loses one.

## The history of a file

- It comes from `git log --follow`, which reads all commits at once. The page lists them all, unless it has
  [functions](#the-functions-of-a-file) below them.
- A merge is listed only if the file in it differs from that of every parent, as after a conflict. `git log`
  without `--follow` has the same rule. `--follow` alone leaves out all merges, so hiroen adds
  `--diff-merges=combined`.
- One kind of merge is still missing: if the other branch brings the new name and the merge changes the file as
  well, git names no file for it. Seen with 2.49 and 2.56.1. The commits of both branches are there.
- `--follow` goes on into the file that this one was copied from, and takes every new empty file for a copy of
  another empty one. hiroen ends the history at the copy. The same commit has an `A` beside the file on the
  page of the commit.
- git before 2.56 keeps one name for all branches. It leaves out an edit under the old name if another branch
  made it after the rename. Seen with 2.49, 2.50, 2.53, 2.54 and 2.55, and not with 2.56.1.
- If a rename is staged and not committed, the page has the history of the old name.
- A commit on the page opens under the name that the file had in it.

### What a search costs

Measured on 2026-12-29 on two repositories made for it with `git fast-import`. Both have 5,000 commits and 202
renames. `cargo bench --bench latency -- <path> 3333`, 20 runs, 120 columns and 40 rows, load average 4 to 7, from
the key to the frame that has the matches:

| Action | 2,400 files, median | max | 20,000 files, median | max |
|---|---|---|---|---|
| the first letter, typed right after `/` | 53.7 ms | 55.3 ms | 63.9 ms | 66.3 ms |
| the first letter, after the read | 4.6 ms | 6.4 ms | 11.3 ms | 14.4 ms |
| each letter after it (60 letters) | 3.4 ms | 6.2 ms | 6.7 ms | 10.5 ms |
| `→` on the first file | 82.6 ms | 89.0 ms | 110.7 ms | 114.2 ms |

The first row is the time of git, and a pause makes git slower. After 0.3 seconds of rest, on 2,400 files and
without a pause between `/` and the letter, the median was 88 and 87 ms in two series of 25. One of the 50 took
longer than 100 ms, namely 130. The letter itself was on the screen within 5 ms. With 80 ms between the two keys
the matches took 7.8 ms, at most 12.2 (25 runs).

For this row `git log` starts beside `git for-each-ref` and does not wait for the commit of HEAD. Before that
the same two series had medians of 93 and 96 ms.

## The functions of a file

- A name comes from the syntax definitions that also color a diff, the last line from the indentation. A
  parser for each language would be a new dependency for each. Counting braces would lose every function
  below a missing one, and a file that is being worked on has those.
- The functions are those of the last commit, because `git log -L` counts lines there. While a file has
  changes, a function can be on another line on disk than the page says.
- A function inside another one is not listed. Its changes are changes of the outer one.
- The commits and the functions are asked for at the same time, and the page shows as soon as it has its
  commits. Functions that are not there yet are looked for in a thread of their own.
- As long as nobody knows whether there are functions, the page has the newest commits and, if there are
  more, the line `Loading…`. The row `all n commits ›` comes with the functions. Without functions the other
  commits follow instead. In both cases rows are only added below, so the selected row stays where it is.
  The other order, all commits first and then the cut, would take rows away from under the selection.
- `CHANGES` comes from the overview, which every refresh reads anyway. The page starts no program for it,
  and its row is always that of the first screen.
- If a path is deleted in the index and still there as an untracked file, the first screen has two rows for
  it. The page has one, that of the file on disk.
- Two functions of the same name have the same row but for the line. The selection finds its row by the name
  and by how many functions of that name are above it.
- `y` on a function copies `path:line`, as on a line of a diff.
- hiroen keeps the functions of each version of a file it has read, by the name git has for the content. A
  refresh then costs one more read of the tree and no search. A person who leaves a long file and opens it
  again waits for the search that is still running and does not start a second one.
- The search counts in the CPU time of a refresh that runs beside it, as the coloring of a diff does. By the
  rule of 100 times the CPU time, one of 0.4 s lets the next refresh wait 40 seconds. This follows from the
  code and was not measured. `r` reads at once.
- A long file is read in several parts at the same time. What a line is depends on all lines above it, but most
  functions leave behind what they found. So a part starts at a line without an indentation below an empty one, and
  the next parts are read as if the same things were open at the start of each, such as nothing or a namespace.
  From the first part that is not so they are read again. At first one part is read, then 4 and then 16 at once, and
  after a wrong guess one again.
- So the result is that of reading the lines one after the other. Both ways found the same functions in 1,088 source
  files (`.rs`, `.py`, `.go`, `.js`, `.ts`, `.tsx`, `.lua`, `.c`, `.h`, `.cc`, `.cpp`, `.hpp`).
- It costs more processor time than one core needs: 0.53 s and not 0.35 for 4,000 lines of Rust, and 0.87 s and not
  0.50 where a namespace starts and ends in the middle. One core is left free, or else a key takes up to 30 ms
  meanwhile. A file that is one long class has no place to start a part, and takes as long as on one core.
- In a file above 512 KiB hiroen looks for no functions. The time follows the amount of text. On one core this
  much took 0.8 s in Rust and 3.7 s in TypeScript, and has 10,000 lines or more.

### What the functions cost

Measured on 2027-01-02 on an Apple M2 with git 2.56.1, in two repositories made for it with `git
fast-import`. Both have 5,166 commits, 83 of them merges, and two Rust files with 502 and 100 commits.
`cargo bench --bench latency -- <path> <file> <function>`, 20 runs, 120 columns and 40 rows, load average 5
to 8, from the key to the frame that has the answer, median and max:

| | 2,400 files, 1,000 lines | 2,400 files, 8,000 lines | 20,000 files, 1,000 lines | 20,000 files, 8,000 lines |
|---|---|---|---|---|
| `→` on the file, to its commits | 96 and 98 ms | 89 and 94 ms | 98 and 117 ms | 90 and 97 ms |
| the same key, to its functions | 111 and 116 ms | 258 and 264 ms | 98 and 117 ms | 271 and 285 ms |
| `↓` between the two | 0.2 and 0.3 ms | 0.1 and 0.2 ms | 0.2 and 0.3 ms | 0.2 and 0.6 ms |
| `→` on a function, to its commits | 108 and 112 ms | 107 and 127 ms | 114 and 228 ms | 116 and 118 ms |
| `→` on its newest commit | 24 and 27 ms | 88 and 95 ms | 27 and 28 ms | 99 and 102 ms |

The day before, when one core read a file from its first line to its last, the functions of the 8,000 lines took 638
and 640 ms (median). Without the screen the search alone then took about 650 ms, and 222 ms in parts. After a
pause of 0.3 seconds the 1,000 lines took 110 ms in one piece and 68 in parts. Without the pause it was 64 ms in
one piece, so a processor that has rested is slower at first. A person who looks at a page before the next key
always meets it like that.

In the file of this test every function starts at the left margin, so it can be cut in many places. The language
matters too. On public sources 8,000 lines took one core 0.34 s in Go, 0.43 in Rust, 0.49 in Python, 0.86 in C++
and 1.9 in TypeScript (median of 5 runs).

The page of a function is the time of `git log -L`, which walks all commits. Alone it took 108 ms, at most 117
(100 runs). It runs twice at the same time, once for the list and once for the patches, and the patches add 5
ms. A function that was written in the middle of 8,000 lines and then got two other first lines and another
name took 131 ms, at most 219 (21 runs, answer alone). Where the first line of a function is not unique among
the lines that git follows, or lost, each commit takes 14 ms more. In a repository of 6,500 commits that made
2 of 64 functions slower than 200 ms. The slowest has two others of its name right above it: 414 ms, at most
460 (21 runs, answer alone). A merge that git has no patch for took 35 ms, at most 120 (11 runs, answer alone).

### How well they are found

On 2026-12-31, and on 2027-01-01 for TypeScript, against the parsers of Neovim (tree-sitter), on public
sources. "Also listed" are rows that the parser does not call a function: declarations without a body, macros,
and keys of a table that hold a function.

| Language | Functions | Found | Also listed | Same last line |
|---|---|---|---|---|
| Rust | 1952 | 100% | 279 | 99.1% |
| Python | 4380 | 100% | 0 | 100% |
| Lua | 1768 | 99.9% | 57 | 100% |
| Go | 1128 | 99.8% | 38 | 100% |
| TypeScript | 889 | 95.3% | 337 | 97.3% |
| JavaScript | 1086 | 92.5% | 109 | 100% |
| C | 343 | 99.4% | 144 | 100% |
| C++ (`.cpp`) | 1116 | 97.9% | 69 | 99.9% |
| C++ (`.cc`) | 413 | 50.1% | 2 | 99.0% |

What was missing in the samples: in Go functions with type parameters, in JavaScript methods with a `#` or a
computed name, in the `.cc` files the tests of a framework whose names are the arguments of a macro. Of the 42
in TypeScript 16 were a `constructor` and 5 had a computed name. 18 were inside a function that hiroen lists
and the parser does not call one, such as `const make = wrap(function* () {…})`. The `init` of a Swift type is
not listed either. Without indentation, as in some generated files, a function ends at its first line.

## The history of a function

- It comes from `git log -L`, which follows the lines of the last commit back, past renames of the file. A
  commit that only moved the function or changed its neighbor is not there.
- git follows lines and not names. So the history goes on past an earlier name of the function, and also past
  the commit that added it: if something else was in its place, git goes on with the commits about that. In
  three repositories this was so for 89 of 1,021 functions.
- hiroen ends the history with the commit that added the function, on each branch on its own. It goes from
  child to parent among the commits that git lists (`--parents`), and looks for the function in the lines that
  git follows there. If the child kept the first line, that is it. If not, it is the function that an open
  page would follow to the later one, by the rule below, with another first line or another name. If there is
  none, the child has added it. If that one is still there under its own name, the later one was split off
  from it and is new as well. Of several with one name, the old one goes on in the one that has most of its
  lines.
- Only those few lines are searched, read as if they stood where the function is now, or else a method would
  not be found as one. A search through each old version would take 0.06 s for every 1,000 lines. Where the
  first line has changed, both versions of the file are also compared line by line, which takes about 14 ms.
- git can lose the first lines of a function in a commit that rewrote them. Then hiroen looks for the one with
  the name above the lines that git follows.
- This was checked against a slow way that searches every version as a whole, with 680 functions of four
  repositories. Where the two differed and the code was read, the quick way was right.
- After a commit that changed a function together with its neighbors, such as a new indentation of the whole
  file, git follows all of them. hiroen finds the function among them, leaves out the commits that changed only
  another one, and cuts the diff to the function. In one repository of plugin lists this was so for 23 of 269
  commits.
- These cases remain:
  - The history ends where the function was moved from another place or another file, and where one commit
    renamed it and rewrote half of it or more.
  - If git takes the first line of a new function for that of another one with the same words, the history
    goes on with that of the other one.
  - Where git has lost lines of a function, older diffs show only a part of it. That was so for 41 of 1,369
    diffs. Commits that changed only the lost lines are missing.
  - A merge that changed only a neighbor can be in the list, and its diff says `No differences`. git has no
    patch for a merge here, so the list cannot know it.
  - The commit that added a function can show removed lines of what stood in its place, such as another
    function. They are a part of what the commit did there.
  - If the patch of the first commit alone is longer than 8 MiB, the list is that of git.
- One commit opens as the patch that `git log -L` has for it: the whole function, with what changed. In a
  long function the first change can be below the screen. On a screen of 24 lines that was so for 76 of
  1,062 diffs in three repositories. Then the diff opens with the first changed line selected
  and three lines of the function above it, as many as every other diff shows around a change. The change
  itself is below them and can be read at once. Only the first answer does this, so neither colors nor a
  refresh move the page later.
- `git log -L` lists a merge if the function in it differs from that of every parent, and prints no patch
  for it. hiroen then takes the patch of the merge against its first parent, as it does everywhere, and cuts
  it to the lines that the function had there. To find these it starts from the next newer commit that
  changed the function, because git says where the function was before that one. In a public C repository
  with 464 such merges, 461 showed the changed lines that git shows when the merge is made an ordinary
  commit.
- From 2.54 on, `git log -L` runs the text conversions of the configuration. The options that close this for
  every other patch close it here too, and the hostile repository of the tests has a function to show it.
- An open page has to find its function again after a new commit. A name is not enough, since two types can
  both have a `new`, and neither is the number among those of the same name: with another `new` above, the
  page would go over to a different function without a word. So the page remembers the version of the file
  in which it saw the function, and the lines there. In that version nothing else is on those lines. In a
  newer one hiroen looks for the function:
  1. If the name is there once in both versions, that is it.
  2. Otherwise the lines are followed through the difference of the two versions. The function they lead to
     is the one if it has the same name, or if it has more than half of the lines, which is a renaming.
  3. Otherwise it is gone. The page keeps its rows, and the footer says so until a refresh finds it again.
- One mistake is known: a short function that is deleted beside another one with much the same lines can
  lead to that one. In the 6,144 steps of this repository's own history it happened once, with a test of 7
  lines of which 4 were a common start.

## The history of the selected row

- `H` opens the pages that a search leads to, and adds none. What it does follows from the page, the page below
  it and the row, in one place (`src/history.rs`).
- A change that is not committed here, a result of a search and a function in its list are known without git. A
  file of a commit, of a branch or of another worktree can have another name in the last commit, and a line of a
  diff can be in a function that is elsewhere by now. For those hiroen asks git.
- The answer has the page and what it shows. With a question for the way and another one for the page, git would
  read the refs and the tree twice, which takes about 14 ms, and an empty page would show in between.
- Until the answer is there, the diff stays and takes keys. After 200 ms the footer says that hiroen is looking.
  A page that loads is shown after 60 ms elsewhere. Here it would flash and go away again whenever `H` has
  nowhere to lead.
- The page opens only while the row is selected on which `H` was pressed. `↓` in the meantime takes the question
  back, so nothing opens under the hands of a person who reads on, and `←` always leads back to that row.
- The footer names `H` only on a diff. There the hints take 67 of the 70 columns that a terminal of 80 has beside
  `100%`. On the first screen they would take 71, and on the other pages 78.

### The file

- If the last commit has a file of that name, it is that one. Otherwise hiroen asks for the last commit of HEAD that
  took the name away. If it renamed the file, the search goes on with the new name. If it deleted it, the page
  has the history up to there.
- This takes 26 ms for each rename in a repository of 5,000 commits. A walk over all renames took 76. To compare
  the two trees took 14, but it does not know a file again that was rewritten since.
- A merge can look as if it deleted a file that the other branch renamed and then wrote anew. Then hiroen asks for
  all commits that took the name away, and the rename counts.
- The commit can be on a branch or worktree that HEAD does not have, and the file can have got its name there. So
  if HEAD never had the name, hiroen tries the earlier ones. If HEAD had none of them, the footer says so.
- If a file was renamed and a new one was written under its old name, `H` on an older commit opens the new one.
  Its page lists that commit too. To tell them apart, each `H` on an older commit would have to walk the history
  once more. From the page of a file hiroen knows which one is meant.

### The line

- An added or an unchanged line counts in the new version, a removed one in the old version, because only there it
  is in a function. That function is then followed to the last commit by the rule for an open page.
- In a diff that is not committed, the last commit has the unchanged and the removed lines at their old numbers, so
  nothing has to be followed. An added line is only on disk.
- Between the diff and the key a commit can arrive, or the file can change. A line is believed only if its whole
  hunk stands at its numbers in the version that hiroen reads. The line alone is not enough, since many
  functions end with the same `}`. If the hunk is not there, `H` opens the page of the file. This is also what
  happens if a clean filter of git adds or removes lines.
- A function that the last commit does not have leads to the page of its file, and the footer names the function.

### What it costs to find a history

Measured on the same day, in the same repositories and in the same way, with
`cargo bench --bench latency -- <path> H <commit> <file>`, load average 5 to 8, median and max. In each run
hiroen has not searched the file before:

| From | | 2,400 files | 20,000 files |
|---|---|---|---|
| a change on disk, 1,000 lines | removed line | 194 and 209 ms | not measured |
| | added line | 190 and 204 ms | not measured |
| the newest commit, 1,000 lines | removed line | 188 and 200 ms | 204 and 446 ms |
| | added line | 166 and 173 ms | 177 and 352 ms |
| an older commit, 1,000 lines | removed line | 190 and 206 ms | not measured |
| | added line | 181 and 195 ms | not measured |
| the same, the file renamed since | removed line | 198 and 230 ms | 203 and 215 ms |
| | added line | 194 and 260 ms | 199 and 344 ms |
| the same, renamed twice since | removed line | 233 and 283 ms | 231 and 262 ms |
| | added line | 233 and 241 ms | 233 and 448 ms |
| a change on disk, 8,000 lines | removed line | 341 and 367 ms | not measured |
| | added line | 454 and 473 ms | not measured |
| the newest commit, 8,000 lines | removed line | 489 and 640 ms | 465 and 484 ms |
| | added line | 343 and 515 ms | 336 and 346 ms |
| the row of a file, same name | | 61 and 65 ms | 77 and 158 ms |
| the row of a file, renamed twice since | | 113 and 119 ms | 134 and 159 ms |
| the page of a function, to its file | | 57 and 61 ms | 73 and 151 ms |
| `↓` right after `H` | | 0.8 and 2.1 ms | 0.8 and 1.1 ms |

The goal is 200 ms. The page of a file is well within it. That of a function is at the edge of it with 1,000 lines,
and misses it with 8,000 lines and behind two renames.

The time of a line is that of the search and then that of `git log -L`, which needs the lines of the function and
takes about 90 ms. Two versions are searched unless the line is in the last commit as it is. Each rename adds
about 30 ms before the search of the last commit can start. To search the versions of a diff as soon as it opens
would hide most of this. It was left out, because everybody who opens a diff would pay for it, and the next refresh
would come later.

## Where hiroen differs from the HTML mock

- The hints and messages are in English, like the headings. In the mock they were Japanese.
- The hints name the list of keys and not `Tab`. The mock has no such list.
- The base branch opens its history, as `main` does in the mock. Any other branch opens its own page,
  the checked-out one too. In the mock the checked-out branch was always `main`.
- `↑` at the first row scrolls to the text above it. In the mock the start of a long commit message
  could not be reached.
- `y` on a commit copies the full SHA, not the short one, because the short one can become ambiguous.
- Refs are written `[main]`. A terminal has no thin box around a word.
- The selected line of a diff marks its line number and keeps its red or green background, instead of
  an outline.

## The copy goes through the terminal

`y` writes OSC 52. It starts no program, needs nothing from the operating system, and works over ssh.
The cost is that a terminal without OSC 52 ignores it without a word.

## The terminal is read without crossterm's event loop

`crossterm::event::read` spins when the terminal goes away. An early version that used it took 2.58 s of
CPU in 3 s after the pseudo terminal was closed with SIGHUP ignored (one run). It also keeps its parser private, so keys typed while the
terminal reports its colors would be lost. `src/terminal/input.rs` parses the keys instead, and a thread
blocks in `read`.

An escape that comes alone counts as the Escape key after 25 ms. One right behind other input waits
250 ms, because a busy machine can cut a run of held arrow keys anywhere, and hiroen would close.

`ratatui::Terminal` is not used either. When it is dropped after the terminal is gone it panics, and it
can start `tput` to learn the size. `Screen` keeps the last frame and writes the difference.

## Times on dotfiles

`just bench ~/dotfiles`, release build, 120 columns and 40 rows, 20 runs, from the key to the last byte of
the frame. The load average was 4 to 6 from other programs.

| Action | median | min | max |
|---|---|---|---|
| Open | 25.6 ms | 24.6 ms | 299 ms |
| `→` on the first change | 7.8 ms | 7.2 ms | 9.0 ms |
| `→` on the first commit | 8.1 ms | 8.0 ms | 54.5 ms |
| `←` | 0.2 ms | 0.2 ms | 7.9 ms |
| `↓` held at 60 keys a second, last key to screen (5 runs) | 0.7 ms | 0.6 ms | 1.2 ms |

Opening waits for git: one round to find the repository and one for the overview. The largest value
came in the first bench after a build. A second bench had a median of 25.9 ms and a largest value of
115 ms. The row for the held `↓` was measured again on 2026-12-27, after the bench was corrected to read
the frames as they arrive.

Left open for 60 seconds, three copies on dotfiles used 0.91%, 0.91% and 0.90% of one core each, git
included and without what starting costs. A script that counted the starts of git added a shell to each,
so the real share is a little lower. A copy on ketcher used 0.66% and refreshed once in that time after
the first read.

With only Apple's git 2.50.1 on `PATH`, which starts more slowly, opening took 51.8 ms and `→` 15.2 ms
(medians of 20). Idle for 31 seconds cost 1.07% in one run. The wait of 100 times the last cost keeps the
long-run share under 1%, but a short window can hold one refresh more than its share.
