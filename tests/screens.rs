//! Every page as the user sees it, driven through App alone.

mod by_hand;
#[path = "by_hand/session.rs"]
mod session;

use std::{collections::HashMap, ops::RangeInclusive, time::Duration};

use by_hand::*;
use hiroen::{
    app::{
        Action::{self, *},
        Effect, LoadId, Now,
    },
    git::GitError,
    keys::{Key, Keys},
    model::{
        Answer, ChangeKind, ChangedFile, Churn, Destination, DiffLine, DiffRange, DiffTarget,
        FileCommit, FileName, FunctionCommit, Head, Hunk, LineKind, Lineage, Origin, Overview,
        Patch, Query, RepoPath, SeenFunction, Standing, Syntax, SyntaxSpans, Worktree,
        WorktreeState,
    },
    theme::{Colors, Palette, Part, Theme, Tint},
    ui,
};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier, Style},
};
use session::Session;

/// The expected screen. "‖" stands for the space that pushes the rest of its line to the right
/// margin, and "───" for a rule.
fn screen(width: usize, text: &str) -> Vec<String> {
    let line = |line: &str| match line.split_once(" ‖ ") {
        Some((left, right)) => {
            let taken = hiroen::text::width(left) + hiroen::text::width(right);
            format!("{left}{}{right}", " ".repeat(width - 2 - taken))
        }
        None if line == "───" => "─".repeat(width),
        None => line.to_owned(),
    };
    text.lines().skip(1).map(line).collect()
}

fn assert_screen(actual: Vec<String>, expected: Vec<String>) {
    let difference = actual.iter().zip(&expected).position(|(a, b)| a != b);
    assert!(
        actual == expected,
        "line {difference:?} differs, {} lines instead of {}\n{}",
        actual.len(),
        expected.len(),
        actual.join("\n")
    );
}

#[test]
fn the_overview_shows_the_four_sections_in_the_order_of_the_mock() {
    let mut session = Session::open(World::new(), 100, 34);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles  main ↑1   6 files  +306 −31
───
  CHANGES 6
▎   M  .config/nix/pkgs/rex-explorer-float.patch ‖ +235 −17
    M● .config/nix/pkgs/rex-explorer.nix ‖ +2 −1
    M  .config/rex/explorer.lua ‖ +4 −1
    M  .config/rex/float.lua ‖ +37 −11
    M  docs/rex.md ‖ +7 −1
    +  .config/rex/git.lua ‖ +21 −0

  COMMITS 1335
    ● [main] perf(rex): cut the needless work behind ctrl+q g ‖ c710ad5   65m
    ● [origin/main] feat(rex): open DiffDeck on ctrl+q g outside a repository ‖ 9aeac56    2h
    ● refactor(rex): let other actions ask git and toggle DiffDeck ‖ 90c42bc    2h
    ● feat(rex): open Rex Explorer's Git view on ctrl+q g ‖ 5183bda    2h
    ● refactor(rex): move the float toggle out of diffdeck.lua ‖ 7f9ccd2    3h
    ● feat(skills): lead kenq with the research flow ‖ 84b38cc   20h
    ● fix(skills): make kenq raise one point at a time ‖ f292bff   20h
    ● docs(readme): describe kenq as a companion ‖ 3d92db6   20h
      all 1335 commits ›

  BRANCHES 5
    ● main  perf(rex): cut the needless work ‖ 65 minutes
      feat/copilot-native-lsp  feat(nvim): add :LspInfo ‖ merged  9 months
      remote-nix  fix: adjust ShellCheck severity ‖ merged  1 year, 2 months
      ebi  update ‖ ↑2 ↓522  1 year, 8 months
      wez  update ‖ ↑1 ↓571  2 years

  WORKTREES 3
    ● main  ~/dotfiles ‖ 6 changes  2h
      i12-yazi-float  ~/dotfiles/.bonsai/i12-yazi-float ‖ 3 changes  ↑2  4m
      i13-herdrex-trial  ~/dotfiles/.bonsai/i13-herdrex-trial ‖ clean  ↑5  26m
───
  ↑↓ select   → open   / search   ? keys   y copy   Esc close",
        ),
    );
}

#[test]
fn up_and_down_step_over_headings_and_blank_rows() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Down; 5]);
    assert!(session.selected().contains(".config/rex/git.lua"));
    session.press(Down);
    assert!(session.selected().contains("c710ad5"));
    session.press(Up);
    assert!(session.selected().contains(".config/rex/git.lua"));
}

#[test]
fn down_scrolls_one_row_ahead_of_the_selection_and_reaches_the_end() {
    let mut session = Session::open(World::new(), 100, 14);
    session.press_all([Down; 8]);
    let lines = session.lines();
    assert!(lines[10].starts_with('▎'), "{lines:#?}");
    assert!(
        lines[11].contains("5183bda"),
        "the next row shows: {lines:#?}"
    );
    session.press_all([Down; 30]);
    let lines = session.lines();
    assert!(
        lines[11].starts_with("▎     i13-herdrex-trial"),
        "{lines:#?}"
    );
    assert!(lines[13].ends_with("100%"), "{lines:#?}");
}

#[test]
fn a_page_moves_by_the_height_of_the_rows_less_two() {
    let mut session = Session::open(World::new(), 100, 14);
    // Ten rows are visible, so a page is eight items: six files and two commits.
    session.press(PageDown);
    assert!(session.selected().contains("90c42bc"));
    session.press(PageUp);
    assert!(session.selected().contains("rex-explorer-float.patch"));
    assert!(
        session.lines()[2].contains("CHANGES"),
        "the first heading is back"
    );
}

#[test]
fn last_shows_the_final_rows_and_first_returns_to_the_heading() {
    let mut session = Session::open(World::new(), 100, 14);
    session.press(Last);
    assert!(session.selected().contains("i13-herdrex-trial"));
    assert!(session.lines()[13].ends_with("100%"));
    session.press(First);
    assert!(session.selected().contains("rex-explorer-float.patch"));
    let lines = session.lines();
    assert!(lines[2].contains("CHANGES"));
    assert!(lines[13].ends_with("33%"), "10 of 30 rows: {lines:#?}");
}

#[test]
fn tab_goes_to_the_first_row_of_the_next_section_and_back() {
    let mut session = Session::open(World::new(), 100, 34);
    let mut starts = vec![];
    for action in [
        NextGroup,
        NextGroup,
        NextGroup,
        NextGroup,
        PreviousGroup,
        PreviousGroup,
    ] {
        session.press(action);
        starts.push(session.selected().chars().take(12).collect::<String>());
    }
    assert_eq!(
        starts,
        [
            "● [main] per",
            "● main  perf",
            "● main  ~/do",
            "● main  ~/do",
            "● main  perf",
            "● [main] per",
        ]
    );
}

#[test]
fn a_click_selects_and_a_second_click_opens() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Click { y: 5 });
    assert!(session.selected().contains("explorer.lua"));
    session.press(Click { y: 2 });
    assert!(
        session.selected().contains("explorer.lua"),
        "a heading cannot be selected"
    );
    session.press(Click { y: 0 });
    assert!(
        session.selected().contains("explorer.lua"),
        "nor can the header"
    );
    session.press(Click { y: 5 });
    assert!(session.lines()[0].starts_with("  dotfiles › .config/rex/explorer.lua"));
}

#[test]
fn a_diff_shows_line_numbers_markers_and_hunks() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([Down, Down, Down, Open]);
    let mut expected = screen(
        100,
        "
  dotfiles › .config/rex/float.lua   +3 −1
───
    @@ 9 fn paint(
▎    9   fn paint() {
    10 -     let width = 80;
    10 +     let width = 120;
    11       draw(width);

    @@ 40
    40   }
    41 + // end
    42 + // of file
",
    );
    expected.resize(28, String::new());
    expected.extend(screen(
        100,
        "
───
  ↑↓ select   → open   ← back   H history   ? keys   y copy   q close",
    ));
    assert_screen(session.lines(), expected);
}

#[test]
fn a_commit_shows_its_message_and_its_files() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([NextGroup, Open]);
    assert_screen(
        session.lines()[..13].to_vec(),
        screen(
            100,
            "
  dotfiles › COMMIT  c710ad5   mei  65m
───
    [main] perf(rex): cut the needless work behind ctrl+q g

    Each arrow key started four commands.

    The patch drops both.

  FILES 2  +44 −11
▎   M  .config/rex/float.lua ‖ +37 −11
    A  docs/rex.md ‖ +7 −0
",
        )
        .into_iter()
        .chain([String::new(), String::new()])
        .collect(),
    );
}

#[test]
fn a_merged_branch_says_so_and_shows_its_history() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([NextGroup, NextGroup, Down, Open]);
    assert_screen(
        session.lines()[..6].to_vec(),
        screen(
            100,
            "
  dotfiles › BRANCH  feat/copilot-native-lsp   merged into main
───
  ALREADY IN MAIN
▎   ● update ‖ a111111    1y
    ● add ebi.nvim ‖ b222222    1y

",
        ),
    );
}

#[test]
fn a_diverged_branch_shows_its_own_commits_and_the_sum_of_its_files() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([NextGroup, NextGroup, Down, Down, Down, Open]);
    assert_screen(
        session.lines()[..9].to_vec(),
        screen(
            100,
            "
  dotfiles › BRANCH  ebi   ↑2 ↓522  from main
───
  COMMITS ONLY HERE 2
▎   ● update ‖ a111111    1y
    ● add ebi.nvim ‖ b222222    1y

  CHANGED SINCE MAIN
    A  nvim/lua/plugins/ebi.lua ‖ +30 −0

",
        ),
    );
}

#[test]
fn the_base_branch_and_the_last_commit_row_open_a_history() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([NextGroup, NextGroup, Open]);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › COMMITS  main");
    assert!(lines[2].starts_with("▎   ● update"), "{lines:#?}");

    session.press_all([Back, Up, Open]);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › COMMITS  main");
    assert!(lines[2].starts_with("▎   ● commit number 0"), "{lines:#?}");
    assert!(lines[29].ends_with("43%"), "26 of 60 rows: {lines:#?}");
}

/// The screen of the contract.
#[test]
fn a_diverged_worktree_shows_its_changes_above_what_its_branch_shows() {
    let mut world = World::new();
    world.repository = "ryokan";
    world.overview.worktrees[2].path = "/home/mei/ryokan-tea".into();
    world.overview.worktrees[2].branch = Some("tea-corner".into());
    let mut session = Session::open(world, 70, 13);
    session.press_all([Last, Open]);
    assert_screen(
        session.lines(),
        screen(
            70,
            "
  ryokan › WORKTREE  tea-corner   ↑2 ↓2  from main   ~/ryokan-tea
───
  CHANGES 1
▎   M  src/tea.rs ‖ +1 −0

  COMMITS ONLY HERE 2
    ● feat(tea): choose the leaves ‖ 07d7601   18h
    ● feat(tea): set out two cups ‖ 1ffd124    3d

  CHANGED SINCE MAIN
    A  src/tea.rs ‖ +2 −0
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
}

#[test]
fn a_narrow_terminal_cuts_the_path_of_a_worktree_and_not_where_it_stands() {
    for (standing, note) in [
        (diverged(9, 4), "↑9 ↓4  from main"),
        (Standing::Merged, "merged into main"),
    ] {
        let mut world = World::new();
        world.repository = "hotaru";
        let worktree = &mut world.overview.worktrees[2];
        worktree.path = "/home/mei/Documents/hotaru/.bonsai/feature-auto-hide-on-capture".into();
        worktree.branch = Some("feature/auto-hide-on-capture".into());
        world.lineage.standing = standing;
        let mut session = Session::open(world, 80, 13);
        session.press_all([Last, Open]);
        let whole = format!(
            "  hotaru › WORKTREE  feature/auto-hide-on-capture   {note}   \
             ~/Documents/hotaru/.bonsai/feature-auto-hide-on-capture"
        );
        let shown = session.lines().swap_remove(0);
        assert!(shown.contains(&format!("{note}   ~/")), "{shown}");
        let cut = shown.strip_suffix('…');
        assert!(cut.is_some_and(|cut| whole.starts_with(cut)), "{shown}");
    }
}

/// The lineage of a worktree that adds nothing to the base.
fn in_the_base(standing: Standing) -> Lineage {
    Lineage {
        standing,
        since_base: None,
        ..lineage()
    }
}

#[test]
fn a_merged_worktree_says_so_and_shows_its_history_below_its_changes() {
    let mut world = World::new();
    world.lineage = in_the_base(Standing::Merged);
    let mut session = Session::open(world, 100, 10);
    session.press_all([Last, Up, Open]);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles › WORKTREE  i12-yazi-float   merged into main   ~/dotfiles/.bonsai/i12-yazi-float
───
  CHANGES 1
▎   M  src/tea.rs ‖ +1 −0

  ALREADY IN MAIN
    ● feat(tea): choose the leaves ‖ 07d7601   18h
    ● feat(tea): set out two cups ‖ 1ffd124    3d
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
}

#[test]
fn the_worktree_of_the_base_has_a_heading_above_its_history() {
    let mut world = World::new();
    world.lineage = in_the_base(Standing::Base);
    let worktrees = &mut world.overview.worktrees;
    worktrees.swap(0, 1);
    worktrees[0].current = true;
    worktrees[1].current = false;
    let mut session = Session::open(world, 100, 10);
    session.press_all([Last, Up, Open]);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles › WORKTREE  main   ~/dotfiles
───
  CHANGES 1
▎   M  src/tea.rs ‖ +1 −0

  COMMITS 2
    ● feat(tea): choose the leaves ‖ 07d7601   18h
    ● feat(tea): set out two cups ‖ 1ffd124    3d
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
    session.press(NextGroup);
    assert!(session.selected().contains("choose the leaves"));
}

#[test]
fn the_worktree_hiroen_was_opened_in_opens_like_any_other() {
    let mut world = World::new();
    world.overview.worktrees[0].branch = Some("tea-corner".into());
    let mut session = Session::open(world, 100, 34);
    session.press_all([NextGroup, NextGroup, NextGroup]);
    assert!(session.selected().starts_with("● tea-corner  ~/dotfiles"));
    session.press(Open);
    session.resize(100, 18);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles › WORKTREE  tea-corner   ↑2 ↓2  from main   ~/dotfiles
───
  CHANGES 6
▎   M  .config/nix/pkgs/rex-explorer-float.patch ‖ +235 −17
    M● .config/nix/pkgs/rex-explorer.nix ‖ +2 −1
    M  .config/rex/explorer.lua ‖ +4 −1
    M  .config/rex/float.lua ‖ +37 −11
    M  docs/rex.md ‖ +7 −1
    +  .config/rex/git.lua ‖ +21 −0

  COMMITS ONLY HERE 2
    ● feat(tea): choose the leaves ‖ 07d7601   18h
    ● feat(tea): set out two cups ‖ 1ffd124    3d

  CHANGED SINCE MAIN
    A  src/tea.rs ‖ +2 −0
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
}

#[test]
fn a_detached_worktree_is_called_so_and_shows_what_led_to_its_commit() {
    let mut world = World::new();
    world.overview.worktrees[2].branch = None;
    let mut session = Session::open(world, 100, 13);
    session.press_all([Last, Open]);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles › WORKTREE  detached   ↑2 ↓2  from main   ~/dotfiles/.bonsai/i13-herdrex-trial
───
  CHANGES 1
▎   M  src/tea.rs ‖ +1 −0

  COMMITS ONLY HERE 2
    ● feat(tea): choose the leaves ‖ 07d7601   18h
    ● feat(tea): set out two cups ‖ 1ffd124    3d

  CHANGED SINCE MAIN
    A  src/tea.rs ‖ +2 −0
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
}

#[test]
fn a_worktree_without_changes_keeps_the_heading_and_selects_its_last_commit() {
    let mut world = World::new();
    world.elsewhere = vec![];
    let mut session = Session::open(world, 100, 12);
    session.press_all([Last, Open]);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles › WORKTREE  i13-herdrex-trial   ↑2 ↓2  from main   ~/dotfiles/.bonsai/i13-herdrex-trial
───
  CHANGES 0

  COMMITS ONLY HERE 2
▎   ● feat(tea): choose the leaves ‖ 07d7601   18h
    ● feat(tea): set out two cups ‖ 1ffd124    3d

  CHANGED SINCE MAIN
    A  src/tea.rs ‖ +2 −0
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
}

#[test]
fn a_worktree_whose_folder_is_gone_does_not_open_and_says_why() {
    let mut world = World::new();
    world.overview.worktrees[2].state = WorktreeState::Missing;
    let mut session = Session::open(world, 100, 34);
    session.press(Last);
    let mut expected = session.lines();
    session.press(Open);
    expected[33] =
        "  The folder or its .git file is gone: ~/dotfiles/.bonsai/i13-herdrex-trial".into();
    assert_screen(session.lines(), expected);
}

#[test]
fn why_a_worktree_does_not_open_is_not_said_below_the_next_page() {
    let mut world = World::new();
    world.overview.worktrees[2].state = WorktreeState::Failed("index file corrupt".into());
    let mut session = Session::open(world, 100, 34);
    session.press_all([Last, Open]);
    assert_eq!(session.lines()[33], "  index file corrupt");
    session.press_all([Up, Open]);
    let lines = session.lines();
    assert!(lines[0].contains("WORKTREE  i12-yazi-float"), "{lines:#?}");
    assert!(lines[33].starts_with("  ↑↓ select"), "{lines:#?}");
}

#[test]
fn a_worktree_git_could_not_read_does_not_open_and_says_on_one_line_what_git_said() {
    let mut world = World::new();
    let reason = "git status: error: bad signature\nfatal: index file corrupt";
    world.overview.worktrees[2].state = WorktreeState::Failed(reason.into());
    let mut session = Session::open(world, 100, 34);
    session.press(Last);
    let mut expected = session.lines();
    session.press(Open);
    expected[33] = "  git status: error: bad signature fatal: index file corrupt".into();
    assert_screen(session.lines(), expected);
}

#[test]
fn a_worktree_that_loads_slowly_shows_its_name_and_its_path() {
    let mut session = Session::open(World::new(), 100, 34);
    session.hold = true;
    session.press_all([Last, Open]);
    session.elapsed = Duration::from_millis(60);
    let lines = session.lines();
    assert_eq!(
        lines[0],
        "  dotfiles › WORKTREE  i13-herdrex-trial   ~/dotfiles/.bonsai/i13-herdrex-trial"
    );
    assert_eq!(lines[2], "    Loading…");
}

#[test]
fn a_worktree_that_disappears_while_it_is_open_keeps_its_rows_and_says_what_git_said() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open]);
    let mut expected = session.lines();
    session.world.overview.worktrees[2].state = WorktreeState::Missing;
    session.refresh();
    expected[33] = "  git status: fatal: cannot change to \
         '/home/mei/dotfiles/.bonsai/i13-herdrex-trial': No such file"
        .into();
    assert_screen(session.lines(), expected);

    session.press(Back);
    assert!(session.selected().ends_with("  missing"));
}

/// The rows of `src/tea.rs` in CHANGES and in CHANGED SINCE MAIN.
#[test]
fn a_path_that_is_committed_and_changed_again_is_two_things() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open]);
    let changed = DiffRange::Uncommitted {
        work_tree: "/home/mei/dotfiles/.bonsai/i13-herdrex-trial".into(),
    };
    let committed = DiffRange::Between {
        old: sha("cafe"),
        new: sha("b"),
    };
    for (tabs, row, range, inside, elsewhere, tip) in [
        (0, "M  src/tea.rs", changed, "120;", "cups", sha("a")),
        (2, "A  src/tea.rs", committed, "cups", "120;", sha("b")),
    ] {
        session.press(First);
        session.press_all(vec![NextGroup; tabs]);
        let pressed = session.selected();
        assert!(pressed.starts_with(row), "{pressed}");
        // A new commit moves the tip, and the row still stands for the same file.
        session.world.lineage.since_base.as_mut().unwrap().tip = tip;
        session.refresh();
        assert_eq!(session.selected(), pressed, "after a refresh");

        session.hold = true;
        session.press(Open);
        let target = DiffTarget {
            path: RepoPath::new("src/tea.rs"),
            old_path: None,
            range,
        };
        assert_eq!(session.held[0].1, Query::Diff(target));
        session.hold = false;
        session.answer_held();
        let lines = session.lines().join("\n");
        assert!(
            lines.contains(inside) && !lines.contains(elsewhere),
            "{lines}"
        );
        session.press(Back);
        assert_eq!(session.selected(), pressed, "after going back");
    }
}

#[test]
fn copy_on_a_worktree_takes_the_path_inside_it_and_the_whole_name_of_a_commit() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open]);
    let mut copied = vec![];
    for _ in 0..3 {
        copied.extend(session.press(Copy));
        session.press(NextGroup);
    }
    let commit = sha("07d7601");
    let expected = ["src/tea.rs", commit.as_str(), "src/tea.rs"];
    assert_eq!(copied, expected.map(|text| Effect::Copy(text.into())));
}

#[test]
fn copy_takes_the_path_the_line_the_commit_and_the_branch() {
    let mut session = Session::open(World::new(), 100, 34);
    let copy = |session: &mut Session| match session.press(Copy).as_slice() {
        [Effect::Copy(text)] => text.clone(),
        other => panic!("copied nothing: {other:?}"),
    };
    assert_eq!(
        copy(&mut session),
        ".config/nix/pkgs/rex-explorer-float.patch"
    );
    assert_eq!(
        session.lines()[33],
        "  Copied .config/nix/pkgs/rex-explorer-float.patch"
    );
    session.press(NextGroup);
    assert_eq!(copy(&mut session), sha("c710ad5").as_str());
    session.press(NextGroup);
    assert_eq!(copy(&mut session), "main");
    session.press(NextGroup);
    assert_eq!(copy(&mut session), "/home/mei/dotfiles");
    session.press_all([First, Open, Down]);
    assert_eq!(
        copy(&mut session),
        ".config/nix/pkgs/rex-explorer-float.patch:10",
        "a removed line leads to the next line that still exists"
    );
}

#[test]
fn the_toast_leaves_after_a_while() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Copy);
    let until = session.app.deadline(session.now()).expect("a deadline");
    assert_eq!(until - session.start, Duration::from_millis(1800));
    session.elapsed = until - session.start;
    assert!(session.lines()[33].starts_with("  ↑↓ select"));
    assert_eq!(session.app.deadline(session.now()), None);
}

#[test]
fn leave_goes_back_and_quits_only_on_the_overview() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Open);
    assert_eq!(session.press(Leave), []);
    assert!(session.lines()[2].contains("CHANGES"));
    assert_eq!(
        session.press(Back),
        [],
        "left does nothing on the first page"
    );
    assert_eq!(session.press(Leave), [Effect::Quit]);
}

#[test]
fn a_refresh_keeps_the_same_thing_selected_at_the_same_height() {
    let mut session = Session::open(World::new(), 100, 14);
    session.press_all([Down; 12]);
    session.press_all([Up; 4]);
    let before = session.lines();
    let new = file("a-new-file", ChangeKind::Modified, 1, 1);
    session.world.overview.changes.insert(0, new);
    session.refresh();
    let after = session.lines();
    assert!(after[6].starts_with('▎'), "{after:#?}");
    assert_eq!(before[2..12], after[2..12], "nothing moves on the screen");
}

#[test]
fn a_refresh_at_the_top_shows_a_new_first_row() {
    let mut session = Session::open(World::new(), 100, 14);
    let new = file("a-new-file", ChangeKind::Modified, 1, 1);
    session.world.overview.changes.insert(0, new);
    session.refresh();
    let lines = session.lines();
    assert_eq!(lines[2], "  CHANGES 7");
    assert!(lines[4].starts_with("▎   M  .config/nix/pkgs/rex-explorer-float.patch"));
}

