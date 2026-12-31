//! Unified diff text to [`Patch`], with the changed words of paired lines marked.

use std::ops::{Range, RangeInclusive};

use similar::{Algorithm, DiffTag, capture_diff_slices};

use crate::model::{Hunk, LineKind, Patch, PatchLine};

const BINARY_NOTE: &str = "Binary file";

/// A longer line, in characters, is generated text. Comparing or highlighting it takes longer
/// than a key press may.
pub(crate) const MAX_STYLED_CHARS: usize = 2000;

/// Below this share of the longer line, two paired lines have too little in common for marks to
/// say anything.
const MIN_SHARED_PERCENT: usize = 30;

/// The header lines worth showing. The rest repeats the path or names objects.
const NOTED_PREFIXES: [&str; 8] = [
    "old mode ",
    "new mode ",
    "new file mode ",
    "deleted file mode ",
    "similarity index ",
    "rename from ",
    "rename to ",
    "* Unmerged path ",
];

/// Notes that only repeat what the lines show, unless there is nothing else to show.
const ORDINARY_MODES: [&str; 2] = ["new file mode 100644", "deleted file mode 100644"];

/// Parses the output of `git diff` for one file.
pub fn parse(diff: &[u8]) -> Patch {
    let mut patch = Patch::default();
    let mut open: Option<OpenHunk> = None;
    for line in diff.split_inclusive(|&byte| byte == b'\n') {
        if let Some(hunk) = &mut open {
            hunk.take(line);
            if hunk.is_complete() {
                patch.hunks.extend(open.take().map(|open| open.hunk));
            }
        } else {
            open = OpenHunk::from_header(line);
            if open.is_none() {
                patch.notes.extend(note(&text_of(line)));
            }
        }
    }
    patch.hunks.extend(open.map(|open| open.hunk));
    for hunk in &mut patch.hunks {
        mark_changed_words(&mut hunk.lines);
    }
    drop_ordinary_mode(&mut patch);
    patch
}

fn drop_ordinary_mode(patch: &mut Patch) {
    if !patch.hunks.is_empty() || patch.notes.len() > 1 {
        patch
            .notes
            .retain(|note| !ORDINARY_MODES.contains(&note.as_str()));
    }
}

/// What a patch says about `lines` of its new side. A hunk that changes none of them goes.
///
/// A removed line goes with the new line that it stood before, as in `git log -L` since 2.54. Only
/// what was removed right above the first line, with nothing in its place, was a neighbour.
pub(crate) fn cut(patch: Patch, lines: &RangeInclusive<u32>) -> Patch {
    let hunks = patch.hunks.into_iter();
    Patch {
        hunks: hunks.filter_map(|hunk| cut_hunk(hunk, lines)).collect(),
        ..patch
    }
}

fn cut_hunk(hunk: Hunk, range: &RangeInclusive<u32>) -> Option<Hunk> {
    let is_change = |line: &PatchLine| line.kind != LineKind::Context;
    let blocks = hunk.lines.chunk_by(|a, b| is_change(a) == is_change(b));
    let lines: Vec<PatchLine> = blocks
        .flat_map(|block| {
            let is_gone = block.iter().all(|line| line.kind == LineKind::Removed);
            let is_neighbour = is_gone && block[0].new == *range.start();
            let own = move |line: &&PatchLine| range.contains(&line.new) && !is_neighbour;
            block.iter().filter(own)
        })
        .cloned()
        .collect();
    lines.iter().any(is_change).then(|| Hunk {
        new_start: lines[0].new,
        lines,
        ..hunk
    })
}

