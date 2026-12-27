# Implementation decisions

The contract for version 1 left some choices to the implementation. This file records each one,
its reason, and the measurement behind it where there is one.

All measurements were taken on 2026-12-26 on a MacBook Air (Apple M2, 8 cores, 24 GB), macOS 27.3,
git 2.56.1. "dotfiles" has 473 files, 1335 commits and 5 branches. "ketcher" has 20,677 files and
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

CPU time (user + system) of one refresh, median of 12 runs:

| Reads | dotfiles | ketcher |
|---|---|---|
| status, diff, refs, worktrees | 30 ms | 246 ms |
| the same plus log, commit count, ahead/behind | 61 ms | 322 ms |

At one refresh every 5 seconds, 61 ms is 1.2% of a core and 30 ms is 0.6%. The target is 1%. So the
second group runs only when HEAD or another ref differs from the last refresh.

The wait before the next refresh is the larger of 5 seconds and 100 times the CPU time of the last
one. On ketcher that is about 25 seconds.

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
  Finding one would need a comparison of patches, which version 1 does not do. A new branch without a
  commit of its own shows as merged too, because git cannot tell it from one that was fast-forwarded.

## Where hiroen differs from the HTML mock

- The hints and messages are in English, like the headings. In the mock they were Japanese.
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
| `↓` held at 60 keys a second, last key to screen (5 runs) | 0.2 ms | 0.2 ms | 0.3 ms |

Opening waits for git: one round to find the repository and one for the overview. The largest value
came in the first bench after a build. A second bench had a median of 25.9 ms and a largest value of
115 ms.

Left open for 60 seconds, three copies on dotfiles used 0.91%, 0.91% and 0.90% of one core each, git
included and without what starting costs. A script that counted the starts of git added a shell to each,
so the real share is a little lower. A copy on ketcher used 0.66% and refreshed once in that time after
the first read.

With only Apple's git 2.50.1 on `PATH`, which starts more slowly, opening took 51.8 ms and `→` 15.2 ms
(medians of 20). Idle for 31 seconds cost 1.07% in one run. The wait of 100 times the last cost keeps the
long-run share under 1%, but a short window can hold one refresh more than its share.