#[test]
fn when_the_selected_thing_is_gone_the_nearest_row_takes_its_place() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Down; 2]);
    session.world.overview.changes.remove(2);
    session.refresh();
    assert!(
        session.selected().contains("float.lua"),
        "the row that moved up"
    );

    session.press_all([Down; 2]);
    assert!(session.selected().contains("git.lua"));
    session.world.overview.changes.pop();
    session.refresh();
    assert!(
        session.selected().contains("docs/rex.md"),
        "the last row of the section"
    );
}

#[test]
fn a_path_that_is_deleted_and_untracked_is_two_things() {
    let mut world = World::new();
    world.overview.changes = vec![
        file("same", ChangeKind::Deleted, 0, 4),
        file("same", ChangeKind::Untracked, 4, 0),
    ];
    let mut session = Session::open(world, 100, 34);
    session.press(Down);
    assert!(session.selected().starts_with("+  same"));
    session.refresh();
    assert!(session.selected().starts_with("+  same"));
}

#[test]
fn left_returns_to_the_row_it_came_from_also_after_rows_were_inserted_above() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([NextGroup, Down, Down, Open]);
    session
        .world
        .overview
        .changes
        .insert(0, file("new", ChangeKind::Untracked, 1, 0));
    session.refresh();
    session.press(Back);
    assert!(session.selected().contains("90c42bc"));
}

#[test]
fn a_diff_line_stays_selected_when_lines_are_added_above_it() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([Open, Last]);
    assert!(session.selected().contains("// of file"));
    let added = line(LineKind::Added, 9, 9, "use std::fmt;");
    session.world.patch.hunks[0].lines.insert(0, added);
    for hunk in &mut session.world.patch.hunks {
        for line in hunk.lines.iter_mut().skip(1) {
            line.new += 1;
        }
    }
    session.refresh();
    assert!(session.selected().contains("// of file"));
    assert!(
        session.lines()[0].ends_with("+4 −1"),
        "the header counts again"
    );
}

#[test]
fn a_history_follows_the_branch_that_is_checked_out() {
    let mut session = Session::open(World::new(), 100, 30);
    session.press_all([NextGroup, NextGroup, Up, Open]);
    session.world.overview.head = Head::Detached {
        short: "c710ad5".into(),
    };
    session.refresh();
    assert_eq!(session.lines()[0], "  dotfiles › COMMITS  c710ad5");
}

#[test]
fn a_page_that_loads_slowly_shows_after_60_ms() {
    let mut session = Session::open(World::new(), 100, 34);
    let overview = session.lines();
    session.hold = true;
    session.press(Open);
    assert_eq!(session.lines(), overview, "the old page stays for a moment");
    assert_eq!(
        session.app.deadline(session.now()),
        Some(session.start + Duration::from_millis(60))
    );
    session.elapsed = Duration::from_millis(60);
    let lines = session.lines();
    assert!(lines[0].starts_with("  dotfiles › .config/nix/pkgs/rex-explorer-float.patch"));
    assert_eq!(lines[2], "    Loading…");
    session.answer_held();
    assert!(session.lines()[2].starts_with("    @@ 9"));
}

#[test]
fn left_on_a_loading_page_goes_back_and_its_late_answer_is_dropped() {
    let mut session = Session::open(World::new(), 100, 34);
    let overview = session.lines();
    session.hold = true;
    session.press(Open);
    let load = session.held[0].0;
    assert!(session.app.wants(load));
    session.press(Back);
    assert!(!session.app.wants(load));
    session.answer_held();
    session.elapsed = Duration::from_secs(1);
    assert_eq!(session.lines(), overview);
}

#[test]
fn the_first_frames_are_quiet_until_the_overview_is_there() {
    let world = World::new();
    let mut session = Session::closed(world, 100, 34);
    session.hold = true;
    session.refresh();
    assert_eq!(session.lines()[2], "");
    session.elapsed = Duration::from_millis(60);
    assert_eq!(session.lines()[2], "    Loading…");
    session.answer_held();
    assert_eq!(session.lines()[2], "  CHANGES 6");
}

fn failure() -> GitError {
    GitError::Failed {
        command: "status".into(),
        message: "fatal: bad index\nfatal: \u{1b}[31mgiving up".into(),
    }
}

#[test]
fn a_page_that_never_loaded_shows_the_error_and_loads_on_the_next_refresh() {
    let mut world = World::new();
    world.failure = Some(failure());
    let mut session = Session::open(world, 100, 34);
    let lines = session.lines();
    assert_eq!(lines[2], "    git status: fatal: bad index");
    assert_eq!(lines[3], "    fatal: ␛[31mgiving up");
    assert!(
        lines[33].starts_with("  ↑↓ select"),
        "the error is not said twice"
    );
    session.world.failure = None;
    session.refresh();
    assert_eq!(session.lines()[2], "  CHANGES 6");
    assert!(session.selected().contains("rex-explorer-float.patch"));
}

#[test]
fn a_failed_commit_page_is_asked_again_although_a_commit_never_changes() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(NextGroup);
    session.world.failure = Some(failure());
    session.press(Open);
    assert_eq!(session.lines()[2], "    git status: fatal: bad index");
    session.world.failure = None;
    session.refresh();
    assert!(session.lines()[2].contains("cut the needless work"));
}

#[test]
fn a_failed_refresh_keeps_the_rows_and_explains_itself_until_one_works() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Down);
    let before = session.lines();
    session.world.failure = Some(failure());
    session.press(Refresh);
    let lines = session.lines();
    assert_eq!(lines[..33], before[..33]);
    assert_eq!(
        lines[33],
        "  git status: fatal: bad index fatal: ␛[31mgiving up"
    );
    assert_eq!(session.style_at("git status").fg, Some(Color::Indexed(1)));
    session.elapsed = Duration::from_secs(60);
    assert_eq!(session.lines()[33], lines[33], "it does not time out");
    session.world.failure = None;
    session.refresh();
    assert_eq!(session.lines(), before);
}

#[test]
fn refresh_says_when_it_is_done_and_not_before() {
    let mut session = Session::open(World::new(), 100, 34);
    session.hold = true;
    session.press(Refresh);
    assert!(session.lines()[33].starts_with("  ↑↓ select"));
    session.answer_held();
    assert_eq!(session.lines()[33], "  Refreshed");
    session.elapsed = Duration::from_secs(2);
    session.refresh();
    session.answer_held();
    assert!(
        session.lines()[33].starts_with("  ↑↓ select"),
        "the timer says nothing"
    );
}

#[test]
fn a_refresh_never_overlaps_another_but_r_is_not_lost() {
    let mut session = Session::open(World::new(), 100, 34);
    session.hold = true;
    session.refresh();
    assert_eq!(session.held.len(), 1);
    session.press_all([Refresh, Refresh]);
    session.refresh();
    assert_eq!(session.held.len(), 1, "one refresh at a time");
    session.answer_held();
    assert_eq!(session.held.len(), 1, "r asked for something newer");
    session.answer_held();
    assert_eq!(session.lines()[33], "  Refreshed");
    assert!(!session.app.is_refreshing());
}

#[test]
fn a_refresh_ends_even_if_its_page_was_closed() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Open);
    session.hold = true;
    session.refresh();
    assert_eq!(session.held.len(), 2, "the overview and the diff");
    session.press(Back);
    session.answer_held();
    assert!(!session.app.is_refreshing());
}

/// The selected row is on the last line of the screen, and the new one comes below it.
#[test]
fn a_refresh_brings_the_row_into_sight_that_is_new_below_the_selected_one() {
    let mut session = Session::open(World::new(), 100, 14);
    session.press(Last);
    assert!(session.lines()[11].starts_with("▎     i13-herdrex-trial"));
    let new = worktree("/home/mei/dotfiles/.bonsai/i14-new", "i14-new", 0, 1, DAY);
    session.world.overview.worktrees.push(new);
    session.refresh();
    let lines = session.lines();
    assert!(
        lines[10].starts_with("▎     i13-herdrex-trial"),
        "{lines:#?}"
    );
    assert!(lines[11].starts_with("      i14-new"), "{lines:#?}");
}

#[test]
fn a_refresh_reloads_only_pages_whose_answer_can_change() {
    // The way to each page, and how many of its answers can be others the next time.
    let ways: [(Way, usize); 17] = [
        (("", &[Open]), 1),
        (("", &[Down, Down, Down, Down, Down, Open]), 1),
        (("", &[NextGroup, NextGroup, Up, Open]), 1),
        (("", &[NextGroup, NextGroup, Down, Open]), 1),
        (("", &[NextGroup, Open]), 0),
        (("", &[NextGroup, Open, Open]), 0),
        (
            (
                "",
                &[
                    NextGroup, NextGroup, Down, Down, Down, Open, NextGroup, Open,
                ],
            ),
            0,
        ),
        (("", &[Last, Open]), 1),
        (("", &[Last, Open, Open]), 1),
        (("", &[Last, Open, NextGroup, NextGroup, Open]), 0),
        (("float.lua", &[Open]), 2),
        (("float.lua", &[Open, NextGroup, Open]), 0),
        (("float.lua", ALL_COMMITS_OF_A_FILE), 1),
        (("float.lua", A_FUNCTION), 1),
        (("float.lua", A_COMMIT_OF_A_FUNCTION), 0),
        // A function, and then its file.
        (("", &[NextGroup, Open, Open, History]), 1),
        (("", &[NextGroup, Open, Open, History, History]), 2),
    ];
    for (way, can_change) in ways {
        let mut session = open_page(way, 100, 34);
        session.hold = true;
        session.refresh();
        let asked = session.held.iter().map(|(_, query)| query);
        let others = asked.filter(|query| **query != Query::Overview).count();
        assert_eq!(others, can_change, "{way:?}");
    }
}

const EVERY_ACTION: [Action; 19] = [
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    NextGroup,
    PreviousGroup,
    Open,
    History,
    Back,
    Leave,
    Quit,
    Copy,
    Refresh,
    Search,
    Help,
    Click { y: 4 },
    Click { y: 90 },
];

/// A way from the overview to a page: what is typed into a search, if anything, and then the keys.
type Way = (&'static str, &'static [Action]);

/// The way to one page of each kind, and to the list of keys over one.
const EVERY_PAGE: [Way; 18] = [
    ("", &[]),
    ("", &[Open]),
    ("", &[NextGroup, Open]),
    ("", &[NextGroup, Open, Open]),
    ("", &[NextGroup, NextGroup, Up, Open]),
    ("", &[NextGroup, NextGroup, Open]),
    ("", &[NextGroup, NextGroup, Down, Open]),
    ("", &[NextGroup, NextGroup, Down, Down, Down, Open]),
    (
        "",
        &[NextGroup, NextGroup, Down, Down, Down, Open, Last, Open],
    ),
    ("", &[Last, Open]),
    ("", &[Last, Open, Open]),
    ("", &[Last, Open, Last, Open]),
    ("", &[Open, Help]),
    ("float.lua", &[Open]),
    ("float.lua", &[Open, Open]),
    ("float.lua", ALL_COMMITS_OF_A_FILE),
    ("float.lua", A_FUNCTION),
    ("float.lua", A_COMMIT_OF_A_FUNCTION),
];

const ALL_COMMITS_OF_A_FILE: &[Action] = &[Open, NextGroup, NextGroup, Up, Open];
const A_FUNCTION: &[Action] = &[Open, NextGroup, NextGroup, Down, Open];
const A_COMMIT_OF_A_FUNCTION: &[Action] = &[Open, NextGroup, NextGroup, Down, Open, Down, Open];

/// A page of a repository whose files have functions.
fn open_page((text, actions): Way, width: u16, height: u16) -> Session {
    let mut session = Session::open(with_functions(12), width, height);
    if !text.is_empty() {
        search(&mut session, text);
    }
    session.press_all(actions.iter().copied());
    session
}

/// The tests over all pages would pass on the wrong ones as well.
#[test]
fn the_ways_lead_to_the_pages_of_a_file() {
    let headers = EVERY_PAGE[13..].iter().map(|way| {
        let header = open_page(*way, 100, 30).lines().swap_remove(0);
        header.trim_start_matches("  dotfiles › ").to_owned()
    });
    let expected = [
        ".config/rex/float.lua",
        ".config/rex/float.lua   +3 −1",
        "COMMITS  .config/rex/float.lua",
        "FUNCTION  toggle   line 35   .config/rex/float.lua",
        ".config/rex/float.lua   +3 −1",
    ];
    assert_eq!(headers.collect::<Vec<_>>(), expected);
}

#[test]
fn every_action_works_on_every_page_at_every_size() {
    for (width, height) in [
        (100, 30),
        (20, 3),
        (20, 10),
        (100, 1),
        (3, 5),
        (1, 1),
        (0, 0),
    ] {
        for way in EVERY_PAGE {
            for first in EVERY_ACTION {
                let mut session = open_page(way, width, height);
                session.draw();
                session.press(first);
                session.draw();
                for second in EVERY_ACTION {
                    session.press(second);
                    session.draw();
                }
            }
        }
    }
}

#[test]
fn keys_that_only_move_or_copy_never_ask_git() {
    let quiet = [
        Up,
        Down,
        PageUp,
        PageDown,
        First,
        Last,
        NextGroup,
        PreviousGroup,
        Copy,
        Help,
        Back,
    ];
    for way in EVERY_PAGE {
        let mut session = open_page(way, 100, 30);
        session.hold = true;
        session.press_all(quiet);
        assert!(session.held.is_empty(), "{way:?} asked {:?}", session.held);
    }
}

#[test]
fn a_smaller_window_keeps_the_selection_in_sight() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Down; 9]);
    session.resize(40, 9);
    assert!(session.selected().contains("5183bda"));
    session.resize(20, 3);
    assert_eq!(
        session.selected(),
        "…  5183bda    2h",
        "one row is left for it"
    );
}

#[test]
fn japanese_names_keep_the_right_column_aligned() {
    let mut world = World::new();
    world.overview.changes = vec![
        file("docs/広縁の使い方.md", ChangeKind::Modified, 1, 1),
        file("ﾌﾟﾛｸﾞﾗﾑ/が\u{3099}👨‍👩‍👧.txt", ChangeKind::Modified, 2, 2),
        file(&"長い名前".repeat(30), ChangeKind::Modified, 3, 3),
        file("plain.md", ChangeKind::Modified, 4, 4),
    ];
    world.overview.recent[0].subject = "feat: 広縁で日本語の件名を".repeat(5);
    let mut session = Session::open(world, 80, 40);
    session.draw();
    let buffer = session.terminal.backend().buffer();
    let last_cell = |y: u16| (0..80).rev().find(|x| buffer[(*x, y)].symbol() != " ");
    for y in (3..=6).chain(9..=16) {
        assert_eq!(last_cell(y), Some(77), "line {y}");
    }
    for (y, digit) in (3..=6).zip(["1", "2", "3", "4"]) {
        assert_eq!(buffer[(74, y)].symbol(), digit, "line {y}");
        assert_eq!(buffer[(77, y)].symbol(), digit, "line {y}");
    }
    let lines = session.lines();
    assert!(
        lines[5].ends_with("長い名前長い名…   +3 −3"),
        "cut between characters: {}",
        lines[5]
    );
}

#[test]
fn a_narrow_window_cuts_the_left_side_first() {
    let mut session = Session::open(World::new(), 30, 34);
    let lines = session.lines();
    assert_eq!(lines[3], "▎   M  .config/ni…  +235 −17");
    assert_eq!(lines[11], "    ● [main]…  c710ad5   65m");
}

#[test]
fn a_hostile_name_reaches_the_screen_as_visible_signs() {
    let hostile = "a\u{1b}]52;c;ZXZpbA==\u{7}\u{9b}31m\n\u{202e}txt.exe";
    let mut world = World::new();
    world.overview.changes = vec![file(hostile, ChangeKind::Untracked, 1, 0)];
    world.overview.branches[1].name = hostile.into();
    world.overview.branches[1].subject = hostile.into();
    world.overview.recent[0].subject = hostile.into();
    world.patch.hunks[0].context = hostile.into();
    world.patch.hunks[0].lines[0].text = hostile.into();
    world.patch.notes = vec![hostile.into()];
    let visible = "a␛]52;c;ZXZpbA==␇\u{fffd}31m␊\u{fffd}txt.exe";

    let mut session = Session::open(world, 100, 34);
    let mut screens = vec![session.lines()];
    session.press(Copy);
    screens.push(session.lines());
    assert!(
        screens[1][33].contains(visible),
        "the toast: {:?}",
        screens[1][33]
    );
    session.press(Open);
    screens.push(session.lines());
    assert!(
        screens[2][0].contains(visible),
        "the header: {:?}",
        screens[2][0]
    );
    assert!(
        screens[2][2].contains(visible),
        "the note: {:?}",
        screens[2][2]
    );
    for line in screens.iter().flatten() {
        let raw = line.chars().find(|c| c.is_control() || *c == '\u{202e}');
        assert_eq!(raw, None, "{line:?}");
    }
}

#[test]
fn a_repository_without_a_commit_keeps_its_four_headings() {
    let world = World {
        overview: Overview {
            work_tree: "/srv/new".into(),
            head: Head::Branch {
                name: "main".into(),
                upstream: None,
            },
            changes: vec![],
            commit_total: 0,
            recent: vec![],
            branches: vec![],
            worktrees: vec![Worktree {
                path: "/srv/new".into(),
                branch: Some("main".into()),
                current: true,
                state: WorktreeState::Ready {
                    changes: 0,
                    divergence: None,
                    time: None,
                },
            }],
        },
        ..World::new()
    };
    let mut session = Session::open(world, 60, 14);
    assert_screen(
        session.lines()[..11].to_vec(),
        screen(
            60,
            "
  dotfiles  main   0 files  +0 −0
───
  CHANGES 0

  COMMITS 0

  BRANCHES 0

  WORKTREES 1
▎   ● main  /srv/new ‖ clean
",
        )
        .into_iter()
        .chain([String::new()])
        .collect(),
    );
}

#[test]
fn a_branch_without_a_base_shows_its_commits_and_no_standing() {
    let mut world = World::new();
    for branch in &mut world.overview.branches {
        branch.standing = Standing::NoBase;
    }
    let mut session = Session::open(world, 100, 34);
    let merged = session.lines()[23].clone();
    assert!(
        merged.ends_with("9 months") && !merged.contains("merged"),
        "{merged}"
    );
    session.press_all([NextGroup, NextGroup, Open]);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › BRANCH  main");
    assert_eq!(lines[2], "  COMMITS 2");
}

#[test]
fn a_patch_without_lines_says_what_it_is() {
    let mut world = World::new();
    world.patch = Patch {
        notes: vec!["old mode 100644".into(), "new mode 100755".into()],
        ..Patch::default()
    };
    let mut session = Session::open(world, 100, 34);
    session.press(Open);
    let lines = session.lines();
    assert_eq!(lines[2], "    old mode 100644");
    assert_eq!(lines[3], "    new mode 100755");
    assert!(
        lines[0].ends_with("+235 −17"),
        "the counts of the row it came from"
    );
}

#[test]
fn a_diff_whose_changes_were_committed_becomes_empty() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Open);
    session.world.patch = Patch::default();
    session.refresh();
    let lines = session.lines();
    assert!(
        lines[0].ends_with("rex-explorer-float.patch   +0 −0"),
        "{}",
        lines[0]
    );
    assert_eq!(lines[2], "    No differences");
    assert_eq!(lines[3], "");
}

#[test]
fn a_patch_that_was_cut_off_says_so_at_its_end() {
    let mut world = World::new();
    world.patch.truncated = true;
    let mut session = Session::open(world, 100, 34);
    session.press(Open);
    let lines = session.lines();
    assert!(
        lines[0].ends_with("+235 −17"),
        "its own lines are not all of them"
    );
    assert_eq!(lines[13], "    This diff is too long to show the rest");
}

#[test]
fn line_numbers_get_the_width_they_need() {
    let mut world = World::new();
    world.patch.hunks[1].lines[2].new = 123_456;
    let mut session = Session::open(world, 100, 34);
    session.press(Open);
    let lines = session.lines();
    assert_eq!(lines[3], "▎      9   fn paint() {");
    assert_eq!(lines[11], "  123456 + // of file");
}

#[test]
fn a_worktree_that_cannot_be_read_says_why() {
    let mut world = World::new();
    world.overview.worktrees[1].state = WorktreeState::Missing;
    world.overview.worktrees[2].state = WorktreeState::Failed("fatal: bad object HEAD".into());
    world.overview.worktrees[2].branch = None;
    let mut session = Session::open(world, 100, 34);
    let lines = session.lines();
    assert!(lines[30].ends_with("  missing"), "{lines:#?}");
    assert!(
        lines[31].starts_with("      detached  ~/dotfiles/.bonsai/i13"),
        "{lines:#?}"
    );
    assert!(
        lines[31].ends_with("  fatal: bad object HEAD"),
        "{lines:#?}"
    );
}

#[test]
fn a_file_without_line_counts_says_what_it_is() {
    let mut world = World::new();
    let churns = [
        (Churn::Binary, "binary"),
        (Churn::Large { bytes: 31_400_000 }, "31.4 MB"),
        (Churn::NestedRepository, "repository"),
        (
            Churn::Unreadable("Permission denied".into()),
            "Permission denied",
        ),
    ];
    for (file, (churn, _)) in world.overview.changes.iter_mut().zip(&churns) {
        file.churn = churn.clone();
    }
    world.overview.changes[2].path = RepoPath::new("vendor/other/");
    let mut session = Session::open(world, 100, 34);
    let lines = session.lines();
    for (line, (_, text)) in lines[3..].iter().zip(&churns) {
        assert!(line.ends_with(&format!("  {text}")), "{line}");
    }
    assert_eq!(
        session.style_at("other/").fg,
        Some(Color::Reset),
        "its name is not dimmed like a directory"
    );
    session.press_all([Down, Down, Open]);
    assert_eq!(
        session.lines()[33],
        "  No diff: this is a separate repository"
    );
}

#[test]
fn a_long_commit_message_can_be_read_from_its_start() {
    let mut world = World::new();
    world.message = (1..=60).map(|n| format!("line {n}\n")).collect();
    let mut session = Session::open(world, 100, 14);
    session.press_all([NextGroup, Open]);
    assert!(
        session.selected().contains("float.lua"),
        "it opens like the mock"
    );
    session.press(Up);
    let one_up = session.lines();
    session.press_all([Up; 80]);
    assert!(session.lines()[2].contains("cut the needless work"));
    session.press_all([Down; 5]);
    assert_eq!(session.lines()[2], "    line 4");
    session.press_all([PageDown; 7]);
    session.press_all([PageUp; 9]);
    assert!(session.lines()[2].contains("cut the needless work"));
    session.press(First);
    assert!(session.selected().contains("float.lua"));
    session.press(Up);
    assert_eq!(session.lines(), one_up);
}

#[test]
fn a_page_without_anything_to_select_scrolls() {
    let mut world = World::new();
    world.message = (1..=60).map(|n| format!("line {n}\n")).collect();
    world.files = vec![];
    let mut session = Session::open(world, 100, 14);
    session.press_all([NextGroup, Open]);
    assert!(session.lines()[2].contains("cut the needless work"));
    session.press_all([Down, Down]);
    assert_eq!(session.lines()[2], "    line 1");
    session.press(Last);
    assert!(session.lines()[11].contains("FILES 0"));
    session.press(First);
    assert!(session.lines()[2].contains("cut the needless work"));
}