/// An untracked file as a patch that adds every line. `mode` is the one git would give it, such
/// as `100644`.
pub fn of_new_file(content: &[u8], mode: &str) -> Patch {
    let mut patch = Patch {
        notes: vec![format!("new file mode {mode}")],
        ..Patch::default()
    };
    if is_binary(content) {
        patch.notes.push(BINARY_NOTE.to_owned());
    } else if !content.is_empty() {
        let lines = content.split_inclusive(|&byte| byte == b'\n');
        patch.hunks.push(Hunk {
            new_start: 1,
            context: String::new(),
            lines: (1..)
                .zip(lines)
                .map(|(number, line)| PatchLine {
                    kind: LineKind::Added,
                    old: 0,
                    new: number,
                    text: text_of(line),
                    emphasis: Vec::new(),
                })
                .collect(),
        });
    }
    drop_ordinary_mode(&mut patch);
    patch
}

/// By git's own rule.
pub(crate) fn is_binary(content: &[u8]) -> bool {
    content.iter().take(8000).any(|&byte| byte == 0)
}

fn note(header: &str) -> Option<String> {
    if header.starts_with("Binary files ") {
        return Some(BINARY_NOTE.to_owned());
    }
    NOTED_PREFIXES
        .iter()
        .any(|prefix| header.starts_with(prefix))
        .then(|| header.to_owned())
}

/// A hunk whose lines are still arriving. Its header says how many lines each side has, which
/// is the only way to tell a removed `-- comment` from the header of the next file.
struct OpenHunk {
    hunk: Hunk,
    old: Side,
    new: Side,
}

struct Side {
    next: u32,
    remaining: u32,
}

impl OpenHunk {
    fn from_header(line: &[u8]) -> Option<Self> {
        let text = text_of(line);
        let (ranges, context) = text.strip_prefix("@@ -")?.split_once(" @@")?;
        let (old, new) = ranges.split_once(" +")?;
        let new = Side::parse(new)?;
        Some(Self {
            hunk: Hunk {
                new_start: new.next,
                context: context.trim_start().to_owned(),
                lines: Vec::new(),
            },
            old: Side::parse(old)?,
            new,
        })
    }

    fn take(&mut self, line: &[u8]) {
        let (kind, content) = match line {
            [b'-', content @ ..] => (LineKind::Removed, content),
            [b'+', content @ ..] => (LineKind::Added, content),
            [b' ', content @ ..] => (LineKind::Context, content),
            // "\ No newline at end of file"
            _ => return,
        };
        self.hunk.lines.push(PatchLine {
            kind,
            old: self.old.next,
            new: self.new.next,
            text: text_of(content),
            emphasis: Vec::new(),
        });
        if kind != LineKind::Added {
            self.old.advance();
        }
        if kind != LineKind::Removed {
            self.new.advance();
        }
    }

    fn is_complete(&self) -> bool {
        self.old.remaining == 0 && self.new.remaining == 0
    }
}

impl Side {
    /// `12,5`, or `12` for a single line.
    fn parse(range: &str) -> Option<Self> {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some(Self {
            next: start.parse().ok()?,
            remaining: count.parse().ok()?,
        })
    }

    fn advance(&mut self) {
        self.next += 1;
        self.remaining = self.remaining.saturating_sub(1);
    }
}

/// Pairs the first removed line of a block with its first added line, the second with the
/// second, and so on.
fn mark_changed_words(lines: &mut [PatchLine]) {
    for block in lines.chunk_by_mut(|a, b| a.kind == b.kind || is_replacement(a, b)) {
        let split = block.partition_point(|line| line.kind == LineKind::Removed);
        let (removed, added) = block.split_at_mut(split);
        for (old, new) in removed.iter_mut().zip(added) {
            (old.emphasis, new.emphasis) = differing_words(&old.text, &new.text);
        }
    }
}

fn is_replacement(line: &PatchLine, next: &PatchLine) -> bool {
    line.kind == LineKind::Removed && next.kind == LineKind::Added
}

type Ranges = Vec<Range<usize>>;