/// The history and the diff are longer than the screen, so the percentage takes a part of the line.
#[test]
fn a_terminal_of_80_columns_shows_every_hint_whole() {
    let world = World {
        patch: patch_of_a_long_function(1..=60, LineKind::Added),
        ..World::new()
    };
    let mut session = Session::open(world, 80, 24);
    let mut footers = vec![session.lines().swap_remove(23)];
    session.press_all([NextGroup, NextGroup, Up, Open]);
    footers.push(session.lines().swap_remove(23));
    session.press(Last);
    footers.push(session.lines().swap_remove(23));
    session.press(Help);
    footers.push(session.lines().swap_remove(23));
    session.press_all([Back, Search, Last]);
    footers.push(session.lines().swap_remove(23));
    session.press_all([Open, Open, Last]);
    footers.push(session.lines().swap_remove(23));
    let expected = screen(
        80,
        "
  ↑↓ select   → open   / search   ? keys   y copy   Esc close ‖ 67%
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close ‖ 33%
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close ‖ 100%
  ← back   q close ‖ 91%
  type to narrow   ↑↓ select   → open   Tab next section   Esc clear ‖ 100%
  ↑↓ select   → open   ← back   H history   ? keys   y copy   q close ‖ 100%",
    );
    assert_screen(footers, expected);
}

/// Actions by their names, each with the keys that the configuration gives it.
type Changes<'a> = &'a [(&'a str, &'a [&'a str])];

/// A terminal that shows the whole list of keys, with these keys in the configuration.
fn with_keys(changes: Changes) -> Session {
    let mut keys = Keys::default();
    for (name, texts) in changes {
        let own: Vec<Key> = texts.iter().map(|text| text.parse().unwrap()).collect();
        keys.bind(Keys::action_named(name).unwrap(), &own);
    }
    let session = Session::open(World::new(), 80, 26);
    Session {
        app: session.app.with_keys(&keys),
        ..session
    }
}

#[test]
fn the_list_of_keys_shows_the_keys_of_the_configuration() {
    let mut session = with_keys(&[
        ("up", &["up", "ctrl+p"]),
        ("down", &["down", "j", "ctrl+n"]),
        ("copy", &["alt+w"]),
        ("close", &["x", "ctrl+g"]),
    ]);
    session.press(Help);
    let lines = session.lines();
    assert_eq!(lines[3], "    ↑ Ctrl-P          up");
    assert_eq!(lines[4], "    ↓ j Ctrl-N        down");
    assert_eq!(lines[17], "    x Ctrl-G Ctrl-C   close");
    assert_eq!(lines[20], "    Alt-w             copy");
    assert_eq!(lines[25], "  ← back   x close");
}

/// `Ctrl-C` closes hiroen whatever the file says.
#[test]
fn the_list_of_keys_says_which_action_has_no_key() {
    let mut session = with_keys(&[
        ("refresh", &[]),
        ("close", &[]),
        ("copy", &["?"]),
        ("help", &["ctrl+k"]),
    ]);
    session.press(Help);
    let lines = session.lines();
    assert_eq!(lines[17], "    Ctrl-C           close");
    assert_eq!(lines[20], "    ?                copy");
    assert_eq!(lines[21], "    no key           refresh");
    assert_eq!(lines[23], "    Ctrl-K           help");
    assert_eq!(lines[25], "  ← back   Ctrl-C close");
}

/// The key that opened the list always closes it, so there is always one to name.
#[test]
fn the_footer_of_the_list_of_keys_names_a_key_that_leads_back() {
    let cases: [(Changes, &str); 5] = [
        (&[("back", &["b", "left"])], "  b back   q close"),
        (&[("back", &[])], "  Esc back   q close"),
        (
            &[("back", &[]), ("back_or_close", &[])],
            "  ? back   q close",
        ),
        (
            &[("back", &[]), ("back_or_close", &[]), ("help", &["ctrl+k"])],
            "  Ctrl-K back   q close",
        ),
        (&[("help", &["q"])], "  ← back   Ctrl-C close"),
    ];
    for (changes, footer) in cases {
        let mut session = with_keys(changes);
        session.press(Help);
        assert_eq!(session.lines()[25], footer);
    }
}

/// `日` takes two cells of the terminal.
#[test]
fn a_wide_key_keeps_the_actions_of_the_list_in_line() {
    let mut session = with_keys(&[
        ("open", &["日", "right"]),
        ("page_down", &["本", "pagedown", "space"]),
    ]);
    session.press(Help);
    let lines = session.lines();
    assert_eq!(lines[3], "    ↑ k                 up");
    assert_eq!(lines[6], "    本 PageDown Space   page down");
    assert_eq!(lines[13], "    日 →                open");
}

/// It has as many rows as a terminal of 26 lines shows. With one line less it scrolls.
#[test]
fn the_list_of_keys_shows_every_action() {
    let mut session = Session::open(World::new(), 80, 25);
    session.press(Help);
    assert!(session.lines()[24].ends_with(" 95%"));
    session.resize(80, 26);
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › KEYS
───
  MOVE
    ↑ k              up
    ↓ j              down
    PageUp           page up
    PageDown Space   page down
    g                first
    G                last
    Tab              next section
    Shift-Tab        previous section

  OPEN AND CLOSE
    → l Enter        open
    H                history
    ← h              back
    Esc              back or close
    q Ctrl-C         close

  OTHER
    y                copy
    r                refresh
    /                search
    ?                help
───
  ← back   q close",
        ),
    );
}

#[test]
fn the_list_of_keys_opens_on_every_page_and_leads_back_to_the_same_row() {
    let to_a_page = |(_, actions): &Way| actions.last() != Some(&Help);
    for way in EVERY_PAGE.into_iter().filter(to_a_page) {
        for close in [Help, Back, Leave] {
            let mut session = open_page(way, 100, 14);
            session.press_all([Down; 3]);
            let selected = session.selected();
            let before = session.lines();
            session.press(Help);
            assert_eq!(session.lines()[0], "  dotfiles › KEYS", "from {way:?}");
            session.press_all([Down, Last]);
            assert_eq!(session.press(close), [], "{close:?} from {way:?}");
            assert_eq!(session.selected(), selected, "{close:?} from {way:?}");
            assert_screen(session.lines(), before);
        }
    }
}

/// A click on the row that is selected below the list would open it.
#[test]
fn nothing_can_be_opened_copied_or_clicked_on_the_list_of_keys() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Down; 2]);
    let before = session.lines();
    session.press(Help);
    let list = session.lines();
    session.hold = true;
    for action in [Open, Copy, Click { y: 5 }, Click { y: 7 }] {
        assert_eq!(session.press(action), [], "{action:?}");
        assert!(session.held.is_empty(), "{action:?} asked git");
        assert_screen(session.lines(), list.clone());
    }
    session.press(Back);
    assert_screen(session.lines(), before);
}

#[test]
fn the_list_of_keys_scrolls_in_a_small_window_and_opens_at_its_top_again() {
    let mut session = Session::open(World::new(), 80, 10);
    session.press(Help);
    let top = session.lines();
    assert_eq!(top[2], "  MOVE");
    assert!(top[9].ends_with("27%"), "6 of 22 rows: {top:#?}");
    for (action, first) in [
        (Down, "    ↑ k              up"),
        (Down, "    ↓ j              down"),
        (Up, "    ↑ k              up"),
        (PageDown, "    g                first"),
        (PageUp, "    ↑ k              up"),
        (Last, ""),
        (Down, ""),
        (Up, "    q Ctrl-C         close"),
        (First, "  MOVE"),
        (Up, "  MOVE"),
        (Last, ""),
    ] {
        session.press(action);
        assert_eq!(session.lines()[2], first, "after {action:?}");
    }
    let end = session.lines();
    assert_eq!(end[7], "    ?                help");
    assert!(
        end[9].starts_with("  ← back   q close") && end[9].ends_with("100%"),
        "{end:#?}"
    );
    session.press_all([Back, Help]);
    assert_screen(session.lines(), top);
}

#[test]
fn a_new_window_size_keeps_the_list_of_keys_and_the_row_below_it_in_sight() {
    let mut session = Session::open(World::new(), 80, 10);
    session.press_all([Down; 9]);
    let selected = session.selected();
    session.press_all([Help, Last]);
    session.resize(80, 14);
    let lines = session.lines();
    assert_eq!(
        lines[2], "    H                history",
        "no empty rows: {lines:#?}"
    );
    assert_eq!(lines[11], "    ?                help");
    session.resize(80, 5);
    session.press(Back);
    assert_eq!(session.selected(), selected);
}

#[test]
fn a_refresh_reads_the_page_below_the_list_of_keys_too() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open, Help]);
    let list = session.lines();
    session.world.elsewhere = vec![file("src/new.rs", ChangeKind::Modified, 1, 0)];
    session.refresh();
    assert_screen(session.lines(), list);
    session.press(Back);
    assert!(session.selected().starts_with("M  src/new.rs"));
}

#[test]
fn a_page_below_the_list_of_keys_gets_its_answer() {
    let mut session = Session::open(World::new(), 100, 34);
    session.hold = true;
    session.press_all([Open, Help]);
    session.elapsed = Duration::from_millis(60);
    let list = session.lines();
    assert_eq!(list[0], "  dotfiles › KEYS");
    session.answer_held();
    assert_screen(session.lines(), list);
    session.press(Back);
    let lines = session.lines();
    assert!(lines[0].starts_with("  dotfiles › .config/nix/pkgs/rex-explorer-float.patch"));
    assert!(lines[2].starts_with("    @@ 9"), "{lines:#?}");
}

#[test]
fn left_leads_from_the_list_of_keys_over_a_loading_page_to_the_row_it_came_from() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Down; 2]);
    let overview = session.lines();
    session.hold = true;
    session.press_all([Open, Help]);
    let load = session.held[0].0;
    session.elapsed = Duration::from_millis(60);
    session.press(Back);
    assert_eq!(session.lines()[2], "    Loading…");
    assert!(session.app.wants(load));
    session.press(Back);
    assert!(!session.app.wants(load));
    assert_screen(session.lines(), overview.clone());
    session.answer_held();
    assert_screen(session.lines(), overview);
}

#[test]
fn the_list_of_keys_opens_before_the_overview_is_there() {
    let mut session = Session::closed(World::new(), 100, 34);
    session.hold = true;
    session.refresh();
    session.press(Help);
    assert_eq!(session.lines()[2], "  MOVE");
    session.press(Back);
    assert_eq!(session.lines()[2], "");
    session.answer_held();
    assert_eq!(session.lines()[2], "  CHANGES 6");
    assert!(session.selected().contains("rex-explorer-float.patch"));
}

/// What was said about the page is over. What happens on the list is said there, as anywhere else.
#[test]
fn a_message_from_before_does_not_cover_the_footer_of_the_list_of_keys() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Copy, Help]);
    assert_eq!(session.lines()[33], "  ← back   q close");
    session.press(Refresh);
    assert_eq!(session.lines()[33], "  Refreshed");
    session.elapsed = Duration::from_millis(1800);
    assert_eq!(session.lines()[33], "  ← back   q close");
}

#[test]
fn close_ends_hiroen_from_the_list_of_keys_too() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Open, Help]);
    assert_eq!(session.press(Quit), [Effect::Quit]);
}

fn load_of(effects: &[Effect]) -> LoadId {
    match effects {
        [Effect::Load { load, .. }] => *load,
        other => panic!("one load expected: {other:?}"),
    }
}

#[test]
fn a_patch_gets_its_colors_later_and_keeps_them_while_the_file_changes() {
    let mut session = Session::open(World::new(), 100, 34);
    let load = load_of(&session.app.apply(Open, session.now()));
    let answer = Answer::Diff(session.world.patch.clone());
    session.app.receive(load, Ok(answer), session.now());
    assert_eq!(session.style_at("fn paint()").fg, Some(Color::Reset));

    let keyword: SyntaxSpans = vec![(0..2, Syntax::Keyword)];
    let comment: SyntaxSpans = vec![(0..6, Syntax::Comment)];
    session.app.highlight(load, 0, vec![keyword]);
    session.app.highlight(load, 5, vec![comment]);
    assert_eq!(session.style_at("fn paint()").fg, Some(Color::Indexed(5)));
    assert_eq!(session.style_at("paint() {").fg, Some(Color::Reset));
    assert_eq!(session.style_at("// end").fg, Some(Color::Indexed(8)));
    assert_eq!(
        session.style_at("// of file").fg,
        Some(Color::Reset),
        "not colored yet"
    );

    let new = line(LineKind::Added, 9, 9, "use std::fmt;");
    session.world.patch.hunks[0].lines.insert(0, new);
    session.refresh();
    assert_eq!(session.style_at("fn paint()").fg, Some(Color::Indexed(5)));
    assert_eq!(session.style_at("use std").fg, Some(Color::Reset));
    session
        .app
        .highlight(load, 0, vec![vec![(0..3, Syntax::Keyword)]]);
    assert_eq!(
        session.style_at("use std").fg,
        Some(Color::Reset),
        "colors of the old patch are late"
    );
}

#[test]
fn an_unchanged_patch_keeps_taking_the_colors_of_its_first_load() {
    let mut session = Session::open(World::new(), 100, 34);
    let load = load_of(&session.app.apply(Open, session.now()));
    let answer = Answer::Diff(session.world.patch.clone());
    session.app.receive(load, Ok(answer), session.now());
    session.refresh();
    assert!(session.app.wants(load));
    session
        .app
        .highlight(load, 0, vec![vec![(0..2, Syntax::Keyword)]]);
    assert_eq!(session.style_at("fn paint()").fg, Some(Color::Indexed(5)));
}

#[test]
fn a_reload_of_a_diff_names_the_patch_it_shows() {
    let mut session = Session::open(World::new(), 100, 34);
    let opened = session.app.apply(Open, session.now());
    assert!(matches!(&opened[..], [Effect::Load { shown: None, .. }]));
    let answer = Answer::Diff(session.world.patch.clone());
    session
        .app
        .receive(load_of(&opened), Ok(answer), session.now());
    let effects = session.app.refresh();
    let shown = effects.iter().find_map(|effect| match effect {
        Effect::Load { shown, .. } => shown.as_deref(),
        _ => None,
    });
    assert_eq!(shown, Some(&session.world.patch));
}

#[test]
fn changed_lines_and_words_have_their_backgrounds() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Open);
    let theme = Session::theme();
    let removed = theme.row(Some(Tint::Removed), false).bg;
    let added = theme.row(Some(Tint::Added), false).bg;
    assert_eq!(session.style_at("let width = 80").bg, removed);
    assert_eq!(
        session.style_at("80;").bg,
        theme.changed_words(Tint::Removed).bg
    );
    assert_eq!(
        session.style_at("120;").bg,
        theme.changed_words(Tint::Added).bg
    );
    assert_eq!(session.style_at(";").bg, removed);

    let selection = theme.row(None, true).bg;
    assert_eq!(session.style_at("fn paint()").bg, selection);
    assert_eq!(session.style_at("9   fn").fg, Some(Color::Indexed(8)));
    session.press_all([Down, Down]);
    assert_eq!(session.style_at("▎").bg, selection);
    assert_eq!(session.style_at("▎").fg, Some(Color::Indexed(1)));
    let number = session.style_at("10 +");
    assert_eq!(number.bg, selection, "the number shows the selection");
    assert_eq!(number.fg, Some(Color::Reset), "and is not dimmed");
    let code = session.style_at("let width = 120");
    assert_eq!(code.bg, added, "the line keeps its tint");
}

#[test]
fn one_of_something_is_not_written_as_many() {
    let mut world = World::new();
    world.overview.changes.truncate(1);
    world.overview.recent.truncate(1);
    world.overview.commit_total = 1;
    let mut session = Session::open(world, 100, 34);
    let lines = session.lines();
    assert!(lines[0].contains("   1 file  "), "{}", lines[0]);
    assert_eq!(lines[7], "      all 1 commit ›");
}

/// Opens the search on the page that is shown and types into it.
fn search(session: &mut Session, text: &str) {
    session.press(Search);
    session.app.type_text(text);
}

/// What the header has before the cursor of a search and behind it: the typed text, and the hint or
/// how many rows match.
fn typed(session: &mut Session) -> [String; 2] {
    let header = session.lines().swap_remove(0);
    let typed = header.split_once("Search ");
    let typed = typed.and_then(|(_, typed)| typed.split_once('█'));
    let (text, rest) = typed.unwrap_or_else(|| panic!("no search in {header:?}"));
    [text.to_owned(), rest.trim().to_owned()]
}

/// Wherever the page is scrolled to.
#[test]
fn slash_opens_the_search_in_the_header_and_escape_takes_it_away_again() {
    for (downs, ups) in [(0, 0), (3, 0), (8, 0), (8, 2), (20, 0), (20, 6), (40, 0)] {
        let mut session = Session::open(World::new(), 100, 14);
        session.press_all(vec![Down; downs]);
        session.press_all(vec![Up; ups]);
        let before = session.lines();

        session.press(Search);
        let lines = session.lines();
        assert_eq!(
            lines[0],
            "  dotfiles   Search █ type a file, commit, branch or worktree"
        );
        assert_eq!(lines[1..13], before[1..13], "{downs} down, {ups} up");

        assert_eq!(session.press(Leave), []);
        assert_screen(session.lines(), before);
    }
}

/// A changed file is under CHANGES and not under FILES then. What the full list does not have, such
/// as an old commit or a file without a change, leads back to the row from before.
#[test]
fn escape_stays_on_the_row_if_the_full_list_has_it() {
    for (text, found, after) in [
        (
            "float.lua",
            ".config/rex/float.lua",
            "M  .config/rex/float.lua",
        ),
        ("git.lua", ".config/rex/git.lua", "+  .config/rex/git.lua"),
        (
            "diffdeck.lua",
            "● refactor(rex): move",
            "● refactor(rex): move",
        ),
        ("remote-nix", "remote-nix  fix", "remote-nix  fix"),
        ("trial", "i13-herdrex-trial  ~/", "i13-herdrex-trial  ~/"),
        (
            "readme.md",
            "docs/float/README.md",
            "M  .config/rex/explorer.lua",
        ),
        (
            "start again",
            "● fix(nvim): start",
            "M  .config/rex/explorer.lua",
        ),
        ("zzz", "", "M  .config/rex/explorer.lua"),
    ] {
        let mut session = Session::open(World::new(), 100, 34);
        session.press_all([Down; 2]);
        search(&mut session, text);
        if !found.is_empty() {
            assert!(session.selected().starts_with(found), "{text}");
        }
        session.press(Leave);
        assert!(session.selected().starts_with(after), "{text}");
        assert_eq!(session.lines()[2], "  CHANGES 6", "{text}");
    }
}

#[test]
fn letters_show_at_once_and_the_matches_when_git_has_answered() {
    let mut session = Session::open(World::new(), 100, 34);
    let overview = session.lines();
    session.hold = true;
    session.press(Search);
    assert_eq!(session.lines()[2..32], overview[2..32]);
    session.app.type_text("float");
    assert_eq!(typed(&mut session), ["float", ""]);
    assert_eq!(session.lines()[2..4], ["    Loading…", ""]);
    session.answer_held();
    assert_eq!(typed(&mut session), ["float", "6 matches"]);
    assert_eq!(session.lines()[2], "  FILES 3");
    assert!(session.selected().contains("rex-explorer-float.patch"));
}

/// hiroen can be searched as soon as it is open.
#[test]
fn a_search_can_start_before_the_overview_is_there() {
    let mut session = Session::closed(World::new(), 100, 34);
    session.hold = true;
    session.refresh();
    search(&mut session, "float");
    assert_eq!(typed(&mut session), ["float", ""]);
    assert_eq!(session.lines()[2], "");
    session.elapsed = Duration::from_millis(60);
    assert_eq!(typed(&mut session), ["float", ""]);
    assert_eq!(session.lines()[2], "    Loading…");
    // The files and commits come first, and the overview is still missing.
    session.held.reverse();
    let (load, query) = session.held.remove(0);
    assert_eq!(query, Query::Contents);
    let contents = session.world.answer(&query);
    session.app.receive(load, contents, session.now());
    assert_eq!(typed(&mut session), ["float", ""]);
    assert_eq!(session.lines()[2], "    Loading…");
    session.answer_held();
    assert_eq!(typed(&mut session), ["float", "6 matches"]);
    assert_eq!(session.lines()[2], "  FILES 3");
    session.press(Leave);
    assert_eq!(session.lines()[2], "  CHANGES 6");
}

#[test]
fn a_search_whose_answer_fails_says_why_until_a_refresh_works() {
    let mut session = Session::open(World::new(), 100, 34);
    session.world.failure = Some(failure());
    search(&mut session, "float");
    let failed = [
        "    git status: fatal: bad index",
        "    fatal: ␛[31mgiving up",
        "",
    ];
    assert_eq!(session.lines()[2..5], failed);
    assert_eq!(typed(&mut session), ["float", ""]);
    session.world.failure = None;
    session.refresh();
    let found = session.lines();
    assert_eq!(typed(&mut session), ["float", "6 matches"]);
    assert_eq!(found[2], "  FILES 3");

    // Now there are rows to keep, and the footer says it.
    session.press(Down);
    let selected = session.selected();
    session.world.failure = Some(failure());
    session.refresh();
    let lines = session.lines();
    assert_eq!(lines[0..3], found[0..3]);
    assert_eq!(session.selected(), selected);
    assert!(lines[33].starts_with("  git status: fatal: bad index"));
    session.world.failure = None;
    session.refresh();
    assert!(session.lines()[33].starts_with("  type to narrow"));
}

#[test]
fn a_search_that_finds_nothing_says_so() {
    let mut session = Session::open(World::new(), 100, 8);
    search(&mut session, "float zzz");
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["float zzz", "0 matches"]);
    assert_eq!(lines[2..4], ["    Nothing matches", ""]);
    session.press_all([Open, Copy, Down, NextGroup]);
    assert_eq!(session.lines(), lines, "there is no row to act on");
}

/// か with a mark of its own and the family are several characters each, but one on the screen.
#[test]
fn backspace_takes_away_what_looks_like_one_character() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Down; 9]);
    session.press(Search);
    let empty = session.lines();
    session.app.type_text("か\u{3099}x👨‍👩‍👧");
    for text in ["か\u{3099}x", "か\u{3099}", "", ""] {
        session.app.erase();
        assert_eq!(typed(&mut session)[0], text);
    }
    assert_screen(session.lines(), empty);
}

/// The screen of the contract. A match in the name of a file comes before one in a folder, and a
/// word can also be in the body of a commit, which no row shows.
#[test]
fn a_search_lists_what_matches_under_the_headings_that_have_something() {
    let mut session = Session::open(World::new(), 100, 16);
    search(&mut session, "float");
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles   Search float█ ‖ 6 matches
───
  FILES 3
▎   .config/nix/pkgs/rex-explorer-float.patch
    .config/rex/float.lua
    docs/float/README.md
  COMMITS 2
    ● refactor(rex): move the float toggle out of diffdeck.lua ‖ 7f9ccd2    3h
    ● fix(nvim): start again ‖ 1d0cf2a    4w
  WORKTREES 1
      i12-yazi-float  ~/dotfiles/.bonsai/i12-yazi-float ‖ 3 changes  ↑2  4m



───
  type to narrow   ↑↓ select   → open   Tab next section   Esc clear",
        ),
    );
}

/// The rows of the search, each up to its first gap.
fn found_by(world: World, text: &str) -> Vec<String> {
    let mut session = Session::open(world, 100, 34);
    search(&mut session, text);
    let rows = session.lines()[2..32].to_vec();
    let rows = rows
        .iter()
        .map(|row| row.trim_start_matches(['▎', ' ', '●']))
        .filter(|row| !row.is_empty());
    let up_to_a_gap = |row: &str| row.split("  ").next().unwrap().to_owned();
    rows.map(up_to_a_gap).collect()
}

/// The space in the last text is the wide one of a Japanese keyboard.
#[test]
fn a_search_does_not_tell_capitals_and_takes_words_in_any_order() {
    let expected = [
        "FILES 2",
        ".config/nix/pkgs/rex-explorer-float.patch",
        ".config/rex/float.lua",
        "COMMITS 1",
        "refactor(rex): move the float toggle out of diffdeck.lua",
    ];
    for text in [
        "float rex",
        "REX Float",
        "  rex   fLOAt ",
        "rex\u{3000}float",
    ] {
        assert_eq!(found_by(World::new(), text), expected, "{text:?}");
    }
}

/// Every one of these files has `rex` in its path, and the last three only in the folder.
#[test]
fn files_come_by_how_many_words_are_in_their_names_and_then_by_their_paths() {
    let files = |text| {
        let mut found = found_by(World::new(), text);
        let end = found.iter().position(|row| row.starts_with("COMMITS"));
        found.truncate(end.unwrap_or(found.len()));
        found
    };
    assert_eq!(
        files("rex"),
        [
            "FILES 6",
            ".config/nix/pkgs/rex-explorer-float.patch",
            ".config/nix/pkgs/rex-explorer.nix",
            "docs/rex.md",
            ".config/rex/explorer.lua",
            ".config/rex/float.lua",
            ".config/rex/git.lua",
        ]
    );
    assert_eq!(
        files("rex/ .lua"),
        [
            "FILES 3",
            ".config/rex/explorer.lua",
            ".config/rex/float.lua",
            ".config/rex/git.lua",
        ],
        "a word can go across the end of the folders"
    );
}

/// The last two are the start of the SHA. A person never copies a part from its middle.
#[test]
fn a_commit_is_found_by_its_title_its_body_its_author_and_the_start_of_its_sha() {
    let commit = ["COMMITS 1", "docs(nvim): name the plugins"];
    let sha = sha("fe11aa0");
    for text in ["name the plugins", "sakura", "MORI nvim", "fe11", "FE11AA0"] {
        assert_eq!(found_by(World::new(), text), commit, "{text}");
    }
    assert_eq!(found_by(World::new(), sha.as_str()), commit);
    assert_eq!(found_by(World::new(), "e11aa0"), ["Nothing matches"]);
    assert_eq!(
        found_by(World::new(), "stale 2019"),
        ["COMMITS 1", "fix(nvim): start again"],
        "both words are in the body"
    );
}

/// The home folder is not on the screen, and would find every worktree.
#[test]
fn a_worktree_is_found_by_its_branch_and_by_its_path_as_the_row_has_it() {
    let one = ["WORKTREES 1", "i13-herdrex-trial"];
    assert_eq!(found_by(World::new(), "herdrex-trial"), one);
    assert_eq!(
        found_by(World::new(), "~/dotfiles/.bonsai"),
        ["WORKTREES 2", "i12-yazi-float", "i13-herdrex-trial"]
    );
    assert_eq!(found_by(World::new(), "/home/mei"), ["Nothing matches"]);
    let mut world = World::new();
    world.overview.worktrees[2].branch = None;
    let detached = ["WORKTREES 1", "detached"];
    assert_eq!(found_by(world, "trial detached"), detached);
}

/// The row that leads to all commits stands for none of them.
#[test]
fn the_row_below_the_commits_is_not_found() {
    assert_eq!(found_by(World::new(), "1335"), ["Nothing matches"]);
}

#[test]
fn a_file_is_found_as_long_as_it_is_on_disk() {
    let mut world = World::new();
    world.overview.changes[4].kind = ChangeKind::Deleted;
    let paths = |text| found_by(world.clone(), text);
    assert_eq!(paths("docs/rex.md"), ["Nothing matches"]);
    assert_eq!(paths("git.lua"), ["FILES 1", ".config/rex/git.lua"]);

    // Out of the index, and still there.
    let untracked = file("docs/rex.md", ChangeKind::Untracked, 7, 0);
    world.overview.changes.push(untracked);
    let paths = |text| found_by(world.clone(), text);
    assert_eq!(paths("docs/rex.md"), ["FILES 1", "docs/rex.md"]);
}

#[test]
fn another_text_selects_the_first_row_again() {
    let mut session = Session::open(World::new(), 100, 12);
    search(&mut session, "re");
    let first = session.selected();
    session.press_all([Down; 9]);
    session.app.type_text("x");
    assert_eq!(session.selected(), first);
    assert_eq!(typed(&mut session), ["rex", "12 matches"]);
    assert_eq!(session.lines()[2], "  FILES 6");
    session.press_all([Down; 9]);
    session.app.erase();
    assert_eq!(session.selected(), first);
}

#[test]
fn left_leads_from_a_result_back_to_the_same_search() {
    for (text, header) in [
        ("rex", ".config/nix/pkgs/rex-explorer.nix"),
        ("nvim", "COMMIT  1d0cf2a   mei  4w"),
        ("ebi", "BRANCH  ebi   ↑2 ↓522  from main"),
        (
            "i1",
            "WORKTREE  i13-herdrex-trial   ↑2 ↓2  from main   ~/dot",
        ),
    ] {
        for back in [Back, Leave] {
            let mut session = Session::open(World::new(), 100, 9);
            search(&mut session, text);
            session.press(Down);
            let before = session.lines();
            session.press(Open);
            let page = session.lines();
            let opened = page[0].starts_with(&format!("  dotfiles › {header}"));
            assert!(opened, "{text}: {}", page[0]);
            assert!(!page[0].contains("Search") && !session.app.is_typing());
            assert_eq!(session.press(back), []);
            assert_screen(session.lines(), before);
            assert!(session.app.is_typing());
        }
    }
}

/// A commit is added, one file goes, and the selected one is as in the last commit now.
#[test]
fn a_refresh_keeps_the_text_and_the_row_of_a_search() {
    let mut session = Session::open(World::new(), 100, 34);
    search(&mut session, "rex");
    session.press_all([Down; 4]);
    assert_eq!(session.selected(), ".config/rex/float.lua");
    let new = commit("abcdef0", MINUTE, "feat(rex): the newest of all");
    session.world.overview.recent.insert(0, new);
    session.world.overview.changes.remove(3);
    session.world.overview.changes[0].kind = ChangeKind::Deleted;
    session.refresh();
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["rex", "12 matches"]);
    assert_eq!(lines[2], "  FILES 5");
    assert_eq!(session.selected(), ".config/rex/float.lua");
    assert!(lines.iter().any(|line| line.contains("the newest of all")));
}

/// The page on top is read as before, and the overview below it. The search has the new overview
/// when the person comes back.
#[test]
fn a_refresh_below_an_opened_result_reaches_the_search() {
    let mut session = Session::open(World::new(), 100, 34);
    search(&mut session, "rex");
    session.press_all([Down, Open]);
    let new = file("src/rex.rs", ChangeKind::Untracked, 1, 0);
    session.world.overview.changes.push(new);
    session.refresh();
    session.press(Back);
    assert_eq!(session.lines()[2], "  FILES 7");
    assert_eq!(session.selected(), ".config/nix/pkgs/rex-explorer.nix");
}

/// The overview says that a file is not untracked any more, and the other answer that it is tracked
/// now, or the other way round. Between the two the file would be in neither.
#[test]
fn a_file_that_is_added_or_taken_out_of_the_index_stays_selected() {
    let path = ".config/rex/git.lua";
    let tracked = |world: &mut World| {
        world.overview.changes.pop();
        world.tracked.push(RepoPath::new(path));
    };
    for overview_comes_first in [true, false] {
        for is_added in [true, false] {
            let mut world = World::new();
            if !is_added {
                tracked(&mut world);
            }
            let mut session = Session::open(world, 100, 34);
            search(&mut session, "rex");
            session.press_all([Down; 5]);
            assert_eq!(session.selected(), path);
            session.world = World::new();
            if is_added {
                tracked(&mut session.world);
            }
            session.hold = true;
            session.refresh();
            assert_eq!(session.held.len(), 2);
            let first = session.held.iter().position(|(_, query)| {
                let is_overview = *query == Query::Overview;
                is_overview == overview_comes_first
            });
            let (load, query) = session.held.remove(first.unwrap());
            let answer = session.world.answer(&query);
            session.app.receive(load, answer, session.now());
            assert_eq!(session.selected(), path, "after one answer");
            session.answer_held();
            assert_eq!(session.selected(), path, "after both");
        }
    }
}

/// The header, the rules, a heading and the footer are no rows to click on.
#[test]
fn a_click_during_a_search_hits_the_row_under_it() {
    let mut session = Session::open(World::new(), 100, 9);
    search(&mut session, "rex");
    session.press(Click { y: 4 });
    assert_eq!(session.selected(), ".config/nix/pkgs/rex-explorer.nix");
    let before = session.lines();
    for nothing in [0, 1, 2, 7, 8] {
        session.press(Click { y: nothing });
        assert_screen(session.lines(), before.clone());
    }
    session.press(Click { y: 4 });
    assert!(session.lines()[0].ends_with("› .config/nix/pkgs/rex-explorer.nix"));
}

#[test]
fn the_typed_text_stays_while_the_rows_scroll() {
    let mut session = Session::open(World::new(), 100, 9);
    search(&mut session, "rex");
    session.press_all([Down; 8]);
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["rex", "12 matches"]);
    // The ninth row that can be selected, with one more below it.
    let ninth = "▎   ● refactor(rex): let other actions";
    assert!(lines[5].starts_with(ninth), "{lines:#?}");
    session.press(Last);
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["rex", "12 matches"]);
    assert!(lines[6].starts_with("▎     i13-herdrex-trial"));
    assert!(lines[8].ends_with("100%"), "{lines:#?}");
}

/// The column of the hidden cursor in the first line. It is the one that the cursor of the header fills.
fn cursor(session: &mut Session) -> u16 {
    session.draw();
    let buffer = session.terminal.backend().buffer();
    let place = ui::cursor(buffer.area, &session.app.view(session.now()));
    let place = place.expect("a place for the cursor");
    assert_eq!(buffer[place].symbol(), "█");
    assert_eq!(place.y, 0);
    place.x
}

const LONG_PATH: &str = "crates/garden-core/src/sections/perennials/watering_schedule.rs";

fn open_a_long_path(width: u16) -> Session {
    let mut world = with_changes(World::new(), vec![]);
    world.tracked = vec![RepoPath::new(LONG_PATH)];
    let mut session = Session::open(world, width, 9);
    search(&mut session, "watering");
    session.press(Open);
    session
}

/// First the hint goes, then the name of the page and then the word. 20 columns stay free for the text,
/// so that nothing moves while a person types. The number takes what the text has not reached yet.
#[test]
fn a_narrow_header_keeps_what_is_typed() {
    for (width, text, header, column) in [
        (
            63,
            "",
            "dotfiles   Search █ type a file, commit, branch or worktree",
            20,
        ),
        (62, "", "dotfiles   Search █", 20),
        (43, "float", "dotfiles   Search float█ ‖ 6 matches", 25),
        (42, "float", "Search float█ ‖ 6 matches", 14),
        (40, "", "Search █", 9),
        (40, "float", "Search float█ ‖ 6 matches", 14),
        (32, "float", "Search float█ ‖ 6 matches", 14),
        (31, "float", "float█ ‖ 6 matches", 7),
        (24, "", "█", 2),
        (24, "float", "float█ ‖ 6 matches", 7),
        (21, "float", "float█  6 matches", 7),
        (20, "float", "float█", 7),
    ] {
        let mut session = Session::open(World::new(), width, 9);
        search(&mut session, text);
        let expected = screen(width.into(), &format!("\n  {header}"));
        assert_eq!(session.lines()[0], expected[0], "{width} columns");
        assert_eq!(cursor(&mut session), column, "{width} columns");
    }
}

#[test]
fn a_long_path_loses_its_start_so_that_there_is_room_to_type() {
    let cut = "…src/sections/perennials/watering_schedule.rs";
    for (width, text, header, column) in [
        (80, "", format!("{cut}   Search █"), 57),
        (
            80,
            "float",
            format!("{cut}   Search float█ ‖ 2 matches"),
            62,
        ),
        (
            47,
            "float",
            "…schedule.rs   Search float█ ‖ 2 matches".into(),
            29,
        ),
        (
            45,
            "float",
            "…hedule.rs   Search float█ ‖ 2 matches".into(),
            27,
        ),
        (44, "float", "Search float█ ‖ 2 matches".into(), 14),
        (40, "float", "Search float█ ‖ 2 matches".into(), 14),
        (24, "float", "float█ ‖ 2 matches".into(), 7),
    ] {
        let mut session = open_a_long_path(width);
        search(&mut session, text);
        let expected = screen(width.into(), &format!("\n  {header}"));
        assert_eq!(session.lines()[0], expected[0], "{width} columns");
        assert_eq!(cursor(&mut session), column, "{width} columns");
    }
    // Here the whole path has room, and so has the hint.
    let mut session = open_a_long_path(120);
    for (text, behind) in [
        ("", "█ type to search this page"),
        ("float", "float█ ‖ 2 matches"),
    ] {
        search(&mut session, text);
        let header = format!("\n  dotfiles › {LONG_PATH}   Search {behind}");
        assert_eq!(session.lines()[0], screen(120, &header)[0]);
    }
}

/// It gives way to the text and to nothing else, and nothing else moves when it goes.
#[test]
fn the_number_of_matches_shows_until_the_text_reaches_it() {
    let path = "src/components/header/search_bar.rs";
    let mut world = with_changes(World::new(), vec![]);
    world.repository = "garden";
    world.tracked = vec![RepoPath::new(path)];
    let mut session = Session::open(world, 80, 9);
    search(&mut session, "search_bar");
    session.press(Open);
    session.press(Search);
    let name = format!("  garden › {path}");
    for (more, header) in [
        ("sea", "Search sea█         0 matches"),
        ("\x08\x08\x08float", "Search float█       2 matches"),
        (" over t", "Search float over t█  1 match"),
        ("h", "Search float over th█"),
        ("\x08", "Search float over t█  1 match"),
    ] {
        for letter in more.chars() {
            match letter {
                '\x08' => session.app.erase(),
                _ => session.app.type_text(&letter.to_string()),
            }
        }
        assert_eq!(session.lines()[0], format!("{name}   {header}"));
    }
}

#[test]
fn a_text_that_is_too_long_shows_its_end() {
    let letters = "abcdefghij".repeat(10);
    let mut session = Session::open(World::new(), 80, 9);
    // All 57 columns beside the name, and then one letter more.
    search(&mut session, &letters[..57]);
    let header = format!("  dotfiles   Search {}█", &letters[..57]);
    assert_eq!(session.lines()[0], header);
    assert_eq!(cursor(&mut session), 77);
    session.app.type_text("X");
    let header = format!("  dotfiles   Search …{}X█", &letters[2..57]);
    assert_eq!(session.lines()[0], header);
    assert_eq!(cursor(&mut session), 77);

    for (width, header) in [
        (
            80,
            "…src/sections/perennials/watering_schedule.rs   Search …bcdefghijabcdefghij█",
        ),
        (40, "Search …defghijabcdefghijabcdefghij█"),
        (24, "…cdefghijabcdefghij█"),
    ] {
        let mut session = open_a_long_path(width);
        search(&mut session, &letters);
        assert_eq!(session.lines()[0], format!("  {header}"));
        assert_eq!(cursor(&mut session), width - 3);
    }
}

/// A wide character that would be cut in half goes, and leaves a free column.
#[test]
fn a_header_with_japanese_names_and_text_is_cut_between_characters() {
    let mut world = with_changes(World::new(), vec![]);
    world.repository = "旅館";
    let path = format!("縁側/{}.lua", "広縁の椅子".repeat(5));
    world.tracked = vec![RepoPath::new(&path)];
    let end_of_path = format!("{}.lua", "広縁の椅子".repeat(4));
    let long = "広縁の椅子".repeat(3);
    for (width, text, header, column) in [
        (
            120,
            "椅子",
            format!("旅館 › {path}   Search 椅子█ ‖ 0 matches"),
            82,
        ),
        (
            81,
            "椅子",
            format!("…{end_of_path}   Search 椅子█ ‖ 0 matches"),
            61,
        ),
        (
            80,
            "椅子",
            format!("…{end_of_path}   Search 椅子█ ‖ 0 matches"),
            61,
        ),
        (40, &long, "Search …の椅子広縁の椅子広縁の椅子█".into(), 36),
        (24, &long, "…縁の椅子広縁の椅子█".into(), 21),
    ] {
        let mut session = Session::open(world.clone(), width, 9);
        search(&mut session, "縁側");
        session.press(Open);
        search(&mut session, text);
        let expected = screen(width.into(), &format!("\n  {header}"));
        assert_eq!(session.lines()[0], expected[0], "{width} columns");
        assert_eq!(cursor(&mut session), column, "{width} columns");
    }
}

/// Opens the search and ends it, with nothing typed in the end.
fn assert_that_a_search_moves_no_row(session: &mut Session) {
    let before = session.lines();
    let body = ui::body(session.terminal.backend().buffer().area);
    let rows = usize::from(body.top())..usize::from(body.bottom());
    session.press(Search);
    assert_eq!(session.lines()[rows.clone()], before[rows]);
    session.app.type_text("x");
    session.app.erase();
    session.press(Leave);
    assert_screen(session.lines(), before);
}

#[test]
fn a_search_moves_no_row_on_any_page_at_any_height_with_a_header() {
    let has_a_search = |way: &Way| {
        let mut session = open_page(*way, 80, 34);
        session.press(Search);
        session.app.is_typing()
    };
    let pages: Vec<Way> = EVERY_PAGE.into_iter().filter(has_a_search).collect();
    assert_eq!(pages.len(), 10, "all but seven diffs and the list of keys");
    for height in [3, 7, 8, 14, 34] {
        for way in &pages {
            for scroll in [&[][..], &[Last], &[First, Up, Up, Up, Up, Up, Up]] {
                let mut session = open_page(*way, 80, height);
                session.press_all(scroll.iter().copied());
                assert_that_a_search_moves_no_row(&mut session);
            }
        }
    }
}

#[test]
fn a_search_moves_no_row_while_the_selected_one_is_below_the_screen() {
    let mut world = World::new();
    world.message = (1..=60).map(|n| format!("line {n}\n")).collect();
    let mut session = Session::open(world, 100, 14);
    session.press_all([NextGroup, Open]);
    session.press_all([Up; 80]);
    session.press_all([Down; 5]);
    assert_eq!(session.lines()[2], "    line 4");
    assert_that_a_search_moves_no_row(&mut session);
}

/// It is on the last line then, where no key would leave it.
#[test]
fn a_search_moves_no_row_after_functions_have_arrived_below_the_selected_one() {
    let world = with_changes(with_functions(3), vec![]);
    let mut session = open_without_functions(world, None, 8);
    session.press(Last);
    session.answer_held();
    assert!(session.lines()[5].starts_with('▎'));
    assert_that_a_search_moves_no_row(&mut session);
}

/// The search takes the first line there, because a person has to see what they type. The selected row
/// stays in sight, and none moves when the search ends.
#[test]
fn a_terminal_too_low_for_a_header_shows_the_search_in_its_first_line() {
    let header = "  dotfiles   Search █ type a file, commit, branch or worktree";
    for (downs, ups) in [(0, 0), (3, 0), (8, 0), (8, 3), (40, 0), (40, 3)] {
        let mut session = Session::open(World::new(), 80, 2);
        session.press_all(vec![Down; downs]);
        session.press_all(vec![Up; ups]);
        let selected = session.selected();
        session.press(Search);
        let lines = session.lines();
        assert_eq!(lines[0], header);
        assert!(lines[1].starts_with('▎'), "{downs} down, {ups} up");
        assert_eq!(session.selected(), selected);
        assert_eq!(cursor(&mut session), 20);
        session.press(Leave);
        assert_eq!(session.lines()[1], lines[1], "{downs} down, {ups} up");

        let mut session = Session::open(World::new(), 80, 1);
        session.press_all(vec![Down; downs]);
        let before = session.lines();
        session.press(Search);
        assert_eq!(session.lines(), [header]);
        assert_eq!(cursor(&mut session), 20);
        session.press(Leave);
        assert_eq!(session.lines(), before);
    }
}

#[test]
fn a_low_terminal_shows_matches_below_the_typed_text() {
    let header = screen(80, "\n  dotfiles   Search float█ ‖ 6 matches").remove(0);
    let header = header.as_str();
    let first = "▎   .config/nix/pkgs/rex-explorer-float.patch";
    let footer = "  type to narrow   ↑↓ select   → open   Tab next section   Esc clear   ";
    let rule = "─".repeat(80);
    for (height, expected) in [
        (1, &[header][..]),
        (2, &[header, first]),
        (3, &[header, first]),
        (7, &[header, "  FILES 3", first]),
        (8, &[header, &rule, "  FILES 3", first]),
    ] {
        let mut session = Session::open(World::new(), 80, height);
        search(&mut session, "float");
        let lines = session.lines();
        assert_eq!(lines[..expected.len()], *expected, "{height} lines");
        if height >= 3 {
            assert!(lines[usize::from(height) - 1].starts_with(footer));
        }
        assert_eq!(cursor(&mut session), 25);
    }
}

/// Each line of the screen in turn. A click on a row selects it, or opens it if it is selected.
#[test]
fn a_click_during_a_search_never_hits_a_neighbor() {
    for height in [1, 2, 3, 7, 8, 14] {
        for y in 0..height {
            let mut session = Session::open(World::new(), 100, height);
            search(&mut session, "float");
            let before = session.lines();
            let line = before[usize::from(y)].clone();
            session.press(Click { y });
            if line.starts_with('▎') {
                assert!(!session.app.is_typing(), "{height} lines: {line}");
            } else if line.starts_with("    ") {
                assert_eq!(session.selected(), line.trim(), "{height} lines");
            } else {
                assert_screen(session.lines(), before);
            }
        }
    }
}

/// The screen in these colors.
fn drawn(session: &Session, theme: &Theme) -> Buffer {
    let mut buffer = Buffer::empty(session.terminal.backend().buffer().area);
    ui::draw(&mut buffer, &session.app.view(session.now()), theme);
    buffer
}