fn differing_words(old: &str, new: &str) -> (Ranges, Ranges) {
    let longer = old.chars().count().max(new.chars().count());
    if longer > MAX_STYLED_CHARS {
        return Default::default();
    }
    let (old_words, new_words) = (words(old), words(new));
    let mut marks = (Ranges::new(), Ranges::new());
    let mut position = (0, 0);
    let mut shared = 0;
    for op in capture_diff_slices(Algorithm::Myers, &old_words, &new_words) {
        let (tag, in_old, in_new) = op.as_tag_tuple();
        let end = (
            position.0 + byte_count(&old_words[in_old.clone()]),
            position.1 + byte_count(&new_words[in_new]),
        );
        if tag == DiffTag::Equal {
            shared += char_count(&old_words[in_old]);
        } else {
            mark(&mut marks.0, position.0..end.0);
            mark(&mut marks.1, position.1..end.1);
        }
        position = end;
    }
    if shared * 100 < longer * MIN_SHARED_PERCENT {
        return Default::default();
    }
    marks
}

fn byte_count(words: &[&str]) -> usize {
    words.iter().map(|word| word.len()).sum()
}

fn char_count(words: &[&str]) -> usize {
    words.iter().map(|word| word.chars().count()).sum()
}

fn mark(marks: &mut Ranges, range: Range<usize>) {
    match marks.last_mut() {
        _ if range.is_empty() => {}
        Some(previous) if previous.end == range.start => previous.end = range.end,
        _ => marks.push(range),
    }
}

/// A run of letters, digits and `_` is one word. Any other character is a word by itself, and
/// so is every CJK character, because CJK text has no spaces between its words.
fn words(line: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut rest = line;
    while let Some(first) = rest.chars().next() {
        let length = if joins_words(first) {
            rest.find(|c| !joins_words(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (word, tail) = rest.split_at(length);
        words.push(word);
        rest = tail;
    }
    words
}

fn joins_words(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !is_cjk(c)
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3005}'..='\u{3007}'       // 々〆〇
        | '\u{3040}'..='\u{30ff}'     // kana
        | '\u{3100}'..='\u{31ff}'     // bopomofo, kana extensions
        | '\u{3400}'..='\u{4dbf}'     // han
        | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}'     // hangul
        | '\u{f900}'..='\u{faff}'     // han, compatibility
        | '\u{ff66}'..='\u{ff9f}'     // halfwidth kana
        | '\u{20000}'..='\u{3ffff}') // han, supplementary
}