/// The last two are a terminal that shows no RGB colors, and one with `NO_COLOR`.
#[test]
fn the_cursor_and_the_rule_of_a_search_have_the_color_of_the_selection_bar() {
    let purple = Color::Rgb(128, 0, 128);
    let with_bar = |color, shows_rgb| {
        let bar = Part::named("selection_bar").unwrap();
        let colors = Colors {
            always: HashMap::from([(bar, color)]),
            ..Colors::default()
        };
        Theme::with_colors(&Palette::default(), shows_rgb, &colors)
    };
    let mut open = Session::open(World::new(), 80, 24);
    let closed = Session::open(World::new(), 80, 24);
    search(&mut open, "float");
    for (theme, color, frame) in [
        (Session::theme(), Color::Indexed(1), Color::Indexed(8)),
        (
            with_bar(Color::Indexed(5), true),
            Color::Indexed(5),
            Color::Indexed(8),
        ),
        (with_bar(purple, true), purple, Color::Indexed(8)),
        (
            with_bar(purple, false),
            Color::Indexed(1),
            Color::Indexed(8),
        ),
        (Theme::without_colors(), Color::Reset, Color::Reset),
    ] {
        let searching = drawn(&open, &theme);
        assert_eq!(searching[(25, 0)].symbol(), "█");
        assert_eq!(searching[(25, 0)].fg, color);
        assert_eq!(searching[(25, 0)].modifier, Modifier::empty());
        let without = drawn(&closed, &theme);
        for x in 0..80 {
            let rule = &searching[(x, 1)];
            assert_eq!((rule.symbol(), rule.fg), ("─", color));
            assert_eq!(rule.modifier, Modifier::empty());
            for frame_line in [&without[(x, 1)], &searching[(x, 22)], &without[(x, 22)]] {
                assert_eq!((frame_line.symbol(), frame_line.fg), ("─", frame));
                assert_eq!(frame_line.modifier, Modifier::DIM);
            }
        }
        // The word, which is as bold without colors.
        assert_eq!(searching[(13, 0)].symbol(), "S");
        assert_eq!(searching[(13, 0)].modifier, Modifier::BOLD);
    }
}

#[test]
fn the_parts_of_a_search_look_like_what_they_are() {
    let dim = Some(Color::Indexed(8));
    let mut session = Session::open(World::new(), 100, 34);
    session.press(Search);
    assert_eq!(session.style_at("type a file").fg, dim);
    session.app.type_text("float");
    let bold = |style: Style| style.add_modifier.contains(Modifier::BOLD);
    let word = session.style_at("Search");
    assert_eq!(word, session.style_at("FILES 3"), "as a heading");
    assert!(bold(session.style_at("float█")));
    assert!(bold(session.style_at("dotfiles")));
    assert_eq!(session.style_at("6 matches").fg, dim);

    // On a page both the repository and the title are dim.
    session.press(Open);
    search(&mut session, "x");
    for name in ["dotfiles › ", ".config/nix"] {
        let style = session.style_at(name);
        assert!(style.fg == dim && !bold(style), "{name}");
    }
}

#[test]
fn every_action_works_on_a_search_at_every_size() {
    for (width, height) in [
        (100, 30),
        (20, 3),
        (20, 10),
        (100, 1),
        (3, 5),
        (1, 1),
        (0, 0),
    ] {
        for text in ["", "rex", "zzz"] {
            for first in EVERY_ACTION {
                let mut session = Session::open(World::new(), width, height);
                search(&mut session, text);
                session.draw();
                session.press(first);
                session.draw();
                session.app.type_text("日");
                session.draw();
                session.app.erase();
                session.draw();
                session.resize(height, width);
                session.press(Leave);
                session.draw();
            }
        }
    }
}

#[test]
fn the_list_of_keys_over_a_search_takes_the_keys_and_leads_back_to_it() {
    let mut session = Session::open(World::new(), 100, 14);
    search(&mut session, "rex");
    session.press_all([Down; 7]);
    let before = session.lines();
    session.press(Help);
    assert!(!session.app.is_typing());
    session.press_all([Down, Last, Search]);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › KEYS");
    assert!(lines[13].starts_with("  ← back   q close"));
    let mut without = Session::open(World::new(), 100, 14);
    without.press_all([Help, Down, Last]);
    let theme = Session::theme();
    assert_eq!(drawn(&session, &theme), drawn(&without, &theme));
    assert_eq!(session.press(Leave), []);
    assert!(session.app.is_typing());
    assert_screen(session.lines(), before);
}

/// A file that the standard repository lists as changed.
const FLOAT: &str = ".config/rex/float.lua";

/// The page of a file without a change, opened from a search.
fn open_a_file(world: World, height: u16) -> Session {
    open_found(with_changes(world, vec![]), 100, height)
}

/// The page of the file as the repository has it.
fn open_found(world: World, width: u16, height: u16) -> Session {
    let mut session = Session::open(world, width, height);
    search(&mut session, "float.lua");
    session.press(Open);
    session
}

/// With these changes of the file and none of another one.
fn with_changes(mut world: World, changes: Vec<ChangedFile>) -> World {
    world.overview.changes = changes;
    world
}

/// The screen of the contract for a file without functions.
#[test]
fn a_file_shows_its_commits() {
    let mut session = open_a_file(World::new(), 10);
    assert_screen(
        session.lines(),
        screen(
            100,
            "
  dotfiles › .config/rex/float.lua
───
  COMMITS 3
▎   ● feat(rex): float over the window ‖ 5183bda    2h
    ● refactor(rex): move the float toggle ‖ 7f9ccd2    3h
    ● feat(rex): open DiffDeck ‖ 84b38cc   20h


───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
    let copied = session.press(Copy);
    assert_eq!(copied, [Effect::Copy(sha("5183bda").as_str().into())]);
}

/// The second commit gave the file its present name, and the third one knows only the old one.
#[test]
fn a_commit_of_a_file_opens_the_diff_of_that_file_under_the_name_it_had() {
    let [now, before] = [".config/rex/float.lua", ".config/rex/diffdeck.lua"];
    for (downs, commit, path, old_path) in [
        (0, "5183bda", now, None),
        (1, "7f9ccd2", now, Some(before)),
        (2, "84b38cc", before, None),
    ] {
        let mut session = open_a_file(World::new(), 30);
        session.press_all(vec![Down; downs]);
        let selected = session.selected();
        session.hold = true;
        session.press(Open);
        let target = DiffTarget {
            path: RepoPath::new(path),
            old_path: old_path.map(RepoPath::new),
            range: DiffRange::Commit(sha(commit)),
        };
        assert_eq!(session.held[0].1, Query::Diff(target));
        session.elapsed = Duration::from_millis(60);
        assert_eq!(session.lines()[0], format!("  dotfiles › {path}"));
        session.answer_held();
        let lines = session.lines();
        assert_eq!(lines[0], format!("  dotfiles › {path}   +3 −1"));
        assert!(lines[2].starts_with("    @@ 9"), "{lines:#?}");
        session.press(Back);
        assert_eq!(session.selected(), selected);
    }
}

#[test]
fn a_file_without_a_commit_says_so() {
    let mut world = World::new();
    world.file_history = vec![];
    let mut session = open_a_file(world, 30);
    let lines = session.lines();
    assert_eq!(
        lines[2..5],
        ["  COMMITS 0", "    This file has no commit yet", ""]
    );
    search(&mut session, "commit");
    assert_eq!(session.lines()[2], "    Nothing matches");
}

#[test]
fn a_search_on_the_page_of_a_file_narrows_its_commits() {
    let mut session = open_a_file(World::new(), 10);
    session.hold = true;
    search(&mut session, "float");
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["float", "2 matches"]);
    assert_eq!(lines[2], "  COMMITS 2");
    assert!(lines[3].starts_with("▎   ● feat(rex): float over the window"));
    assert!(lines[4].starts_with("    ● refactor(rex): move the float toggle"));
    assert_eq!(lines[5], "");
    session.press(Down);
    let selected = session.selected();
    session.press(Leave);
    assert_eq!(session.lines()[2], "  COMMITS 3");
    assert_eq!(session.selected(), selected);
    assert!(session.held.is_empty(), "asked {:?}", session.held);
}

/// The last commit knows a renamed file only by its old name.
#[test]
fn a_file_is_asked_for_by_its_name_in_the_last_commit() {
    let mut world = World::new();
    world.overview.changes[3].kind = ChangeKind::Renamed;
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    let mut session = Session::open(world, 100, 30);
    for (text, committed_as) in [("float.lua", "old.lua"), ("init.lua", "nvim/init.lua")] {
        search(&mut session, text);
        let path = RepoPath::new(session.selected());
        session.hold = true;
        session.press(Open);
        let query = Query::File {
            path,
            committed_as: RepoPath::new(committed_as),
        };
        assert_eq!(session.held[0].1, query);
        session.hold = false;
        session.answer_held();
        session.press_all([Back, Leave]);
    }
}

#[test]
fn a_refresh_brings_a_new_commit_of_a_file_and_keeps_the_row() {
    let mut session = open_a_file(World::new(), 30);
    session.press(Down);
    let selected = session.selected();
    let new = FileCommit {
        commit: commit("abcdef0", MINUTE, "fix(rex): the newest"),
        ..session.world.file_history[0].clone()
    };
    session.world.file_history.insert(0, new);
    session.refresh();
    let lines = session.lines();
    assert_eq!(lines[2], "  COMMITS 4");
    assert!(lines[3].contains("the newest"));
    assert_eq!(session.selected(), selected);
}

#[test]
fn a_file_with_a_change_shows_it_above_its_commits() {
    let mut session = open_found(World::new(), 80, 13);
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › .config/rex/float.lua
───
  CHANGES 1
▎   M  .config/rex/float.lua ‖ +37 −11

  COMMITS 3
    ● feat(rex): float over the window ‖ 5183bda    2h
    ● refactor(rex): move the float toggle ‖ 7f9ccd2    3h
    ● feat(rex): open DiffDeck ‖ 84b38cc   20h


───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
    session.press(NextGroup);
    assert!(session.selected().starts_with("● feat(rex): float over"));
}

#[test]
fn an_untracked_file_shows_its_change_above_the_commits_it_does_not_have() {
    let mut world = with_changes(
        World::new(),
        vec![file(FLOAT, ChangeKind::Untracked, 21, 0)],
    );
    world.file_history = vec![];
    let mut session = open_found(world, 80, 30);
    let lines = session.lines();
    assert_eq!(lines[2], "  CHANGES 1");
    assert!(lines[3].starts_with("▎   +  .config/rex/float.lua"));
    assert_eq!(
        lines[4..8],
        ["", "  COMMITS 0", "    This file has no commit yet", ""]
    );
}

/// The query of the page that the selected row opens. The row stays selected.
fn opened_by(session: &mut Session) -> Query {
    session.hold = true;
    session.press(Open);
    let (_, query) = session.held.remove(0);
    session.held.clear();
    session.press(Back);
    session.hold = false;
    query
}

/// Staged, untracked, renamed without a commit, and two changes: deleted in the index, and there
/// again on disk.
#[test]
fn the_change_of_a_file_is_the_last_row_that_the_first_screen_has_for_it() {
    let staged = ChangedFile {
        staged: true,
        ..file(FLOAT, ChangeKind::Modified, 3, 1)
    };
    let renamed = ChangedFile {
        old_path: Some(RepoPath::new("window.lua")),
        ..file(FLOAT, ChangeKind::Renamed, 0, 2)
    };
    let untracked = file(FLOAT, ChangeKind::Untracked, 21, 0);
    let deleted = file(FLOAT, ChangeKind::Deleted, 0, 40);
    for (changes, row) in [
        (vec![staged], "M● .config/rex/float.lua"),
        (vec![renamed], "R  .config/rex/float.lua"),
        (vec![untracked.clone()], "+  .config/rex/float.lua"),
        (vec![deleted, untracked], "+  .config/rex/float.lua"),
    ] {
        let mut first_screen = Session::open(with_changes(World::new(), changes.clone()), 80, 30);
        first_screen.press_all(vec![Down; changes.len() - 1]);
        let mut page = open_found(with_changes(World::new(), changes), 80, 30);
        assert!(page.selected().starts_with(row), "{}", page.selected());
        assert_eq!(page.lines()[2], "  CHANGES 1");
        assert_eq!(page.selected(), first_screen.selected());
        assert_eq!(opened_by(&mut page), opened_by(&mut first_screen));
    }
}

#[test]
fn the_change_of_a_file_opens_as_its_diff_and_left_leads_back_to_it() {
    let mut session = open_found(World::new(), 100, 30);
    let page = session.lines();
    let target = DiffTarget {
        path: RepoPath::new(FLOAT),
        old_path: None,
        range: DiffRange::Uncommitted {
            work_tree: "/home/mei/dotfiles".into(),
        },
    };
    assert_eq!(opened_by(&mut session), Query::Diff(target));
    session.press(Open);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › .config/rex/float.lua   +3 −1");
    assert!(lines[2].starts_with("    @@ 9"), "{lines:#?}");
    session.press(Back);
    assert_screen(session.lines(), page);
}

/// Whether the change is committed or thrown away, and whichever answer comes first. A page below
/// another one is not asked again, but the overview is.
#[test]
fn the_change_of_a_file_goes_when_a_refresh_does_not_list_it_any_more() {
    let new = FileCommit {
        commit: commit("abcdef0", MINUTE, "feat(rex): the change"),
        ..file_history().remove(0)
    };
    for committed in [vec![], vec![new]] {
        for (overview_comes_first, is_on_top) in
            [(true, true), (true, false), (false, true), (false, false)]
        {
            let mut session = open_found(World::new(), 100, 30);
            assert_eq!(session.lines()[2], "  CHANGES 1");
            if !is_on_top {
                session.press_all([Down, Open]);
            }
            session.world.overview.changes.remove(3);
            session.world.file_history = [&committed[..], &file_history()].concat();
            session.hold = true;
            session.refresh();
            if overview_comes_first {
                session.held.reverse();
            }
            session.answer_held();
            if !is_on_top {
                session.press(Back);
            }
            let lines = session.lines();
            let commits = 3 + if is_on_top { committed.len() } else { 0 };
            assert_eq!(lines[2], format!("  COMMITS {commits}"));
            assert!(session.selected().starts_with('●'), "{lines:#?}");
        }
    }
}

/// The page is below another one. The diff on top is about a commit and is not asked again.
#[test]
fn a_new_change_reaches_the_page_of_a_file_below_another_page() {
    let mut session = open_a_file(World::new(), 30);
    session.press(Open);
    let new = file(FLOAT, ChangeKind::Modified, 5, 6);
    session.world.overview.changes.push(new);
    session.refresh();
    session.press(Back);
    let lines = session.lines();
    assert_eq!(lines[2], "  CHANGES 1");
    assert!(lines[3].ends_with("+5 −6"), "{lines:#?}");
    assert!(session.selected().starts_with("● feat(rex): float over"));
}

/// The page keeps the name it was opened with, and the overview knows the new one.
#[test]
fn a_file_that_is_renamed_while_its_page_is_open_keeps_its_change() {
    let mut session = open_found(World::new(), 100, 30);
    session.world.overview.changes[3] = ChangedFile {
        old_path: Some(RepoPath::new(FLOAT)),
        ..file(".config/rex/window.lua", ChangeKind::Renamed, 1, 0)
    };
    session.refresh();
    let lines = session.lines();
    assert_eq!(lines[2], "  CHANGES 1");
    assert!(session.selected().starts_with("R  .config/rex/window.lua"));
}

#[test]
fn a_search_on_the_page_of_a_file_finds_its_change() {
    let mut session = open_found(World::new(), 100, 30);
    session.press(Last);
    search(&mut session, "float");
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["float", "3 matches"]);
    assert_eq!(lines[2], "  CHANGES 1");
    assert!(lines[3].starts_with("▎   M  .config/rex/float.lua"));
    assert_eq!(lines[4], "  COMMITS 2");
    session.press(Leave);
    assert!(session.selected().starts_with("M  .config/rex/float.lua"));
}

/// The commits of a file, the newest first and one a day.
fn numbered(total: i64) -> Vec<FileCommit> {
    let commits = (1..=total).rev().map(|n| FileCommit {
        commit: commit(
            &format!("{n:07}"),
            (total - n + 2) * DAY,
            &format!("feat(rex): float, part {n}"),
        ),
        path: RepoPath::new(FLOAT),
        old_path: None,
    });
    commits.collect()
}

/// In the last commit of a file. Two of them have the same name.
fn functions() -> Vec<SeenFunction> {
    let functions = [
        function("open", 8, 31),
        function("toggle", 35, 60),
        function("draw", 64, 99),
        function("draw", 103, 140),
        function("close", 144, 150),
    ];
    let seen = |function| SeenFunction {
        version: sha("f10a7"),
        function,
    };
    functions.map(seen).into()
}

/// The file has a change, so many commits, and functions.
fn with_functions(commits: i64) -> World {
    World {
        file_history: numbered(commits),
        functions: Ok(functions()),
        ..World::new()
    }
}

/// The screen of the contract.
#[test]
fn a_file_shows_its_change_its_newest_commits_and_its_functions() {
    let mut session = open_found(with_functions(12), 80, 24);
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › .config/rex/float.lua
───
  CHANGES 1
▎   M  .config/rex/float.lua ‖ +37 −11

  COMMITS 12
    ● feat(rex): float, part 12 ‖ 0000012    2d
    ● feat(rex): float, part 11 ‖ 0000011    3d
    ● feat(rex): float, part 10 ‖ 0000010    4d
    ● feat(rex): float, part 9 ‖ 0000009    5d
    ● feat(rex): float, part 8 ‖ 0000008    6d
    ● feat(rex): float, part 7 ‖ 0000007    7d
    ● feat(rex): float, part 6 ‖ 0000006    8d
    ● feat(rex): float, part 5 ‖ 0000005    9d
      all 12 commits ›

  FUNCTIONS 5
      open ‖ line   8
      toggle ‖ line  35
      draw ‖ line  64
      draw ‖ line 103
      close ‖ line 144
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
    let mut starts = vec![];
    for _ in 0..3 {
        session.press(NextGroup);
        starts.push(session.selected().split("  ").next().unwrap().to_owned());
    }
    assert_eq!(starts, ["● feat(rex): float, part 12", "open", "open"]);
}

#[test]
fn a_file_without_a_change_shows_its_commits_and_its_functions() {
    let world = with_changes(with_functions(3), vec![]);
    let mut session = open_found(world, 80, 16);
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › .config/rex/float.lua
───
  COMMITS 3
▎   ● feat(rex): float, part 3 ‖ 0000003    2d
    ● feat(rex): float, part 2 ‖ 0000002    3d
    ● feat(rex): float, part 1 ‖ 0000001    4d
      all 3 commits ›

  FUNCTIONS 5
      open ‖ line   8
      toggle ‖ line  35
      draw ‖ line  64
      draw ‖ line 103
      close ‖ line 144
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
}

fn asks_for_functions(query: &Query) -> bool {
    matches!(query, Query::Functions { .. })
}

/// The page of the file while its functions are still on their way.
fn open_without_functions(world: World, limit: Option<usize>, height: u16) -> Session {
    let mut session = Session::open(world, 100, height);
    if let Some(limit) = limit {
        session.app = session.app.with_recent_commits(limit);
    }
    search(&mut session, "float.lua");
    session.hold = true;
    session.press(Open);
    session.answer_only(|query| !asks_for_functions(query));
    session
}

/// As long as nobody knows whether functions come, there are never more commits than stay then.
#[test]
fn the_commits_are_cut_to_the_newest_ones_above_functions() {
    for (limit, total) in [
        (None, 7),
        (None, 8),
        (None, 9),
        (Some(3), 2),
        (Some(3), 3),
        (Some(3), 4),
    ] {
        let newest = total.min(limit.unwrap_or(8));
        let loading = (total > newest).then(|| "Loading…".to_owned());
        let all = Some(format!("all {total} commits ›"));
        for (functions, commits, last) in [
            (None, newest, loading),
            (Some(Ok(functions())), newest, all.clone()),
            (Some(Err(failure())), newest, all),
            (Some(Ok(vec![])), total, None),
        ] {
            let mut world = with_functions(total as i64);
            let is_late = functions.is_none();
            world.functions = functions.unwrap_or(Ok(vec![]));
            let mut session = open_without_functions(world, limit, 34);
            if !is_late {
                session.answer_held();
            }
            let lines = session.lines();
            assert_eq!(lines[5], format!("  COMMITS {total}"));
            let rows = lines[6..32].iter().map(|line| line.trim());
            let rows: Vec<_> = rows.take_while(|row| !row.is_empty()).collect();
            let (found, rest) = rows.split_at(commits);
            assert!(found.iter().all(|row| row.starts_with('●')), "{lines:#?}");
            assert_eq!(rest, last.as_slice(), "{limit:?} of {total}: {lines:#?}");
        }
    }
}

#[test]
fn one_commit_above_functions_is_not_written_as_many() {
    let mut session = open_found(with_functions(1), 100, 34);
    assert_eq!(session.lines()[7], "      all 1 commit ›");
}

#[test]
fn a_file_without_a_commit_has_no_row_that_leads_to_all_of_them() {
    for functions in [Ok(vec![]), Err(failure())] {
        let mut world = with_functions(0);
        world.functions = functions;
        let mut session = open_found(world, 100, 34);
        assert_eq!(
            session.lines()[5..8],
            ["  COMMITS 0", "    This file has no commit yet", ""]
        );
    }
}

#[test]
fn the_row_below_the_commits_of_a_file_leads_to_all_of_them_and_left_back() {
    let mut world = with_functions(12);
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    let mut session = open_found(world, 80, 20);
    session.press_all([NextGroup, NextGroup, Up]);
    assert_eq!(session.selected(), "all 12 commits ›");
    let before = session.lines();
    let query = Query::FileCommits {
        path: RepoPath::new(FLOAT),
        committed_as: RepoPath::new("old.lua"),
    };
    assert_eq!(opened_by(&mut session), query);
    session.press(Open);
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › COMMITS  .config/rex/float.lua
───
▎   ● feat(rex): float, part 12 ‖ 0000012    2d
    ● feat(rex): float, part 11 ‖ 0000011    3d
    ● feat(rex): float, part 10 ‖ 0000010    4d
    ● feat(rex): float, part 9 ‖ 0000009    5d
    ● feat(rex): float, part 8 ‖ 0000008    6d
    ● feat(rex): float, part 7 ‖ 0000007    7d
    ● feat(rex): float, part 6 ‖ 0000006    8d
    ● feat(rex): float, part 5 ‖ 0000005    9d
    ● feat(rex): float, part 4 ‖ 0000004   10d
    ● feat(rex): float, part 3 ‖ 0000003   11d
    ● feat(rex): float, part 2 ‖ 0000002   12d
    ● feat(rex): float, part 1 ‖ 0000001   13d




───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
    session.press(Last);
    let target = DiffTarget {
        path: RepoPath::new(FLOAT),
        old_path: None,
        range: DiffRange::Commit(sha("0000001")),
    };
    assert_eq!(opened_by(&mut session), Query::Diff(target));
    session.world.file_history = numbered(13);
    session.refresh();
    assert!(session.lines()[2].contains("part 13"));
    assert!(session.selected().contains("part 1 "));
    session.press(Back);
    assert_eq!(session.selected(), "all 12 commits ›");
    assert_eq!(session.lines()[2..], before[2..]);
}

/// Both start together. Without its commits a page has nothing to put the functions below.
#[test]
fn functions_that_come_first_wait_for_the_commits() {
    let mut session = Session::open(with_functions(12), 100, 34);
    search(&mut session, "float.lua");
    let first_screen = session.lines();
    session.hold = true;
    session.press(Open);
    let [path, committed_as] = [FLOAT, FLOAT].map(RepoPath::new);
    let asked: Vec<_> = session
        .held
        .iter()
        .map(|(_, query)| query.clone())
        .collect();
    let expected = [
        Query::File {
            path: path.clone(),
            committed_as: committed_as.clone(),
        },
        Query::Functions { path, committed_as },
    ];
    assert_eq!(asked, expected);

    session.answer_only(asks_for_functions);
    assert_eq!(session.lines(), first_screen);
    session.elapsed = Duration::from_millis(60);
    assert_eq!(session.lines()[2..4], ["    Loading…", ""]);
    session.answer_held();
    let mut at_once = open_found(with_functions(12), 100, 34);
    assert_screen(session.lines(), at_once.lines());
}

/// The selection can be on the last line of the screen, where a page keeps one more row in sight
/// if there is one.
#[test]
fn no_row_moves_when_the_functions_arrive() {
    let answers = [Ok(functions()), Ok(vec![]), Err(failure())];
    for (total, height) in [(1, 8), (3, 8), (3, 9), (3, 11), (8, 12), (12, 10), (12, 24)] {
        let last = usize::try_from(total).unwrap().min(8);
        for (downs, ups) in (0..=last).flat_map(|downs| [(downs, 0), (downs, 2)]) {
            for answer in &answers {
                let mut world = with_functions(total);
                world.functions = answer.clone();
                let mut session = open_without_functions(world, None, height);
                session.press_all(vec![Down; downs]);
                session.press_all(vec![Up; ups]);
                let is_there = |line: &&String| !matches!(line.trim(), "" | "Loading…");
                let body = 2..usize::from(height) - 2;
                let before = session.lines()[body.clone()].to_vec();
                let end = before.iter().rposition(|line| is_there(&line)).unwrap();
                session.answer_held();
                let after = session.lines()[body].to_vec();
                assert_eq!(after[..=end], before[..=end], "{downs} down, {ups} up");
            }
        }
    }
}

/// The rows are written again when the functions arrive, and the commits are older by then.
#[test]
fn the_page_stays_where_it_is_also_if_the_ages_of_its_commits_change() {
    let mut session = open_without_functions(with_functions(3), None, 8);
    session.press(Last);
    assert!(session.lines()[5].starts_with('▎'));
    let (load, query) = session.held.remove(0);
    let later = Now {
        unix: NOW + DAY,
        ..session.now()
    };
    let answer = session.world.answer(&query);
    session.app.receive(load, answer, later);
    let lines = session.lines();
    assert!(lines[5].starts_with("▎   ● feat(rex): float, part 1 "));
    assert!(lines[5].ends_with("   5d"), "{lines:#?}");
}

/// Below the last commit there is something now, and one key is enough to get there.
#[test]
fn down_leads_from_the_last_commit_to_what_arrived_below_it() {
    for (total, functions, next) in [
        (3, Ok(functions()), "all 3 commits ›"),
        (12, Ok(functions()), "all 12 commits ›"),
        (12, Err(failure()), "all 12 commits ›"),
        (12, Ok(vec![]), "● feat(rex): float, part 4 "),
        (3, Ok(vec![]), "● feat(rex): float, part 1 "),
    ] {
        let mut world = with_functions(total);
        world.functions = functions;
        let mut session = open_without_functions(world, None, 8);
        session.press(Last);
        session.answer_held();
        session.press(Down);
        assert!(
            session.selected().starts_with(next),
            "{:?}",
            session.lines()
        );
    }
}

#[test]
fn functions_arrive_while_a_person_types() {
    let mut session = open_without_functions(with_functions(12), None, 10);
    search(&mut session, "part 1");
    session.press(Last);
    let before = session.lines();
    assert!(before[6].starts_with("▎   ● feat(rex): float, part 1 "));
    assert_eq!(typed(&mut session), ["part 1", ""], "there can be more");
    session.answer_held();
    assert_eq!(
        session.lines()[2..8],
        before[2..8],
        "no function has the text"
    );
    assert_eq!(typed(&mut session), ["part 1", "4 matches"]);

    let mut session = open_without_functions(with_functions(12), None, 10);
    search(&mut session, "toggle");
    assert_eq!(typed(&mut session), ["toggle", ""]);
    assert_eq!(session.lines()[2..4], ["    Nothing matches", ""]);
    session.answer_held();
    assert_eq!(typed(&mut session), ["toggle", "1 match"]);
    assert_eq!(session.lines()[2], "  FUNCTIONS 1");
    assert!(session.selected().starts_with("toggle"));
}

/// The selected commit is on the last line, and two functions have the letter as well.
#[test]
fn no_row_that_a_search_leaves_moves_when_the_functions_arrive() {
    let world = with_changes(with_functions(3), vec![]);
    let mut session = open_without_functions(world, None, 8);
    search(&mut session, "l");
    session.press(Last);
    let before = session.lines();
    assert!(before[5].starts_with("▎   ● feat(rex): float, part 1 "));
    session.answer_held();
    assert_eq!(session.lines()[2..6], before[2..6]);
    session.press(Down);
    assert!(session.selected().starts_with("toggle  "));
    session.press(Down);
    assert!(session.selected().starts_with("close  "));
}

#[test]
fn escape_shows_the_same_rows_also_if_functions_have_arrived_below_them() {
    for text in ["", "part"] {
        let world = with_changes(with_functions(3), vec![]);
        let mut session = open_without_functions(world, None, 8);
        session.press(Last);
        let before = session.lines();
        search(&mut session, text);
        session.press(Last);
        session.answer_held();
        session.press(Leave);
        assert_eq!(session.lines()[2..6], before[2..6], "{text:?}");
    }
}

#[test]
fn functions_arrive_below_a_commit_that_is_open() {
    let mut session = open_without_functions(with_functions(12), None, 24);
    session.press_all([Down; 8]);
    let page = session.lines();
    session.press(Open);
    session.answer_only(|query| !asks_for_functions(query));
    let diff = session.lines();
    assert!(diff[2].starts_with("    @@ 9"), "{diff:#?}");
    session.answer_held();
    assert_screen(session.lines(), diff);
    session.press(Back);
    let lines = session.lines();
    assert_eq!(lines[2..14], page[2..14]);
    assert_eq!(lines[14], "      all 12 commits ›");
}

#[test]
fn functions_of_a_page_that_is_left_are_dropped() {
    for functions in [Ok(functions()), Err(failure())] {
        let mut world = with_functions(12);
        world.functions = functions;
        let mut session = open_without_functions(world, None, 34);
        let load = session.held[0].0;
        assert!(session.app.wants(load));
        session.press_all([Back, Leave]);
        assert!(!session.app.wants(load));
        let first_screen = session.lines();
        session.answer_held();
        assert_screen(session.lines(), first_screen);
    }
}

#[test]
fn functions_that_cannot_be_read_are_explained_in_the_footer_until_a_refresh_works() {
    let mut world = with_functions(12);
    world.functions = Err(failure());
    let mut session = open_found(world, 100, 34);
    let lines = session.lines();
    let reason = "  git status: fatal: bad index fatal: ␛[31mgiving up";
    assert_eq!(lines[33], reason);
    assert!(!lines.iter().any(|line| line.contains("FUNCTIONS")));
    session.refresh();
    assert_eq!(session.lines(), lines, "it failed again");
    session.press(Open);
    assert_eq!(session.lines()[33], reason, "also on another page");
    session.press(Back);

    session.world.functions = Ok(functions());
    session.refresh();
    let lines = session.lines();
    assert!(lines[33].starts_with("  ↑↓ select"));
    assert_eq!(lines[16], "  FUNCTIONS 5");
}

/// The rows of a page stay when a refresh fails, and so do these.
#[test]
fn functions_that_are_known_stay_when_a_refresh_cannot_read_them() {
    let mut session = open_found(with_functions(12), 100, 34);
    session.press(Last);
    let before = session.lines();
    session.world.functions = Err(failure());
    session.refresh();
    let lines = session.lines();
    assert_eq!(lines[..33], before[..33]);
    assert!(lines[33].starts_with("  git status: fatal: bad index"));
}

/// The page says why in the place of its rows. The functions have failed for the same reason.
#[test]
fn a_page_on_which_every_read_fails_says_it_once() {
    for functions_come_first in [true, false] {
        let mut world = with_functions(12);
        world.functions = Err(failure());
        let mut session = Session::open(world, 100, 34);
        search(&mut session, "float.lua");
        session.hold = true;
        session.press(Open);
        session.world.failure = Some(failure());
        let in_turn = |session: &mut Session| {
            session.answer_only(|query| asks_for_functions(query) == functions_come_first);
            session.answer_held();
        };
        in_turn(&mut session);
        let lines = session.lines();
        assert_eq!(lines[2], "    git status: fatal: bad index");
        assert!(lines[33].starts_with("  ↑↓ select"), "{}", lines[33]);

        // The commits work again, and now nothing else says that the functions do not.
        session.world.failure = None;
        session.refresh();
        in_turn(&mut session);
        let lines = session.lines();
        assert_eq!(lines[5], "  COMMITS 12");
        assert!(lines[33].starts_with("  git status: fatal"));
    }
}

/// The functions were there before the commits failed, and wait for commits that work.
#[test]
fn a_page_whose_commits_failed_shows_its_functions_as_soon_as_it_has_commits() {
    let mut session = Session::open(with_functions(12), 100, 34);
    search(&mut session, "float.lua");
    session.hold = true;
    session.press(Open);
    session.answer_only(asks_for_functions);
    session.world.failure = Some(failure());
    session.answer_held();
    let lines = session.lines();
    assert_eq!(lines[2], "    git status: fatal: bad index");
    assert!(lines[33].starts_with("  ↑↓ select"), "it is not said twice");
    session.world.failure = None;
    session.refresh();
    session.answer_only(|query| matches!(query, Query::File { .. }));
    assert_eq!(session.held.len(), 2, "the functions and the overview");
    let mut at_once = open_found(with_functions(12), 100, 34);
    assert_screen(session.lines(), at_once.lines());
}

/// Those of a large file take longer than a refresh.
#[test]
fn a_refresh_neither_repeats_nor_awaits_functions_that_are_on_their_way() {
    let mut session = open_without_functions(with_functions(12), None, 34);
    let load = session.held[0].0;
    session.refresh();
    let asked: Vec<_> = session.held.iter().map(|(_, query)| query).collect();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(matches!(asked[1], Query::File { .. }), "{asked:?}");
    assert_eq!(*asked[2], Query::Overview);
    session.answer_only(|query| !asks_for_functions(query));
    assert!(!session.app.is_refreshing());
    assert_eq!(session.held[0].0, load);
    session.answer_held();
    assert_eq!(session.lines()[16], "  FUNCTIONS 5");

    // Now they are there, and are asked for again and awaited.
    session.refresh();
    assert_eq!(session.held.len(), 3);
    session.answer_only(|query| !asks_for_functions(query));
    assert!(session.app.is_refreshing());
    assert_eq!(
        session.lines()[16],
        "  FUNCTIONS 5",
        "until there are newer ones"
    );
    session.answer_held();
    assert!(!session.app.is_refreshing());
}

/// The refresh works, but it did not ask for the functions.
#[test]
fn a_refresh_does_not_take_away_why_functions_fail_that_it_did_not_ask_for() {
    for functions_come_first in [true, false] {
        let mut world = with_functions(12);
        world.functions = Err(failure());
        let mut session = open_without_functions(world, None, 34);
        session.refresh();
        session.answer_only(|query| asks_for_functions(query) == functions_come_first);
        session.answer_held();
        assert!(!session.app.is_refreshing());
        let footer = session.lines().swap_remove(33);
        assert!(footer.starts_with("  git status: fatal"), "{footer}");
    }
}

#[test]
fn a_search_on_the_page_of_a_file_looks_through_all_commits_and_functions() {
    let mut world = with_functions(12);
    world.file_history[10].commit.subject = "feat(rex): the first toggle".into();
    let mut session = open_found(world, 80, 12);
    session.press_all([Down; 2]);
    let before = session.selected();
    search(&mut session, "toggle");
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › .config/rex/float.lua   Search toggle█ ‖ 2 matches
───
  COMMITS 1
▎   ● feat(rex): the first toggle ‖ 0000002   12d
  FUNCTIONS 1
      toggle ‖ line  35




───
  type to narrow   ↑↓ select   → open   Tab next section   Esc clear",
        ),
    );
    session.press(Leave);
    assert_eq!(
        session.selected(),
        before,
        "the page does not show that commit"
    );
    search(&mut session, "toggle");
    session.press(NextGroup);
    session.press(NextGroup);
    session.press(Leave);
    let selected = session.selected();
    assert!(selected.starts_with("toggle  ") && selected.ends_with("  line  35"));
    // The row that leads to all commits is none of them.
    search(&mut session, "all");
    assert_eq!(typed(&mut session), ["all", "0 matches"]);
    assert_eq!(session.lines()[2], "    Nothing matches");
}

/// Lines are written above them, and the second one stays selected on its new line.
#[test]
fn two_functions_of_the_same_name_are_two_rows() {
    let mut session = open_found(with_functions(1), 100, 34);
    let copied = |session: &mut Session| match session.press(Copy).as_slice() {
        [Effect::Copy(text)] => text.clone(),
        other => panic!("copied nothing: {other:?}"),
    };
    let mut lines = vec![];
    session.press_all([Last, Up, Up]);
    for _ in 0..2 {
        lines.push(copied(&mut session));
        session.press(Down);
    }
    let expected = [".config/rex/float.lua:64", ".config/rex/float.lua:103"];
    assert_eq!(lines, expected);

    session.press(Up);
    for function in session.world.functions.as_mut().unwrap() {
        let (first, last) = function.function.lines.clone().into_inner();
        function.function.lines = first + 7..=last + 7;
    }
    session.refresh();
    assert_eq!(copied(&mut session), ".config/rex/float.lua:110");
}

#[test]
fn functions_with_japanese_names_keep_the_lines_in_one_column() {
    let mut world = with_functions(3);
    let names = ["広縁を開く", "ﾌﾟﾛｸﾞﾗﾑ", "が\u{3099}👨‍👩‍👧", "plain"];
    let functions = world.functions.as_mut().unwrap();
    for (function, name) in functions.iter_mut().zip(names) {
        function.function.name = name.into();
    }
    functions[4].function.name = "とても長い名前".repeat(9);
    let mut session = open_found(world, 80, 34);
    let lines = session.lines();
    assert_eq!(lines[11], "  FUNCTIONS 5");
    let buffer = session.terminal.backend().buffer();
    for (y, number) in (12..=16).zip(["  8", " 35", " 64", "103", "144"]) {
        let right: String = (70..80).map(|x| buffer[(x, y)].symbol()).collect();
        assert_eq!(
            right,
            format!("line {number}  "),
            "{}",
            lines[usize::from(y)]
        );
    }
    assert!(lines[12].starts_with("      広縁を開く  "), "{lines:#?}");
    assert!(lines[16].ends_with("名前とて…   line 144"), "{}", lines[16]);

    search(&mut session, "ﾌﾟﾛ");
    assert_eq!(session.lines()[2], "  FUNCTIONS 1");
}

#[test]
fn a_file_with_a_japanese_name_has_it_on_all_of_its_pages() {
    let path = "縁側/広縁の使い方.lua";
    let change = file(path, ChangeKind::Modified, 5, 6);
    let mut world = with_changes(with_functions(2), vec![change]);
    world.tracked = vec![RepoPath::new(path)];
    let mut session = Session::open(world, 80, 18);
    search(&mut session, "広縁");
    session.press(Open);
    assert_screen(
        session.lines(),
        screen(
            80,
            "
  dotfiles › 縁側/広縁の使い方.lua
───
  CHANGES 1
▎   M  縁側/広縁の使い方.lua ‖ +5 −6

  COMMITS 2
    ● feat(rex): float, part 2 ‖ 0000002    2d
    ● feat(rex): float, part 1 ‖ 0000001    3d
      all 2 commits ›

  FUNCTIONS 5
      open ‖ line   8
      toggle ‖ line  35
      draw ‖ line  64
      draw ‖ line 103
      close ‖ line 144
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
    );
    session.press_all([NextGroup, NextGroup]);
    let copied = session.press(Copy);
    assert_eq!(copied, [Effect::Copy(format!("{path}:8"))]);
    session.press(Open);
    // The page of a function has its header from the answer.
    let header = "  dotfiles › FUNCTION  toggle   line 35   縁側/広縁の使い方.lua";
    assert_eq!(session.lines()[0], header);
    session.press_all([Back, Up, Open]);
    let header = "  dotfiles › COMMITS  縁側/広縁の使い方.lua";
    assert_eq!(session.lines()[0], header);
}

#[test]
fn a_narrow_window_cuts_the_name_of_a_function_and_not_its_line() {
    let mut world = with_functions(3);
    world.functions.as_mut().unwrap()[4].function.name = "close_every_window".into();
    let mut session = open_found(world, 24, 34);
    assert_eq!(session.lines()[16], "      close…  line 144");
}

/// The page of the second function, opened from the page of its file.
fn open_a_function(world: World, width: u16, height: u16) -> Session {
    let mut session = open_found(world, width, height);
    session.press_all([NextGroup, NextGroup, Down, Open]);
    session
}

#[test]
fn a_function_shows_the_commits_that_changed_it() {
    let mut session = open_a_function(with_functions(12), 80, 24);
    let mut expected = screen(
        80,
        "
  dotfiles › FUNCTION  toggle   line 35   .config/rex/float.lua
───
  COMMITS 3
▎   ● feat(rex): float over the window ‖ 5183bda    2h
    ● refactor(rex): move the float toggle ‖ 7f9ccd2    3h
    ● feat(rex): toggle one window ‖ 1d0cf2a    4w
",
    );
    expected.resize(22, String::new());
    expected.extend(screen(
        80,
        "
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
    ));
    assert_screen(session.lines(), expected);
    assert_eq!(session.style_at("FUNCTION").fg, Some(Color::Reset));
    let dim = Some(Color::Indexed(8));
    assert_eq!(session.style_at("line 35").fg, dim);
    assert_eq!(session.style_at(".config").fg, dim);
    let copied = session.press(Copy);
    assert_eq!(copied, [Effect::Copy(sha("5183bda").as_str().into())]);
    session.press(Back);
    assert!(session.selected().starts_with("toggle  "));
}

/// The two of the same name differ in their lines.
#[test]
fn a_function_is_asked_for_as_it_was_seen() {
    let mut world = with_functions(12);
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    let mut session = open_found(world, 100, 34);
    session.press_all([NextGroup, NextGroup]);
    for seen in functions() {
        let name = seen.function.name.clone();
        let line = *seen.function.lines.start();
        let query = Query::Function {
            path: RepoPath::new(FLOAT),
            committed_as: RepoPath::new("old.lua"),
            seen,
        };
        assert_eq!(opened_by(&mut session), query);
        session.hold = true;
        session.press(Open);
        session.elapsed += Duration::from_millis(60);
        let lines = session.lines();
        let header = format!("  dotfiles › FUNCTION  {name}   line {line}   .config/rex/float.lua");
        assert_eq!(lines[0], header);
        assert_eq!(lines[2], "    Loading…");
        session.held.clear();
        session.press_all([Back, Down]);
    }
}

/// The lines are those of the last commit, which has the file under its old name.
#[test]
fn a_commit_of_a_function_opens_what_it_did_to_the_function() {
    let mut world = with_functions(12);
    world.function.as_mut().unwrap().path = RepoPath::new("old.lua");
    let mut session = open_a_function(world, 100, 30);
    let header = "  dotfiles › FUNCTION  toggle   line 35   .config/rex/float.lua";
    assert_eq!(session.lines()[0], header, "as on the page of the file");
    for (nth, commit, own_lines) in [
        (0, "5183bda", None),
        (1, "7f9ccd2", None),
        (3, "1d0cf2a", Some(30..=52)),
    ] {
        let target = DiffTarget {
            path: RepoPath::new("old.lua"),
            old_path: None,
            range: DiffRange::Function {
                tip: sha("c710ad5"),
                lines: 35..=60,
                commit: sha(commit),
                nth,
                own_lines,
            },
        };
        assert_eq!(opened_by(&mut session), Query::Diff(target));
        let before = session.lines();
        session.press(Open);
        let lines = session.lines();
        assert_eq!(lines[0], "  dotfiles › old.lua   +3 −1");
        assert!(lines[2].starts_with("    @@ 9"), "{lines:#?}");
        session.press(Back);
        assert_screen(session.lines(), before);
        session.press(Down);
    }
}

/// A function of 60 lines, some of which a commit has changed. Each line has its number in the patch.
fn patch_of_a_long_function(changed: RangeInclusive<u32>, kind: LineKind) -> Patch {
    let mut new = 0;
    let lines = (1..=60).map(|number| {
        let kind = if changed.contains(&number) {
            kind
        } else {
            LineKind::Context
        };
        new += u32::from(kind != LineKind::Removed);
        line(kind, number, new, &format!("step {number};"))
    });
    Patch {
        hunks: vec![Hunk {
            new_start: 1,
            context: String::new(),
            lines: lines.collect(),
        }],
        ..Patch::default()
    }
}

/// 20 rows of the diff are on the screen, and the first one is that of the hunk.
fn open_a_commit_of_a_function(patch: Patch) -> Session {
    open_a_commit_at(patch, 24)
}

fn open_a_commit_at(patch: Patch, height: u16) -> Session {
    let world = World {
        patch,
        ..with_functions(12)
    };
    let mut session = open_a_function(world, 80, height);
    session.press(Open);
    session
}

/// With as many lines above it as every other diff shows around a change, and the change below them.
#[test]
fn the_diff_of_a_function_opens_where_its_first_change_is_in_sight() {
    for kind in [LineKind::Added, LineKind::Removed] {
        let patch = patch_of_a_long_function(40..=45, kind);
        let mut session = open_a_commit_of_a_function(patch);
        assert!(session.selected().ends_with("step 40;"), "{kind:?}");
        let opened = session.lines();
        assert!(opened[2].ends_with("step 37;"), "{opened:#?}");
        assert!(opened[5].starts_with('▎'));
        assert!(opened[21].ends_with("step 56;"));

        session.press(Up);
        assert!(session.selected().ends_with("step 39;"));
        session.press(First);
        let top = session.lines();
        assert!(top[2].starts_with("    @@ 1"), "{top:#?}");
        assert!(session.selected().ends_with("step 1;"));
    }
}

#[test]
fn the_diff_of_a_function_does_not_open_past_its_last_line() {
    let patch = patch_of_a_long_function(58..=58, LineKind::Added);
    let mut session = open_a_commit_of_a_function(patch);
    assert!(session.selected().ends_with("step 58;"));
    let lines = session.lines();
    assert!(lines[2].ends_with("step 41;"), "{lines:#?}");
    assert!(lines[21].ends_with("step 60;"), "{lines:#?}");
}

/// The selection keeps a row below it from three rows on, so there is room for three lines above the
/// change only from five rows on.
#[test]
fn the_diff_of_a_function_opens_with_its_first_change_in_sight_on_a_low_screen() {
    for height in 1..=10 {
        let patch = patch_of_a_long_function(40..=45, LineKind::Added);
        let mut session = open_a_commit_at(patch, height);
        let lines = session.lines();
        let rows: Vec<_> = lines.iter().filter(|line| line.contains("step")).collect();
        let change = rows.iter().position(|row| row.starts_with('▎'));
        let room = match rows.len() {
            1 => 0,
            2 | 3 => 1,
            4 => 2,
            _ => 3,
        };
        assert_eq!(change, Some(room), "{lines:#?}");
        assert!(rows[room].ends_with("step 40;"), "{lines:#?}");
    }
}

/// The last row of the screen is in sight as well.
#[test]
fn the_diff_of_a_function_opens_at_its_top_if_a_change_is_in_sight_there() {
    for (changed, first) in [(3..=3, 1), (19..=60, 1), (1..=60, 1), (20..=20, 20)] {
        let patch = patch_of_a_long_function(changed.clone(), LineKind::Added);
        let mut session = open_a_commit_of_a_function(patch);
        let selected = session.selected();
        assert!(selected.ends_with(&format!("step {first};")), "{changed:?}");
    }
}

/// The same patch, as what a commit did to the whole file.
#[test]
fn a_diff_that_is_not_of_a_function_opens_at_its_top() {
    let world = World {
        patch: patch_of_a_long_function(40..=45, LineKind::Added),
        ..with_functions(12)
    };
    let mut session = open_found(world, 80, 24);
    for to_the_diff in [&[Open][..], &[Back, NextGroup, Open]] {
        session.press_all(to_the_diff.iter().copied());
        assert!(session.lines()[2].starts_with("    @@ 1"));
        assert!(session.selected().ends_with("step 1;"));
    }
}

#[test]
fn the_diff_of_a_function_goes_to_its_first_change_only_once() {
    let patch = patch_of_a_long_function(40..=45, LineKind::Added);
    for has_moved in [false, true] {
        let mut session = open_a_commit_of_a_function(patch.clone());
        session.press(Back);
        let load = load_of(&session.app.apply(Open, session.now()));
        let answer = Ok(Answer::Diff(patch.clone()));
        session.app.receive(load, answer, session.now());
        assert!(session.selected().ends_with("step 40;"));
        if has_moved {
            session.press(First);
        }
        let before = session.lines();

        let keyword: SyntaxSpans = vec![(0..4, Syntax::Keyword)];
        session.app.highlight(load, 0, vec![keyword; 60]);
        session.refresh();
        assert_screen(session.lines(), before.clone());
        session.resize(80, 20);
        session.resize(80, 30);
        let selected = if has_moved { "step 1;" } else { "step 40;" };
        assert!(session.selected().ends_with(selected));
        if has_moved {
            assert_eq!(session.lines()[2], before[2], "still at the top");
        }
    }
}

#[test]
fn a_search_on_the_page_of_a_function_narrows_its_commits() {
    let mut session = open_a_function(with_functions(12), 100, 30);
    search(&mut session, "toggle");
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["toggle", "2 matches"]);
    assert_eq!(lines[2], "  COMMITS 2");
    assert!(lines[3].starts_with("▎   ● refactor(rex): move the float toggle"));
    assert!(lines[4].starts_with("    ● feat(rex): toggle one window"));
    session.press_all([Down, Leave]);
    assert_eq!(session.lines()[2], "  COMMITS 3");
    assert!(session.selected().starts_with("● feat(rex): toggle one"));
}