/// A line without its ending.
fn text_of(line: &[u8]) -> String {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    String::from_utf8_lossy(line).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LineKind::{self, Added, Context, Removed};

    /// Kind, old number, new number and text of every line.
    fn lines(patch: &Patch) -> Vec<(LineKind, u32, u32, &str)> {
        patch
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .map(|line| (line.kind, line.old, line.new, line.text.as_str()))
            .collect()
    }

    #[test]
    fn numbers_every_line_on_both_sides() {
        let patch = parse(
            b"diff --git a/f.rs b/f.rs\n\
              index 1111111..2222222 100644\n\
              --- a/f.rs\n\
              +++ b/f.rs\n\
              @@ -10,4 +20,5 @@ fn main() {\n\
              \x20before\n\
              -old one\n\
              -old two\n\
              +new one\n\
              +new two\n\
              +new three\n\
              \x20after\n\
              @@ -40 +51 @@\n\
              -x\n\
              +y\n",
        );

        assert_eq!(
            lines(&patch),
            [
                (Context, 10, 20, "before"),
                (Removed, 11, 21, "old one"),
                (Removed, 12, 21, "old two"),
                (Added, 13, 21, "new one"),
                (Added, 13, 22, "new two"),
                (Added, 13, 23, "new three"),
                (Context, 13, 24, "after"),
                (Removed, 40, 51, "x"),
                (Added, 41, 51, "y"),
            ]
        );
        let headers: Vec<_> = patch
            .hunks
            .iter()
            .map(|hunk| (hunk.new_start, hunk.context.as_str()))
            .collect();
        assert_eq!(headers, [(20, "fn main() {"), (51, "")]);
        assert_eq!(patch.notes, [""; 0]);
        assert!(!patch.truncated);
    }

    #[test]
    fn takes_lines_that_look_like_file_headers_as_content() {
        let patch = parse(
            b"diff --git a/q.sql b/q.sql\n\
              --- a/q.sql\n\
              +++ b/q.sql\n\
              @@ -1,2 +1,2 @@\n\
              --- old comment\n\
              +++ new comment\n\
              \x20select 1;\n",
        );

        assert_eq!(
            lines(&patch),
            [
                (Removed, 1, 1, "-- old comment"),
                (Added, 2, 1, "++ new comment"),
                (Context, 2, 2, "select 1;"),
            ]
        );
    }

    #[test]
    fn leaves_line_endings_out_of_the_text() {
        let patch = parse(
            b"@@ -1,2 +1,2 @@\n\
              \x20tab\there\r\n\
              -last\n\
              \\ No newline at end of file\n\
              +last\r\n",
        );

        assert_eq!(
            lines(&patch),
            [
                (Context, 1, 1, "tab\there"),
                (Removed, 2, 2, "last"),
                (Added, 3, 2, "last"),
            ]
        );
    }

    #[test]
    fn notes_what_git_says_beside_the_lines() {
        let moved = parse(
            "diff --git a/old.sh b/新しい.sh\n\
             old mode 100644\n\
             new mode 100755\n\
             similarity index 90%\n\
             rename from old.sh\n\
             rename to 新しい.sh\n\
             index 1111111..2222222\n\
             --- a/old.sh\n\
             +++ b/新しい.sh\n\
             @@ -1 +1 @@\n\
             -a\n\
             +b\n"
                .as_bytes(),
        );
        assert_eq!(
            moved.notes,
            [
                "old mode 100644",
                "new mode 100755",
                "similarity index 90%",
                "rename from old.sh",
                "rename to 新しい.sh",
            ]
        );
        assert_eq!(lines(&moved), [(Removed, 1, 1, "a"), (Added, 2, 1, "b")]);

        let binary = parse(
            b"diff --git a/x.png b/x.png\n\
              index 1111111..2222222 100644\n\
              Binary files a/x.png and b/x.png differ\n",
        );
        assert_eq!(binary.notes, ["Binary file"]);
        assert_eq!(binary.hunks, []);
    }

    #[test]
    fn notes_the_mode_of_a_new_or_deleted_file_when_the_lines_do_not_show_it() {
        let with_mode = |mode: &str, rest: &str| {
            parse(format!("diff --git a/f b/f\n{mode}\nindex 1111111..2222222\n{rest}").as_bytes())
                .notes
        };
        let hunk = "--- /dev/null\n+++ b/f\n@@ -0,0 +1 @@\n+x\n";

        assert_eq!(with_mode("new file mode 100644", hunk), [""; 0]);
        assert_eq!(with_mode("deleted file mode 100644", hunk), [""; 0]);
        assert_eq!(
            with_mode("new file mode 100644", ""),
            ["new file mode 100644"]
        );
        assert_eq!(
            with_mode("new file mode 100755", hunk),
            ["new file mode 100755"]
        );
    }

    #[test]
    fn reads_a_type_change_as_a_deletion_and_a_creation() {
        let patch = parse(
            b"diff --git a/f b/f\n\
              deleted file mode 100644\n\
              index 1111111..0000000\n\
              --- a/f\n\
              +++ /dev/null\n\
              @@ -1,2 +0,0 @@\n\
              -one\n\
              -two\n\
              diff --git a/f b/f\n\
              new file mode 120000\n\
              index 0000000..2222222\n\
              --- /dev/null\n\
              +++ b/f\n\
              @@ -0,0 +1 @@\n\
              +target\n\
              \\ No newline at end of file\n",
        );

        assert_eq!(patch.notes, ["new file mode 120000"]);
        assert_eq!(
            lines(&patch),
            [
                (Removed, 1, 0, "one"),
                (Removed, 2, 0, "two"),
                (Added, 0, 1, "target"),
            ]
        );
    }

    #[test]
    fn shows_bytes_that_are_not_utf8_as_replacement_characters() {
        let patch = parse(b"@@ -0,0 +1 @@\n+caf\xe9\n");

        assert_eq!(lines(&patch), [(Added, 0, 1, "caf\u{fffd}")]);
    }

    /// The marked parts of the lines of one hunk, in order.
    fn marked(removed: &[&str], added: &[&str]) -> Vec<Vec<String>> {
        let mut diff = format!("@@ -1,{} +1,{} @@\n", removed.len(), added.len());
        diff.extend(removed.iter().map(|line| format!("-{line}\n")));
        diff.extend(added.iter().map(|line| format!("+{line}\n")));
        parse(diff.as_bytes()).hunks[0]
            .lines
            .iter()
            .map(|line| {
                line.emphasis
                    .iter()
                    .map(|range| line.text[range.clone()].to_owned())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn marks_the_words_that_differ_between_paired_lines() {
        assert_eq!(
            marked(
                &["let old_name = f(1);", "return a;"],
                &["let new_name = f(1, 2);", "return b;", "}"],
            ),
            [
                vec!["old_name"],
                vec!["a"],
                vec!["new_name", ", 2"],
                vec!["b"],
                vec![],
            ]
        );
    }

    #[test]
    fn takes_every_cjk_character_as_a_word() {
        assert_eq!(
            marked(&["履歴の一覧を8件見る"], &["履歴の概要を10件見る"]),
            [vec!["一覧", "8"], vec!["概要", "10"]]
        );
    }

    #[test]
    fn marks_nothing_when_less_than_three_tenths_of_the_longer_line_is_shared() {
        assert_eq!(
            marked(&["ab cdefghi"], &["ab jklmnop"]),
            [vec!["cdefghi"], vec!["jklmnop"]],
            "3 of 10 characters are shared"
        );
        assert_eq!(
            marked(&["ab cdefghi"], &["ab jklmnopq"]),
            [vec![""; 0], vec![]],
            "3 of 11 characters are shared"
        );
        assert_eq!(marked(&["", "x"], &["a", ""]), vec![vec![""; 0]; 4]);
    }

    #[test]
    fn leaves_very_long_lines_unmarked() {
        let line = |length: usize, end: &str| "長 ".repeat(length / 2 - 1) + "+" + end;

        assert_eq!(
            marked(&[&line(2000, "a")], &[&line(2000, "b")]),
            [vec!["a"], vec!["b"]]
        );
        assert_eq!(
            marked(&[&line(2000, "a")], &[&line(2002, "b")]),
            [vec![""; 0], vec![]]
        );
    }

    #[test]
    fn marks_only_within_a_block_of_removed_and_added_lines() {
        let patch = parse(
            b"@@ -1,3 +1,3 @@\n\
              -a = 1\n\
              \x20kept\n\
              +a = 2\n\
              \x20tail\n",
        );

        assert!(
            patch.hunks[0]
                .lines
                .iter()
                .all(|line| line.emphasis.is_empty())
        );
    }

    #[test]
    fn shows_a_new_file_as_added_lines() {
        let patch = of_new_file("一\r\n\n\tthree".as_bytes(), "100644");

        assert_eq!(patch.hunks.len(), 1);
        assert_eq!(patch.hunks[0].new_start, 1);
        assert_eq!(
            lines(&patch),
            [
                (Added, 0, 1, "一"),
                (Added, 0, 2, ""),
                (Added, 0, 3, "\tthree"),
            ]
        );
        assert_eq!(patch.notes, [""; 0]);
    }

    /// Each hunk starts at line 10 of the new side. What is left of it has its lines as git writes them,
    /// after the number of the first one.
    fn cut_to(range: RangeInclusive<u32>, hunks: &[&[&str]]) -> Vec<(u32, String)> {
        let mut text = String::new();
        for lines in hunks {
            let count = |marker| {
                lines
                    .iter()
                    .filter(|line| !line.starts_with(marker))
                    .count()
            };
            let (old, new) = (count('+'), count('-'));
            text.push_str(&format!("@@ -10,{old} +10,{new} @@ fn above() {{\n"));
            text.extend(lines.iter().map(|line| format!("{line}\n")));
        }
        let written = |line: &PatchLine| match line.kind {
            Context => format!(" {}", line.text),
            Added => format!("+{}", line.text),
            Removed => format!("-{}", line.text),
        };
        cut(parse(text.as_bytes()), &range)
            .hunks
            .iter()
            .map(|hunk| {
                let lines: Vec<_> = hunk.lines.iter().map(written).collect();
                (hunk.new_start, lines.join("|"))
            })
            .collect()
    }

    #[test]
    fn keeps_only_what_a_patch_says_about_some_lines() {
        for (range, hunk, expected) in [
            // The lines around them go.
            (
                11..=13,
                &[" a", " b", "-c", "+C", " d", " e"][..],
                (11, " b|-c|+C| d"),
            ),
            // Added right above and right below.
            (
                12..=14,
                &["+a", "+", " b", "-c", "+C", " d", "+", "+e"],
                (12, " b|-c|+C| d"),
            ),
            // Removed right above and right below.
            (
                10..=12,
                &["-a", "-", " b", "-c", "+C", " d", "-", "-e"],
                (10, " b|-c|+C| d"),
            ),
            // Removed before the last line, and nothing in its place.
            (10..=11, &[" a", "-b", " c", " d"], (10, " a|-b| c")),
            // The first and the last line have changed themselves.
            (
                11..=13,
                &[" a", "-b", "+B", " c", "-d", "+D", " e"],
                (11, "-b|+B| c|-d|+D"),
            ),
            // For git the old first line became the comment.
            (11..=12, &["-b", "+// a", "+B", " c", " d"], (11, "+B| c")),
            (
                10..=11,
                &[" a", "-b", "+B", "+", "+new", " c"],
                (10, " a|-b|+B"),
            ),
            // All of it is new.
            (11..=12, &["+a", "+b", "+c", "+d"], (11, "+b|+c")),
        ] {
            let (first, lines) = expected;
            assert_eq!(
                cut_to(range, &[hunk]),
                [(first, lines.to_owned())],
                "{hunk:?}"
            );
        }
    }

    #[test]
    fn leaves_out_a_hunk_that_changes_nothing_in_the_lines() {
        for (range, hunk) in [
            (10..=11, &[" a", " b", "+c", " d"][..]),
            (12..=13, &[" a", "-b", " c", " d"]),
            (10..=11, &[" a", " b", "-c", " d"]),
            (20..=21, &["-a", "+A"]),
        ] {
            assert_eq!(cut_to(range, &[hunk]), [], "{hunk:?}");
        }
        assert_eq!(
            cut_to(10..=11, &[&["-a", "+A"], &[" a", " b", "+c"]]),
            [(10, "-a|+A".to_owned())]
        );
    }

    #[test]
    fn notes_the_mode_of_a_new_file_that_is_empty_or_not_ordinary() {
        let notes = |content: &[u8], mode| of_new_file(content, mode).notes;

        assert_eq!(notes(b"", "100644"), ["new file mode 100644"]);
        assert_eq!(notes(b"x", "120000"), ["new file mode 120000"]);
    }

    #[test]
    fn does_not_show_the_bytes_of_a_new_binary_file() {
        let patch = of_new_file(b"\x7fELF\0\0\n", "100644");

        assert_eq!(patch.hunks, []);
        assert_eq!(patch.notes, ["Binary file"]);
    }

    #[test]
    fn looks_for_a_nul_only_where_git_looks() {
        let mut content = vec![b'a'; 8000];
        content.push(0);
        assert_eq!(of_new_file(&content, "100644").hunks.len(), 1);

        content[7999] = 0;
        assert_eq!(of_new_file(&content, "100644").hunks, []);
    }
}