/// A commit has renamed the function and written lines above it.
#[test]
fn a_refresh_follows_the_function_that_is_open() {
    let mut session = open_a_function(with_functions(12), 100, 30);
    session.press(Down);
    let selected = session.selected();
    let detail = session.world.function.as_mut().unwrap();
    detail.tip = sha("abcdef0");
    detail.function = function("switch", 41, 66);
    for found in &mut detail.commits {
        found.nth += 1;
    }
    let commit = commit("abcdef0", MINUTE, "refactor(rex): call it a switch");
    let new = FunctionCommit {
        commit,
        nth: 0,
        own_lines: None,
    };
    detail.commits.insert(0, new);
    session.refresh();
    let lines = session.lines();
    assert_eq!(
        lines[0],
        "  dotfiles › FUNCTION  switch   line 41   .config/rex/float.lua"
    );
    assert_eq!(lines[2], "  COMMITS 4");
    assert!(lines[3].contains("call it a switch"));
    assert_eq!(session.selected(), selected);
    let range = DiffRange::Function {
        tip: sha("abcdef0"),
        lines: 41..=66,
        commit: sha("7f9ccd2"),
        nth: 2,
        own_lines: None,
    };
    let Query::Diff(target) = opened_by(&mut session) else {
        panic!("a commit opens a diff");
    };
    assert_eq!(target.range, range);
}

#[test]
fn a_function_that_is_gone_keeps_its_rows_and_the_footer_says_why_until_it_is_back() {
    let mut session = open_a_function(with_functions(12), 100, 30);
    session.press(Down);
    let before = session.lines();
    let found = session.world.function.clone();
    session.world.function = Err(failure());
    session.refresh();
    let lines = session.lines();
    assert_eq!(lines[..29], before[..29]);
    assert!(lines[29].starts_with("  git status: fatal: bad index"));
    session.world.function = found;
    session.refresh();
    assert_screen(session.lines(), before);
}

#[test]
fn a_function_that_never_loaded_says_why_and_loads_on_the_next_refresh() {
    let mut world = with_functions(12);
    let found = std::mem::replace(&mut world.function, Err(failure()));
    let mut session = open_a_function(world, 100, 30);
    let lines = session.lines();
    assert_eq!(lines[2], "    git status: fatal: bad index");
    assert!(lines[29].starts_with("  ↑↓ select"));
    session.world.function = found;
    session.refresh();
    assert_eq!(session.lines()[2], "  COMMITS 3");
}

/// The end of the header goes first, and that is the path.
#[test]
fn a_narrow_window_keeps_the_name_and_the_line_of_a_function() {
    let mut world = with_functions(12);
    world.functions.as_mut().unwrap()[1].function.name = "縁側を開く".into();
    world.function.as_mut().unwrap().function.name = "縁側を開く".into();
    world.function.as_mut().unwrap().commits[0].commit.subject = "広縁を開け閉めする".into();
    let mut session = open_a_function(world, 50, 30);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › FUNCTION  縁側を開く   line 35   .…");
    assert_eq!(
        lines[3],
        screen(50, "\n▎   ● 広縁を開け閉めする ‖ 5183bda    2h")[0]
    );
    session.resize(30, 30);
    assert_eq!(session.lines()[3], "▎   ● 広縁を…  5183bda    2h");
}

/// It is a folder with a history of its own, which this repository does not know.
#[test]
fn a_repository_inside_this_one_has_no_history_here() {
    let mut world = World::new();
    world.overview.changes[5].path = RepoPath::new("vendor/other/");
    world.overview.changes[5].churn = Churn::NestedRepository;
    let mut session = Session::open(world, 100, 30);
    search(&mut session, "other/");
    assert_eq!(session.selected(), "vendor/other/");
    session.press(Open);
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["other/", "1 match"]);
    assert_eq!(
        lines[29],
        "  No history here: this is a separate repository"
    );
}

/// Neither starts git, and the way back is that of any other page.
#[test]
fn a_search_on_another_page_narrows_that_page() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([NextGroup, NextGroup, Up, Open]);
    session.press_all([Down; 3]);
    session.hold = true;
    search(&mut session, "number 5");
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["number 5", "15 matches"]);
    assert!(lines[2].starts_with("▎   ● commit number 5 "));
    assert!(lines[3].starts_with("    ● commit number 15 "));
    assert!(lines[16].starts_with("    ● commit number 59 "));
    assert_eq!(lines[17], "");
    session.press_all([Down; 2]);
    session.press(Leave);
    let lines = session.lines();
    assert!(session.selected().starts_with("● commit number 25 "));
    assert!(lines[33].starts_with("  ↑↓ select"), "{lines:#?}");

    search(&mut session, "zzz");
    session.press(Back);
    assert!(session.selected().starts_with("all 1335 commits"));
    assert!(session.held.is_empty(), "asked {:?}", session.held);
}

/// Headings count what is left of them, and what is no row to open goes.
#[test]
fn a_search_works_on_every_page_that_has_rows() {
    for (way, text, header, expected) in [
        // A commit: its message goes, and with it the lines that all files have together.
        (
            &[NextGroup, Open][..],
            "docs",
            "COMMIT  c710ad5   Search docs█ ‖ 1 match",
            &["  FILES 1", "▎   A  docs/rex.md"][..],
        ),
        // A branch that has diverged.
        (
            &[NextGroup, NextGroup, Down, Down, Down, Open],
            "ebi",
            "BRANCH  ebi   Search ebi█ ‖ 2 matches",
            &[
                "  COMMITS ONLY HERE 1",
                "▎   ● add ebi.nvim",
                "  CHANGED SINCE MAIN 1",
                "    A  nvim/lua/plugins/ebi.lua",
            ],
        ),
        // A worktree. Neither the row nor the heading shows the body.
        (
            &[Last, Open],
            "steep",
            "WORKTREE  i13-herdrex-trial   Search steep█ ‖ 1 match",
            &[
                "  COMMITS ONLY HERE 1",
                "▎   ● feat(tea): set out two cups",
                "",
            ],
        ),
        (
            &[Last, Open],
            "tea.rs",
            "WORKTREE  i13-herdrex-trial   Search tea.rs█ ‖ 2 matches",
            &[
                "  CHANGES 1",
                "▎   M  src/tea.rs",
                "  CHANGED SINCE MAIN 1",
                "    A  src/tea.rs",
            ],
        ),
        // The history, whose rows have no heading.
        (
            &[NextGroup, NextGroup, Up, Open],
            "number 12",
            "COMMITS  main   Search number 12█ ‖ 1 match",
            &["▎   ● commit number 12 ", ""],
        ),
    ] {
        let mut world = World::new();
        world.lineage.commits[1].body = "Let it steep.".into();
        let mut session = Session::open(world, 100, 34);
        session.press_all(way.iter().copied());
        let page = session.lines();
        search(&mut session, text);
        let lines = session.lines();
        let header = screen(100, &format!("\n  dotfiles › {header}"));
        assert_eq!(lines[0], header[0]);
        for (line, expected) in lines[2..].iter().zip(expected) {
            assert!(line.starts_with(expected), "{text}: {lines:#?}");
        }
        // All rows are back, and the bar may be beside another one.
        session.press(Leave);
        let without_bar = |lines: &[String]| lines[2..32].join("\n").replace('▎', " ");
        assert_eq!(without_bar(&session.lines()), without_bar(&page), "{text}");
    }
}

/// The same path in two lists is two rows, and each stays what it is.
#[test]
fn escape_on_a_worktree_stays_in_the_list_of_the_row() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open]);
    search(&mut session, "tea.rs");
    session.press(Down);
    let selected = session.selected();
    assert!(selected.starts_with("A  src/tea.rs"));
    session.press(Leave);
    assert_eq!(session.selected(), selected);
}

#[test]
fn a_refresh_keeps_the_search_of_the_page_it_reads() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open]);
    search(&mut session, "tea");
    session.press(Down);
    let selected = session.selected();
    let new = commit("abcdef0", MINUTE, "feat(tea): the newest");
    session.world.lineage.commits.insert(0, new);
    session.refresh();
    let lines = session.lines();
    assert_eq!(typed(&mut session), ["tea", "5 matches"]);
    assert_eq!(lines[4], "  COMMITS ONLY HERE 3");
    assert_eq!(session.selected(), selected);
}

#[test]
fn a_diff_and_the_list_of_keys_have_no_search() {
    for way in [&[Open][..], &[NextGroup, Open, Open], &[Help]] {
        let mut session = Session::open(World::new(), 100, 34);
        session.press_all(way.iter().copied());
        let before = session.lines();
        search(&mut session, "x");
        assert_screen(session.lines(), before);
        assert!(!session.app.is_typing());
    }
}

/// What `H` asks git on the selected row. Nothing is answered yet.
fn asked_by_history(session: &mut Session) -> Vec<Query> {
    session.hold = true;
    session.press(History);
    session
        .held
        .iter()
        .map(|(_, query)| query.clone())
        .collect()
}

/// What the page of a file asks.
fn page_of(path: &str, committed_as: &str) -> [Query; 2] {
    let [path, committed_as] = [path, committed_as].map(RepoPath::new);
    [
        Query::File {
            path: path.clone(),
            committed_as: committed_as.clone(),
        },
        Query::Functions { path, committed_as },
    ]
}

/// What the footer says after `H`, which has opened nothing and asked nobody.
fn said_by_history(session: &mut Session) -> String {
    let before = session.lines();
    assert_eq!(asked_by_history(session), []);
    session.hold = false;
    let mut lines = session.lines();
    let footer = lines.pop().unwrap();
    assert_eq!(lines, before[..lines.len()]);
    let end = before[lines.len()].trim_start_matches("  ↑↓ select");
    assert_ne!(end, before[lines.len()], "a page with its hints");
    message_in(&footer)
}

/// Without the percentage beside it.
fn message_in(footer: &str) -> String {
    let (message, _) = footer
        .trim()
        .split_once("  ")
        .unwrap_or((footer.trim(), ""));
    message.to_owned()
}

const NO_FILE: &str = "No history here: this row names no file";

/// Every row that stands for something else, on the first screen, on a history and on a branch.
#[test]
fn history_of_a_row_without_a_file_says_that_there_is_none() {
    let ways: [&[Action]; 6] = [
        &[NextGroup],
        &[NextGroup, NextGroup, Up],
        &[NextGroup, NextGroup],
        &[Last],
        &[NextGroup, NextGroup, Up, Open],
        &[NextGroup, NextGroup, Down, Down, Down, Open],
    ];
    for way in ways {
        let mut session = Session::open(World::new(), 100, 34);
        session.press_all(way.iter().copied());
        assert_eq!(said_by_history(&mut session), NO_FILE, "{way:?}");
    }
}

/// A page that is still loading has no row either.
#[test]
fn history_does_nothing_on_a_page_without_a_row() {
    let mut world = World::new();
    world.files = vec![];
    let mut session = Session::open(world, 100, 34);
    session.press_all([NextGroup, Open]);
    let commit = session.lines();
    assert_eq!(asked_by_history(&mut session), []);
    assert_screen(session.lines(), commit);

    session.press_all([Back, Open]);
    session.held.clear();
    session.elapsed = Duration::from_millis(60);
    let loading = session.lines();
    assert_eq!(asked_by_history(&mut session), []);
    assert_screen(session.lines(), loading);
}

#[test]
fn history_does_nothing_on_the_list_of_keys() {
    let to_a_page = |(_, actions): &Way| actions.last() != Some(&Help);
    for way in EVERY_PAGE.into_iter().filter(to_a_page) {
        let mut session = open_page(way, 100, 34);
        session.press(Help);
        let list = session.lines();
        assert_eq!(asked_by_history(&mut session), [], "{way:?}");
        assert_screen(session.lines(), list);
    }
}

/// A search has such a folder too, and says the same.
#[test]
fn history_of_a_repository_inside_this_one_says_that_it_is_a_separate_one() {
    let nested = ChangedFile {
        churn: Churn::NestedRepository,
        ..file("vendor/other/", ChangeKind::Untracked, 0, 0)
    };
    let mut world = with_changes(World::new(), vec![nested.clone()]);
    world.elsewhere = vec![nested];
    for way in [&[][..], &[Last, Open]] {
        let mut session = Session::open(world.clone(), 100, 34);
        session.press_all(way.iter().copied());
        assert!(session.selected().starts_with("+  vendor/other/"));
        let said = said_by_history(&mut session);
        assert_eq!(said, "No history here: this is a separate repository");
    }
}

/// Only a key that is no letter gets here. It does what Right does.
#[test]
fn history_of_a_result_of_a_search_opens_its_page_and_left_leads_back_to_the_search() {
    let mut world = World::new();
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    let mut session = Session::open(world, 100, 34);
    search(&mut session, "float");
    let names = [
        (FLOAT, "old.lua"),
        ("docs/float/README.md", "docs/float/README.md"),
    ];
    for (path, committed_as) in names {
        while session.selected() != path {
            session.press(Down);
        }
        let before = session.lines();
        let asked = asked_by_history(&mut session);
        assert_eq!(asked, page_of(path, committed_as));
        session.answer_held();
        assert_eq!(session.lines()[0], format!("  dotfiles › {path}"));
        session.press(Back);
        assert_screen(session.lines(), before);
        assert!(session.app.is_typing());
    }
}

const HERE_ALREADY: &str = "This is the history of this file already";

/// On its change, on a commit, on the row that leads to all of them, and on each of those.
#[test]
fn history_on_the_page_of_a_file_says_that_the_person_is_there() {
    let ways: [&[Action]; 4] = [
        &[Open],
        &[Open, NextGroup],
        &[Open, NextGroup, NextGroup, Up],
        ALL_COMMITS_OF_A_FILE,
    ];
    for way in ways {
        let mut session = open_page(("float.lua", way), 80, 24);
        assert_eq!(said_by_history(&mut session), HERE_ALREADY, "{way:?}");
    }
    let mut without_a_row = with_changes(World::new(), vec![]);
    without_a_row.file_history = vec![];
    let mut session = open_found(without_a_row, 80, 24);
    assert_eq!(said_by_history(&mut session), HERE_ALREADY);

    session.press(Back);
    session.hold = true;
    session.press(Open);
    session.held.clear();
    session.elapsed = Duration::from_millis(60);
    assert_eq!(session.lines()[2], "    Loading…");
    assert_eq!(said_by_history(&mut session), HERE_ALREADY);
}

#[test]
fn history_of_a_function_on_the_page_of_its_file_opens_what_right_opens() {
    let mut world = with_functions(12);
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    let mut session = open_found(world, 80, 24);
    session.press_all([NextGroup, NextGroup, Down]);
    let before = session.lines();
    let opened = opened_by(&mut session);
    assert!(matches!(opened, Query::Function { .. }));
    assert_eq!(asked_by_history(&mut session), [opened]);
    session.answer_held();
    let header = "  dotfiles › FUNCTION  toggle   line 35   .config/rex/float.lua";
    assert_eq!(session.lines()[0], header);
    session.press(Back);
    assert_screen(session.lines(), before);
}

/// The file is renamed and that is not committed. Every commit of the function has it under the old name.
#[test]
fn history_of_a_function_or_of_its_diff_opens_the_page_of_its_file() {
    let mut world = with_functions(12);
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    world.function.as_mut().unwrap().path = RepoPath::new("old.lua");
    for way in [&[][..], &[Down], &[Last], &[Open], &[Down, Open, Down]] {
        let mut session = open_a_function(world.clone(), 80, 24);
        session.press_all(way.iter().copied());
        let before = session.lines();
        let asked = asked_by_history(&mut session);
        assert_eq!(asked, page_of(FLOAT, "old.lua"), "{way:?}");
        session.answer_held();
        assert_eq!(session.lines()[0], "  dotfiles › .config/rex/float.lua");
        session.press(Back);
        assert_screen(session.lines(), before);
    }
}

#[test]
fn history_of_a_function_that_is_still_loading_opens_the_page_of_its_file() {
    let mut session = open_found(with_functions(12), 80, 24);
    session.press_all([NextGroup, NextGroup]);
    session.hold = true;
    session.press(Open);
    session.held.clear();
    session.elapsed = Duration::from_millis(60);
    assert_eq!(session.lines()[2], "    Loading…");
    let asked = asked_by_history(&mut session);
    assert_eq!(asked, page_of(FLOAT, FLOAT));
}

/// What `H` lets git look for.
fn looked_for(session: &mut Session) -> Origin {
    match asked_by_history(session).as_slice() {
        [Query::HistoryOf(origin)] => (**origin).clone(),
        other => panic!("one question expected: {other:?}"),
    }
}

/// HEAD can have such a file under another name, or never had it.
#[test]
fn history_of_a_file_from_any_other_list_is_looked_for() {
    let between = |new| DiffRange::Between {
        old: sha("cafe"),
        new: sha(new),
    };
    let elsewhere = DiffRange::Uncommitted {
        work_tree: "/home/mei/dotfiles/.bonsai/i13-herdrex-trial".into(),
    };
    let to_a_branch = &[NextGroup, NextGroup, Down, Down, Down, Open, NextGroup];
    let cases: [(&[Action], &str, Option<&str>, DiffRange); 4] = [
        (
            &[NextGroup, Open, Down],
            "new.lua",
            Some("old.lua"),
            DiffRange::Commit(sha("c710ad5")),
        ),
        (
            to_a_branch,
            "nvim/lua/plugins/ebi.lua",
            None,
            between("ebi"),
        ),
        (&[Last, Open], "src/tea.rs", None, elsewhere),
        (&[Last, Open, Last], "src/tea.rs", None, between("07d7601")),
    ];
    for (way, path, old_path, range) in cases {
        let mut world = World::new();
        world.files[1] = ChangedFile {
            old_path: Some(RepoPath::new("old.lua")),
            ..file("new.lua", ChangeKind::Renamed, 1, 0)
        };
        let mut session = Session::open(world, 100, 34);
        session.press_all(way.iter().copied());
        let expected = Origin {
            target: DiffTarget {
                path: RepoPath::new(path),
                old_path: old_path.map(RepoPath::new),
                range,
            },
            line: None,
            page: None,
        };
        let before = session.lines();
        assert_eq!(looked_for(&mut session), expected);
        session.answer_held();
        assert!(session.lines()[0].contains("FUNCTION  toggle"));
        session.press(Back);
        assert_screen(session.lines(), before);
    }
}

/// One line of each kind stands between two that did not change.
#[test]
fn history_of_a_line_is_looked_for_with_its_hunk_and_its_place_there() {
    let mut patch = patch();
    patch.hunks[1].lines = vec![
        line(LineKind::Context, 40, 40, "}"),
        line(LineKind::Removed, 41, 41, "fn close() {"),
        line(LineKind::Added, 42, 41, "fn close(window: Window) {"),
        line(LineKind::Added, 42, 42, "    window.close();"),
        line(LineKind::Context, 42, 43, "}"),
    ];
    let lines = [
        (0, 0, 0),
        (3, 0, 3),
        (4, 1, 0),
        (5, 1, 1),
        (6, 1, 2),
        (7, 1, 3),
        (8, 1, 4),
    ];
    for (downs, hunk, index) in lines {
        let hunk = patch.hunks[hunk].clone();
        let world = World {
            patch: patch.clone(),
            ..World::new()
        };
        let mut session = Session::open(world, 100, 34);
        session.press_all([NextGroup, Open, Open]);
        session.press_all(vec![Down; downs]);
        assert!(session.selected().ends_with(hunk.lines[index].text.trim()));
        let expected = Origin {
            target: DiffTarget {
                path: RepoPath::new(FLOAT),
                old_path: None,
                range: DiffRange::Commit(sha("c710ad5")),
            },
            line: Some(DiffLine { hunk, index }),
            page: None,
        };
        assert_eq!(looked_for(&mut session), expected);
    }
}

/// Otherwise a line without a function would lead to another copy of the page below. The file is renamed and
/// that is not committed.
#[test]
fn history_of_a_line_names_the_page_of_the_file_that_the_diff_was_opened_from() {
    let mut world = with_functions(12);
    world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
    let page = FileName {
        path: RepoPath::new(FLOAT),
        committed_as: RepoPath::new("old.lua"),
    };
    for to_the_diff in [
        &[Open][..],
        &[NextGroup, Open],
        &[NextGroup, NextGroup, Up, Open, Open],
    ] {
        let mut session = open_found(world.clone(), 100, 34);
        session.press_all(to_the_diff.iter().copied());
        let origin = looked_for(&mut session);
        assert_eq!(origin.page, Some(page.clone()), "{to_the_diff:?}");
        assert!(origin.line.is_some());
    }
}

/// A diff without a line to select: a binary file, no differences, one that failed, and one that loads.
#[test]
fn history_of_a_diff_without_a_line_is_that_of_the_file() {
    let binary = Patch {
        notes: vec!["Binary files differ".into()],
        ..Patch::default()
    };
    let answers = [
        Some(Ok(binary)),
        Some(Ok(Patch::default())),
        Some(Err(failure())),
        None,
    ];
    for answer in answers {
        let open = |way| {
            let mut session = open_page(way, 100, 34);
            session.hold = true;
            session.press(Open);
            match answer.clone() {
                Some(Ok(patch)) => session.world.patch = patch,
                Some(Err(failure)) => session.world.failure = Some(failure),
                None => session.held.clear(),
            }
            session.answer_held();
            session.elapsed = Duration::from_millis(60);
            session
        };
        let mut from_a_commit = open(("", &[NextGroup, Open]));
        let origin = looked_for(&mut from_a_commit);
        assert_eq!(origin.target.path, RepoPath::new(FLOAT));
        assert_eq!((origin.line, origin.page), (None, None), "{answer:?}");

        for to_the_file in [&[Open][..], ALL_COMMITS_OF_A_FILE] {
            let mut session = open(("float.lua", to_the_file));
            assert_eq!(said_by_history(&mut session), HERE_ALREADY, "{answer:?}");
        }
    }
}

/// The diff of a change that is not committed, with the second line of its second hunk selected.
fn open_a_line(world: World, height: u16) -> Session {
    let mut session = Session::open(world, 80, height);
    session.press_all([Down, Down, Down, Open, NextGroup, Down]);
    assert_eq!(session.selected(), "41 + // end");
    session
}

/// The page comes with what it shows, so it is never empty and asks for nothing.
#[test]
fn history_of_a_line_opens_the_page_of_its_function_with_its_commits() {
    let mut session = open_a_line(World::new(), 24);
    let before = session.lines();
    looked_for(&mut session);
    session.answer_held();
    let mut expected = screen(
        80,
        "
  dotfiles › FUNCTION  toggle   line 35   .config/rex/float.lua
───
  COMMITS 3
▎   ● feat(rex): float over the window ‖ 5183bda    2h
    ● refactor(rex): move the float toggle ‖ 7f9ccd2    3h
    ● feat(rex): toggle one window ‖ 1d0cf2a    4w
",
    );
    expected.resize(22, String::new());
    expected.extend(screen(
        80,
        "
───
  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
    ));
    assert_screen(session.lines(), expected);
    assert!(session.held.is_empty(), "asked {:?}", session.held);
    assert_eq!(session.app.deadline(session.now()), None);
    session.press(Back);
    assert_screen(session.lines(), before);
}

/// The repository with this answer to where a history is, and with functions in every file.
fn leading_to(destination: Destination) -> World {
    World {
        destination: Ok(destination),
        ..with_functions(12)
    }
}

fn to_the_file(without: Option<&str>) -> Destination {
    Destination::File {
        file: file_name(FLOAT),
        commits: numbered(12),
        without: without.map(str::to_owned),
    }
}

/// As on any page of a file, the functions come when they are found.
#[test]
fn history_of_a_line_outside_of_a_function_opens_the_page_of_its_file_with_its_commits() {
    let mut session = open_a_line(leading_to(to_the_file(None)), 24);
    let before = session.lines();
    looked_for(&mut session);
    session.answer_held();
    let asked: Vec<_> = session.held.iter().map(|(_, query)| query).collect();
    assert_eq!(asked, [&page_of(FLOAT, FLOAT)[1]]);
    let lines = session.lines();
    assert_eq!(lines[0], "  dotfiles › .config/rex/float.lua");
    assert_eq!(lines[2], "  CHANGES 1");
    assert!(lines[3].starts_with("▎   M  .config/rex/float.lua"));
    assert_eq!(lines[5], "  COMMITS 12");
    assert!(lines[6].starts_with("    ● feat(rex): float, part 12"));
    assert_eq!(lines[14], "    Loading…");
    assert!(lines[23].starts_with("  ↑↓ select"), "{lines:#?}");

    session.answer_held();
    let mut by_right = open_found(with_functions(12), 80, 24);
    assert_screen(session.lines(), by_right.lines());
    session.press(Back);
    assert_screen(session.lines(), before);
}

#[test]
fn history_twice_leads_from_a_line_to_its_function_and_to_its_file() {
    let mut session = open_a_line(with_functions(12), 24);
    let diff = session.lines();
    session.press(History);
    let function = session.lines();
    let header = "  dotfiles › FUNCTION  toggle   line 35   .config/rex/float.lua";
    assert_eq!(function[0], header);
    session.press(History);
    let mut by_right = open_found(with_functions(12), 80, 24);
    assert_screen(session.lines(), by_right.lines());
    session.press(Back);
    assert_screen(session.lines(), function);
    session.press(Back);
    assert_screen(session.lines(), diff);
}

#[test]
fn a_page_that_history_has_opened_shows_what_a_refresh_brings() {
    let mut session = open_a_line(with_functions(12), 24);
    session.press_all([History, Down]);
    let selected = session.selected();
    let detail = session.world.function.as_mut().unwrap();
    detail.function = function("switch", 41, 66);
    let new = FunctionCommit {
        commit: commit("abcdef0", MINUTE, "refactor(rex): call it a switch"),
        nth: 0,
        own_lines: None,
    };
    detail.commits.insert(0, new);
    session.refresh();
    let lines = session.lines();
    let header = "  dotfiles › FUNCTION  switch   line 41   .config/rex/float.lua";
    assert_eq!(lines[0], header);
    assert!(lines[3].contains("call it a switch"));
    assert_eq!(session.selected(), selected);
}

/// Beside `100%` a message has the least room, and each fits whole into 80 columns.
#[test]
fn what_git_finds_out_about_a_history_is_said_in_the_footer() {
    let without = || Some("toggle".to_owned());
    for (destination, opens, text) in [
        (
            to_the_file(Some("toggle")),
            true,
            "This function is not in the last commit: toggle",
        ),
        (
            Destination::Here { without: without() },
            false,
            "This function is not in the last commit: toggle",
        ),
        (
            Destination::Here { without: None },
            false,
            "No function on this line, and you came from the history of its file",
        ),
        (
            Destination::Nowhere,
            false,
            "No history here: HEAD never had this file",
        ),
    ] {
        let mut session = open_a_line(leading_to(destination), 10);
        session.press(Last);
        let before = session.lines();
        assert!(before[9].ends_with("100%"));
        session.press(History);
        let lines = session.lines();
        assert_eq!(message_in(&lines[9]), text);
        assert!(lines[9].ends_with('%'));
        assert_eq!(session.style_at(text).fg, Some(Color::Indexed(8)));
        if opens {
            assert_eq!(lines[2], "  CHANGES 1");
            session.press(Back);
        }
        assert_eq!(session.lines()[..9], before[..9]);
        session.elapsed = Duration::from_millis(1800);
        assert_screen(session.lines(), before);
    }
}

/// git looks into commits and does not know the new name. The page is the one that a search opens, also after a
/// refresh.
#[test]
fn history_of_a_file_that_is_renamed_without_a_commit_opens_under_its_new_name() {
    let seen = functions().swap_remove(1);
    let [path, committed_as] = [FLOAT, "old.lua"].map(RepoPath::new);
    let of_the_function = Query::Function {
        path,
        committed_as,
        seen: seen.clone(),
    };
    let of_the_file = page_of(FLOAT, "old.lua").to_vec();
    for (destination, header, expected) in [
        (
            Destination::Function {
                file: file_name("old.lua"),
                seen,
                detail: function_detail(),
            },
            "  dotfiles › FUNCTION  toggle   line 35   .config/rex/float.lua",
            vec![of_the_function],
        ),
        (
            Destination::File {
                file: file_name("old.lua"),
                commits: numbered(12),
                without: None,
            },
            "  dotfiles › .config/rex/float.lua",
            of_the_file.clone(),
        ),
        // It has both names already, and what had its new one before is another file.
        (
            Destination::File {
                file: FileName {
                    path: RepoPath::new(FLOAT),
                    committed_as: RepoPath::new("old.lua"),
                },
                commits: numbered(12),
                without: None,
            },
            "  dotfiles › .config/rex/float.lua",
            of_the_file,
        ),
    ] {
        let mut world = leading_to(destination);
        world.overview.changes[3].old_path = Some(RepoPath::new("old.lua"));
        world.overview.changes.push(ChangedFile {
            old_path: Some(RepoPath::new(FLOAT)),
            ..file("window.lua", ChangeKind::Renamed, 0, 0)
        });
        let mut session = Session::open(world, 80, 24);
        session.press_all([NextGroup, Open, Open, History]);
        assert_eq!(session.lines()[0], header);
        session.hold = true;
        session.refresh();
        let asked = session.held.iter().map(|(_, query)| query.clone());
        let asked: Vec<_> = asked.filter(|query| *query != Query::Overview).collect();
        assert_eq!(asked, expected);
    }
}

#[test]
fn history_with_japanese_names_keeps_the_header_and_the_right_column() {
    let path = "縁側/広縁の使い方.lua";
    let function = function("縁側を開く", 8, 31);
    let mut detail = function_detail();
    detail.function = function.clone();
    detail.commits[0].commit.subject = "広縁を開け閉めする".into();
    let to_the_function = Destination::Function {
        file: file_name(path),
        seen: SeenFunction {
            version: sha("f10a7"),
            function,
        },
        detail,
    };
    let mut commits = numbered(2);
    commits[0].commit.subject = "ﾌﾟﾛｸﾞﾗﾑを縁側へ".into();
    let to_the_file = Destination::File {
        file: file_name(path),
        commits,
        without: Some("縁側を閉じる".into()),
    };
    for (destination, top, footer) in [
        (
            to_the_function,
            "
  dotfiles › FUNCTION  縁側を開く   line 8   縁側/広縁の使い方.lua
───
  COMMITS 3
▎   ● 広縁を開け閉めする ‖ 5183bda    2h
    ● refactor(rex): move the float toggle ‖ 7f9ccd2    3h",
            "  ↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
        ),
        (
            to_the_file,
            "
  dotfiles › 縁側/広縁の使い方.lua
───
  COMMITS 2
▎   ● ﾌﾟﾛｸﾞﾗﾑを縁側へ ‖ 0000002    2d
    ● feat(rex): float, part 1 ‖ 0000001    3d",
            "  This function is not in the last commit: 縁側を閉じる",
        ),
    ] {
        let mut session = open_a_line(leading_to(destination), 24);
        session.press(History);
        let mut lines = session.lines();
        assert_eq!(lines.pop().unwrap(), footer);
        assert_screen(lines[..5].to_vec(), screen(80, top));
    }
}

/// The list of changes knows what the last commit calls the file, so git has nothing to look for. The page
/// of the worktree hiroen was opened in has the same rows.
#[test]
fn history_opens_the_page_of_a_file_that_is_changed_here_at_once() {
    let renamed = ChangedFile {
        old_path: Some(RepoPath::new("old.lua")),
        ..file("new.lua", ChangeKind::Renamed, 1, 0)
    };
    let changes = vec![
        file("docs/rex.md", ChangeKind::Modified, 7, 1),
        file("gone.lua", ChangeKind::Deleted, 0, 9),
        renamed,
        file("git.lua", ChangeKind::Untracked, 21, 0),
    ];
    let names = [
        ("docs/rex.md", "docs/rex.md"),
        ("gone.lua", "gone.lua"),
        ("new.lua", "old.lua"),
        ("git.lua", "git.lua"),
    ];
    for way in [&[][..], &[NextGroup, NextGroup, NextGroup, Open]] {
        for (downs, (path, committed_as)) in names.into_iter().enumerate() {
            let world = with_changes(World::new(), changes.clone());
            let mut session = Session::open(world, 80, 24);
            session.press_all(way.iter().copied());
            session.press_all(vec![Down; downs]);
            let before = session.lines();
            let asked = asked_by_history(&mut session);
            assert_eq!(asked, page_of(path, committed_as));
            session.answer_held();
            assert_eq!(session.lines()[0], format!("  dotfiles › {path}"));
            session.press(Back);
            assert_screen(session.lines(), before);
        }
    }
}

const LOOKING: &str = "Looking for the history…";

/// A line of a diff whose history git is looking for.
fn look_for_a_line(world: World) -> Session {
    let mut session = open_a_line(world, 24);
    looked_for(&mut session);
    session
}

/// Most answers come sooner, and a note that only flashes would be noise.
#[test]
fn the_footer_says_after_200_ms_that_hiroen_is_looking_for_a_history() {
    let mut session = look_for_a_line(World::new());
    let before = session.lines();
    assert!(before[23].starts_with("  ↑↓ select"));
    let shows_at = session.start + Duration::from_millis(200);
    assert_eq!(session.app.deadline(session.now()), Some(shows_at));
    session.elapsed = Duration::from_millis(199);
    assert_screen(session.lines(), before.clone());

    session.elapsed = Duration::from_millis(200);
    let lines = session.lines();
    assert_eq!(lines[23], format!("  {LOOKING}"));
    assert_eq!(lines[..23], before[..23]);
    assert_eq!(session.style_at(LOOKING).fg, Some(Color::Indexed(8)));
    assert_eq!(session.app.deadline(session.now()), None);

    session.press(Copy);
    let copied = "  Copied .config/rex/float.lua:41";
    assert_eq!(session.lines()[23], copied);
    session.elapsed += Duration::from_millis(1800);
    assert_eq!(session.lines()[23], format!("  {LOOKING}"));

    session.answer_held();
    let lines = session.lines();
    assert!(lines[0].starts_with("  dotfiles › FUNCTION  toggle"));
    assert!(lines[23].starts_with("  ↑↓ select"), "{}", lines[23]);
}

/// The page above is that of the same row or of the next one.
#[test]
fn a_history_does_not_open_over_another_page() {
    for to_the_page in [&[Open][..], &[Down, Open]] {
        let mut session = Session::open(World::new(), 100, 34);
        session.press_all([NextGroup, Open]);
        looked_for(&mut session);
        session.hold = false;
        session.press_all(to_the_page.iter().copied());
        session.elapsed = Duration::from_millis(200);
        let diff = session.lines();
        assert!(diff[2].starts_with("    @@ 9"));
        assert!(diff[33].starts_with("  ↑↓ select"), "{}", diff[33]);
        session.answer_held();
        assert_screen(session.lines(), diff);
        session.press_all([Back, First]);
        let lines = session.lines();
        assert!(lines[0].contains("COMMIT  c710ad5"), "{}", lines[0]);
        assert!(lines[33].starts_with("  ↑↓ select"), "{}", lines[33]);
    }
}

#[test]
fn a_history_opens_when_the_person_is_back_on_its_row_from_another_page() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([NextGroup, Open]);
    let commit = session.lines();
    looked_for(&mut session);
    session.hold = false;
    session.press_all([Open, Back]);
    session.elapsed = Duration::from_millis(200);
    assert_eq!(session.lines()[33], format!("  {LOOKING}"));
    session.answer_held();
    assert!(session.lines()[0].contains("FUNCTION  toggle"));
    session.press(Back);
    assert_screen(session.lines(), commit);
}

/// The selected row is one of those that the search leaves, and not the one from before.
#[test]
fn a_history_opens_over_a_search_and_left_leads_back_to_it() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([NextGroup, Open]);
    search(&mut session, "rex.md");
    let before = session.lines();
    let origin = looked_for(&mut session);
    assert_eq!(origin.target.path, RepoPath::new("docs/rex.md"));
    session.answer_held();
    assert!(session.lines()[0].contains("FUNCTION  toggle"));
    session.press(Back);
    assert_screen(session.lines(), before);
    assert!(session.app.is_typing());

    session.press_all([Leave, First]);
    search(&mut session, "rex");
    looked_for(&mut session);
    session.press(Down);
    let moved = session.lines();
    session.answer_held();
    assert_screen(session.lines(), moved);
}

/// The second one on the same row asks nothing. On another row it is a new question, and the answer to the
/// first does not count any more.
#[test]
fn history_twice_asks_once_on_one_row_and_again_on_another() {
    let mut session = look_for_a_line(World::new());
    let before = session.lines();
    let (first, _) = session.held[0];
    session.press(History);
    session.press_all([Up, Down, History]);
    assert_eq!(session.held.len(), 1);

    session.elapsed = Duration::from_millis(150);
    session.press_all([Down, History]);
    assert_eq!(session.held.len(), 2);
    let (second, _) = session.held[1];
    assert!(!session.app.wants(first) && session.app.wants(second));
    let shows_at = session.start + Duration::from_millis(350);
    assert_eq!(session.app.deadline(session.now()), Some(shows_at));
    let question = session.held.pop();
    session.answer_held();
    assert_eq!(session.lines()[0], before[0]);

    session.held.extend(question);
    session.answer_held();
    assert!(session.lines()[0].contains("FUNCTION  toggle"));
    session.press(Back);
    assert_eq!(session.selected(), "42 + // of file");
}

fn asks_for_a_history(query: &Query) -> bool {
    matches!(query, Query::HistoryOf(_))
}

/// Whichever answer comes first, each does what it does without the other.
#[test]
fn a_refresh_beside_a_question_about_a_history_changes_neither() {
    for history_comes_first in [true, false] {
        let mut session = look_for_a_line(World::new());
        session.press(Refresh);
        assert_eq!(session.held.len(), 3, "the diff and the overview too");
        let header = |session: &mut Session| session.lines().swap_remove(0);
        session.answer_only(|query| asks_for_a_history(query) == history_comes_first);
        let has_opened = header(&mut session).contains("FUNCTION  toggle");
        assert_eq!(has_opened, history_comes_first);
        assert_eq!(session.app.is_refreshing(), history_comes_first);
        if !history_comes_first {
            assert_eq!(session.lines()[23], "  Refreshed");
        }

        session.answer_held();
        assert!(header(&mut session).contains("FUNCTION  toggle"));
        assert!(!session.app.is_refreshing());
        session.press(Back);
        assert_eq!(session.selected(), "41 + // end");
    }
}

/// The file is as in the last commit again. Another row is selected then, which nobody has asked about.
#[test]
fn a_refresh_that_takes_the_row_away_takes_the_question_with_it() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open]);
    looked_for(&mut session);
    session.world.elsewhere = vec![];
    session.refresh();
    session.answer_only(|query| !asks_for_a_history(query));
    session.elapsed = Duration::from_millis(200);
    let lines = session.lines();
    assert_eq!(lines[2], "  CHANGES 0");
    assert!(lines[33].starts_with("  ↑↓ select"), "{}", lines[33]);
    session.answer_held();
    assert_screen(session.lines(), lines);
}

/// With the patch its first line is selected, and nobody has moved. `H` on that line is another question.
#[test]
fn a_diff_that_gets_its_lines_meanwhile_keeps_the_question_about_its_file() {
    let cases: [(&[Action], bool, usize); 3] =
        [(&[], true, 1), (&[Down], false, 1), (&[History], true, 2)];
    for (meanwhile, opens, questions) in cases {
        let mut session = Session::open(World::new(), 100, 34);
        session.press_all([NextGroup, Open]);
        session.hold = true;
        session.press_all([Open, History]);
        session.answer_only(|query| !asks_for_a_history(query));
        assert!(session.lines()[2].starts_with("    @@ 9"));
        session.press_all(meanwhile.iter().copied());
        assert_eq!(session.held.len(), questions);
        session.answer_held();
        let has_opened = session.lines()[0].contains("FUNCTION  toggle");
        assert_eq!(has_opened, opens, "{meanwhile:?}");
    }
}

/// It can be about another row, such as that there is no history.
#[test]
fn history_takes_away_what_was_said_before() {
    let mut session = Session::open(World::new(), 100, 34);
    session.press_all([Last, Open, NextGroup]);
    assert_eq!(said_by_history(&mut session), NO_FILE);
    session.press(First);
    assert_eq!(session.lines()[33], format!("  {NO_FILE}"));
    looked_for(&mut session);
    assert!(session.lines()[33].starts_with("  ↑↓ select"));
    session.answer_held();
    assert!(session.lines()[33].starts_with("  ↑↓ select"));
}

const REASON: &str = "  git status: fatal: bad index fatal: ␛[31mgiving up";

/// As for functions that cannot be read. It is no matter of the row, so another one does not hide it.
#[test]
fn a_history_that_git_cannot_find_out_is_explained_in_the_footer_until_a_refresh_works() {
    for meanwhile in [&[][..], &[Down], &[Help]] {
        let mut session = look_for_a_line(World::new());
        session.world.destination = Err(failure());
        session.press_all(meanwhile.iter().copied());
        let before = session.lines();
        session.answer_held();
        let lines = session.lines();
        assert!(lines[23].starts_with(REASON), "{}", lines[23]);
        assert_eq!(lines[..23], before[..23]);
        session.elapsed = Duration::from_secs(60);
        assert_eq!(session.lines()[23], lines[23]);
        session.hold = false;
        session.refresh();
        assert_screen(session.lines(), before);
    }
}

/// An error can stay for long, and then nobody would know that the key has done something.
#[test]
fn the_note_that_hiroen_is_looking_for_a_history_goes_before_an_error() {
    let mut session = open_a_line(World::new(), 24);
    session.world.failure = Some(failure());
    session.refresh();
    assert_eq!(session.lines()[23], REASON);
    session.world.failure = None;
    looked_for(&mut session);
    session.elapsed = Duration::from_millis(199);
    assert_eq!(session.lines()[23], REASON);
    session.elapsed = Duration::from_millis(200);
    assert_eq!(session.lines()[23], format!("  {LOOKING}"));
    session.answer_held();
    let lines = session.lines();
    assert!(lines[0].contains("FUNCTION  toggle"));
    assert_eq!(lines[23], REASON);
}

/// The refresh has started before and does not ask for it, so its end says nothing about it.
#[test]
fn a_refresh_that_ends_does_not_take_away_why_a_history_was_not_found() {
    let mut session = look_for_a_line(World::new());
    session.world.destination = Err(failure());
    session.refresh();
    session.answer_only(asks_for_a_history);
    assert!(session.app.is_refreshing());
    assert_eq!(session.lines()[23], REASON);
    session.answer_held();
    assert!(!session.app.is_refreshing());
    assert_eq!(session.lines()[23], REASON);
    session.hold = false;
    session.refresh();
    assert!(session.lines()[23].starts_with("  ↑↓ select"));
}

/// Left leads back to the row where `H` was pressed, so nothing opens from another one, and not later either.
/// The footer says as long as something would open that hiroen is looking for it.
#[test]
fn a_history_opens_only_where_the_person_has_asked_for_it() {
    let cases: [(&[Action], bool, &[Action]); 9] = [
        (&[], true, &[]),
        (&[Down], false, &[Up]),
        (&[Down, Up], true, &[]),
        (&[Help], false, &[Help]),
        (&[Help, Down, Help], true, &[]),
        (&[Back], false, &[Open]),
        (&[NextGroup, Down, Down], false, &[Up]),
        // From the last line of the diff.
        (&[PageDown, PageUp, NextGroup, Down], true, &[]),
        (&[First], false, &[NextGroup, Down]),
    ];
    for (meanwhile, opens, to_the_line) in cases {
        let mut session = look_for_a_line(World::new());
        let (load, _) = session.held[0];
        session.press_all(meanwhile.iter().copied());
        let wakes = session.app.deadline(session.now()).is_some();
        assert_eq!(wakes, opens, "{meanwhile:?}");
        session.elapsed = Duration::from_millis(200);
        let before = session.lines();
        let is_looking = before[23] == format!("  {LOOKING}");
        assert_eq!(is_looking, opens, "{meanwhile:?}");
        assert_eq!(session.app.wants(load), !meanwhile.contains(&Back));

        session.answer_held();
        assert!(!session.app.wants(load));
        let after = session.lines();
        let has_opened = after[0].starts_with("  dotfiles › FUNCTION  toggle");
        assert_eq!(has_opened, opens, "{meanwhile:?}");
        if !opens {
            assert_screen(after, before);
            session.hold = false;
            session.press_all(to_the_line.iter().copied());
            let lines = session.lines();
            assert!(lines[0].starts_with("  dotfiles › .config/rex/float.lua"));
            assert!(lines[23].starts_with("  ↑↓ select"), "{}", lines[23]);
        }
    }
}
