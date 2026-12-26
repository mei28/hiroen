//! Syntax highlighting of a patch.

use std::{ffi::OsStr, mem, ops::Range, path::Path, sync::LazyLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use crate::{
    model::{LineKind, Patch, RepoPath, Syntax, SyntaxSpans},
    patch::MAX_STYLED_CHARS,
};

/// About one screen, so that the visible part gets its colors first.
const FIRST_BATCH: usize = 60;
/// The work can only stop between two batches. 200 lines of TypeScript, the slowest language
/// here, take about 0.1 s.
const LATER_BATCHES: usize = 200;

/// File names and extensions that the syntax set does not know, with one it does.
const ALIASES: [(&str, &str); 6] = [
    ("cjs", "js"),
    ("flake.lock", "json"),
    ("jsonc", "json"),
    ("jsx", "tsx"),
    ("mjs", "js"),
    ("plist", "xml"),
];

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// What the scopes of the syntax definitions mean. The first entry that a scope starts with
/// counts. None makes the text plain although it lies inside something colored.
const MEANINGS: [(&str, Option<Syntax>); 34] = [
    ("comment", Some(Syntax::Comment)),
    // Code inside a string.
    ("meta.interpolation", None),
    ("meta.template.expression", None),
    ("meta.group.expansion", None),
    ("markup.italic", None),
    ("source", None),
    ("string.unquoted.key", None),
    ("string", Some(Syntax::String)),
    ("markup.raw", Some(Syntax::String)),
    ("markup.underline.link", Some(Syntax::String)),
    ("constant", Some(Syntax::Constant)),
    ("support.constant", Some(Syntax::Constant)),
    // Operators that are words.
    ("keyword.operator.logical.python", Some(Syntax::Keyword)),
    ("keyword.operator.logical.lua", Some(Syntax::Keyword)),
    ("keyword.operator.expression", Some(Syntax::Keyword)),
    ("keyword.operator.new", Some(Syntax::Keyword)),
    ("keyword.operator.word", Some(Syntax::Keyword)),
    ("keyword.operator", None),
    ("keyword", Some(Syntax::Keyword)),
    ("storage", Some(Syntax::Keyword)),
    ("variable.language", Some(Syntax::Keyword)),
    ("markup.heading", Some(Syntax::Keyword)),
    ("entity.name.section", Some(Syntax::Keyword)),
    ("entity.name.function", Some(Syntax::Function)),
    ("entity.type.function", Some(Syntax::Function)),
    ("support.function", Some(Syntax::Function)),
    ("support.macro", Some(Syntax::Function)),
    ("variable.function", Some(Syntax::Function)),
    ("variable.annotation", Some(Syntax::Function)),
    // Also the keys of YAML, TOML and Nix.
    ("entity.name", Some(Syntax::Type)),
    ("entity.other.attribute-name", Some(Syntax::Type)),
    ("entity.other.inherited-class", Some(Syntax::Type)),
    ("support.type", Some(Syntax::Type)),
    ("support.class", Some(Syntax::Type)),
];

/// Highlights `patch` hunk by hunk, top to bottom. `emit` gets the index of the first line of
/// each batch, counted over all hunks, and stops the work by returning false. Emits nothing
/// when the file's language is unknown.
pub fn highlight(
    path: &RepoPath,
    patch: &Patch,
    emit: &mut dyn FnMut(usize, Vec<SyntaxSpans>) -> bool,
) {
    let Some(syntax) = syntax_of(path, patch) else {
        return;
    };
    let mut first = 0;
    let mut size = FIRST_BATCH;
    let mut batch = Vec::new();
    for hunk in &patch.hunks {
        let mut sides = Sides::new(syntax);
        for line in &hunk.lines {
            batch.push(sides.highlight(line.kind, &line.text));
            if batch.len() == size {
                if !emit(first, mem::take(&mut batch)) {
                    return;
                }
                first += size;
                size = LATER_BATCHES;
            }
        }
    }
    if !batch.is_empty() {
        emit(first, batch);
    }
}

fn syntax_of(path: &RepoPath, patch: &Patch) -> Option<&'static SyntaxReference> {
    let named = |name: Option<&OsStr>| {
        let name = name?.to_str()?;
        let alias = ALIASES.iter().find(|(unknown, _)| *unknown == name);
        SYNTAXES.find_syntax_by_extension(alias.map_or(name, |(_, known)| known))
    };
    let path = Path::new(path.as_os_str());
    named(path.file_name())
        .or_else(|| named(path.extension()))
        .or_else(|| {
            let start = patch.hunks.first().filter(|hunk| hunk.new_start == 1)?;
            SYNTAXES.find_syntax_by_first_line(&start.lines.first()?.text)
        })
}

/// The old and the new version of the file. A removed line can open a comment that the new
/// version does not have.
struct Sides {
    /// None while it is the same as the new side.
    old: Option<Parser>,
    new: Parser,
}

impl Sides {
    fn new(syntax: &SyntaxReference) -> Self {
        Self {
            old: None,
            new: Parser {
                state: ParseState::new(syntax),
                scopes: ScopeStack::new(),
            },
        }
    }

    fn highlight(&mut self, kind: LineKind, text: &str) -> SyntaxSpans {
        if text.chars().count() > MAX_STYLED_CHARS {
            return SyntaxSpans::new();
        }
        match kind {
            LineKind::Context => {
                let spans = self.new.parse(text);
                if let Some(old) = &mut self.old {
                    old.parse(text);
                    if *old == self.new {
                        self.old = None;
                    }
                }
                spans
            }
            LineKind::Removed => self.old().parse(text),
            LineKind::Added => {
                self.old();
                self.new.parse(text)
            }
        }
    }

    fn old(&mut self) -> &mut Parser {
        self.old.get_or_insert_with(|| self.new.clone())
    }
}

#[derive(Clone, PartialEq)]
struct Parser {
    state: ParseState,
    scopes: ScopeStack,
}

impl Parser {
    /// Text that the syntax definition cannot read stays plain.
    fn parse(&mut self, text: &str) -> SyntaxSpans {
        let mut spans = SyntaxSpans::new();
        // The definitions expect the newline, which the patch leaves out.
        let Ok(operations) = self.state.parse_line(&format!("{text}\n"), &SYNTAXES) else {
            return spans;
        };
        let mut start = 0;
        for (end, operation) in operations {
            self.add(&mut spans, start..end.min(text.len()));
            start = end;
            if self.scopes.apply(&operation).is_err() {
                return spans;
            }
        }
        self.add(&mut spans, start..text.len());
        spans
    }

    fn add(&self, spans: &mut SyntaxSpans, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let Some(syntax) = meaning(&self.scopes) else {
            return;
        };
        match spans.last_mut() {
            Some((last, same)) if *same == syntax && last.end == range.start => {
                last.end = range.end;
            }
            _ => spans.push((range, syntax)),
        }
    }
}

/// The meaning of the innermost scope that has one.
fn meaning(scopes: &ScopeStack) -> Option<Syntax> {
    static TABLE: LazyLock<Vec<(Scope, Option<Syntax>)>> = LazyLock::new(|| {
        MEANINGS
            .iter()
            .map(|(name, syntax)| (Scope::new(name).expect("a scope of few parts"), *syntax))
            .collect()
    });
    scopes.as_slice().iter().rev().find_map(|scope| {
        let known = TABLE.iter().find(|(prefix, _)| prefix.is_prefix_of(*scope));
        known.map(|(_, syntax)| *syntax)
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::Syntax::{self, Comment, Constant, Function, Keyword, String as Text, Type},
        patch,
    };

    type Word<'a> = (&'a str, Syntax);

    /// The batches as they come, without stopping.
    fn batches(path: &str, patch: &Patch) -> Vec<(usize, Vec<SyntaxSpans>)> {
        let mut batches = Vec::new();
        highlight(&RepoPath::new(path), patch, &mut |first, spans| {
            batches.push((first, spans));
            true
        });
        batches
    }

    /// The colored words of every line of `patch`.
    fn colors<'a>(path: &str, patch: &'a Patch) -> Vec<Vec<Word<'a>>> {
        let spans = batches(path, patch)
            .into_iter()
            .flat_map(|(_, spans)| spans);
        let lines = patch.hunks.iter().flat_map(|hunk| &hunk.lines);
        lines
            .zip(spans)
            .map(|(line, spans)| {
                spans
                    .into_iter()
                    .map(|(range, syntax)| (&line.text[range], syntax))
                    .collect()
            })
            .collect()
    }

    fn new_file(content: &str) -> Patch {
        patch::of_new_file(content.as_bytes(), "100644")
    }

    #[test]
    fn knows_the_languages_of_the_repositories_it_is_made_for() {
        let cases: &[(&str, &str, &[Word])] = &[
            (
                "src/main.rs",
                r#"pub fn area(x: f64) { g("a\n", 1); } // 面積"#,
                &[
                    ("pub", Keyword),
                    ("fn", Keyword),
                    ("area", Function),
                    ("f64", Keyword),
                    ("g", Function),
                    ("\"a", Text),
                    ("\\n", Constant),
                    ("\"", Text),
                    ("1", Constant),
                    ("// 面積", Comment),
                ],
            ),
            (
                "init.lua",
                r#"local function go() return f("x", nil) end -- c"#,
                &[
                    ("local", Keyword),
                    ("function", Keyword),
                    ("go", Function),
                    ("return", Keyword),
                    ("f", Function),
                    ("\"x\"", Text),
                    ("nil", Constant),
                    ("end", Keyword),
                    ("-- c", Comment),
                ],
            ),
            (
                "flake.nix",
                r#"let name = "a${pkgs.b}c"; in true # c"#,
                &[
                    ("let", Keyword),
                    ("name", Type),
                    ("\"a", Text),
                    ("c\"", Text),
                    ("in", Keyword),
                    ("true", Constant),
                    ("# c", Comment),
                ],
            ),
            (
                "a.py",
                "class A(B): return f(None) and 'x' # c",
                &[
                    ("class", Keyword),
                    ("A", Type),
                    ("B", Type),
                    ("return", Keyword),
                    ("f", Function),
                    ("None", Constant),
                    ("and", Keyword),
                    ("'x'", Text),
                    ("# c", Comment),
                ],
            ),
            (
                "a.ts",
                "const x: Foo = new Bar(`a${b}`, null) // c",
                &[
                    ("const", Keyword),
                    ("Foo", Type),
                    ("new", Keyword),
                    ("Bar", Function),
                    ("`a", Text),
                    ("`", Text),
                    ("null", Constant),
                    ("// c", Comment),
                ],
            ),
            (
                "Cargo.lock",
                r#"key = "v" # c"#,
                &[("key", Type), ("\"v\"", Text), ("# c", Comment)],
            ),
            ("a.toml", "key = 1", &[("key", Type), ("1", Constant)]),
            (
                "a.yml",
                r#"key: "v" # c"#,
                &[("key", Type), ("\"v\"", Text), ("# c", Comment)],
            ),
            (
                "flake.lock",
                r#"{"key": 1}"#,
                &[("\"key\"", Text), ("1", Constant)],
            ),
            (
                "a.json",
                r#"{"key": null}"#,
                &[("\"key\"", Text), ("null", Constant)],
            ),
            ("README.md", "# 題 名", &[("# 題 名", Keyword)]),
            ("README.md", "a `code` b", &[("`code`", Text)]),
            (
                "a.sh",
                r#"if true; then f "$HOME x"; fi # c"#,
                &[
                    ("if", Keyword),
                    ("true", Function),
                    ("then", Keyword),
                    ("f", Function),
                    ("\"", Text),
                    (" x\"", Text),
                    ("fi", Keyword),
                    ("# c", Comment),
                ],
            ),
            (
                "a.swift",
                r#"func go(a: Int) { return "x" } // c"#,
                &[
                    ("func", Keyword),
                    ("go", Function),
                    ("Int", Type),
                    ("return", Keyword),
                    ("\"x\"", Text),
                    ("// c", Comment),
                ],
            ),
        ];

        for (path, line, expected) in cases {
            assert_eq!(colors(path, &new_file(line)), [expected.to_vec()], "{path}");
        }
    }

    fn hunks(diff: &str) -> Patch {
        patch::parse(diff.as_bytes())
    }

    #[test]
    fn remembers_what_an_earlier_line_opened() {
        let patch = new_file("/* open\n静か\nend */ fn f() {}\n");

        assert_eq!(
            colors("a.rs", &patch),
            [
                vec![("/* open", Comment)],
                vec![("静か", Comment)],
                vec![("end */", Comment), ("fn", Keyword), ("f", Function)],
            ]
        );
    }

    #[test]
    fn reads_the_removed_and_the_added_lines_as_two_versions_of_the_file() {
        let patch = hunks(
            "@@ -1,5 +1,4 @@\n\
             -/* only the old version opens a comment\n\
             \x20let a;\n\
             -let b;\n\
             +let c;\n\
             -*/\n\
             \x20let d;\n\
             -let e;\n\
             +let f;\n",
        );

        assert_eq!(
            colors("a.rs", &patch),
            [
                vec![("/* only the old version opens a comment", Comment)],
                vec![("let", Keyword)],
                vec![("let b;", Comment)],
                vec![("let", Keyword)],
                vec![("*/", Comment)],
                vec![("let", Keyword)],
                vec![("let", Keyword)],
                vec![("let", Keyword)],
            ]
        );
    }

    #[test]
    fn starts_every_hunk_afresh() {
        let patch = hunks(
            "@@ -1 +1 @@\n\
             +/* not closed in this hunk\n\
             -x\n\
             @@ -90 +90 @@\n\
             -let a;\n\
             +let b;\n",
        );

        let colors = colors("a.rs", &patch);
        assert_eq!(colors[2..], [[("let", Keyword)], [("let", Keyword)]]);
    }

    #[test]
    fn leaves_a_very_long_line_plain_and_reads_on_as_if_it_were_not_there() {
        let longest = format!("/*{}*/", "長".repeat(1996));
        let too_long = format!("/*{}", "長".repeat(1999));
        let patch = new_file(&format!("{longest}\n{too_long}\nlet a;\n"));

        assert_eq!(
            colors("a.rs", &patch),
            [
                vec![(longest.as_str(), Comment)],
                vec![],
                vec![("let", Keyword)]
            ]
        );
    }

    #[test]
    fn sends_the_first_screen_before_the_rest() {
        let added = "+let a;\n".repeat(200);
        let patch = hunks(&format!(
            "@@ -0,0 +1,200 @@\n{added}@@ -9,0 +300,200 @@\n{added}"
        ));

        let batches = batches("a.rs", &patch);

        let sizes = batches.iter().map(|(first, spans)| (*first, spans.len()));
        assert_eq!(sizes.collect::<Vec<_>>(), [(0, 60), (60, 200), (260, 140)]);
        let all = batches.iter().flat_map(|(_, spans)| spans);
        assert!(all.clone().all(|spans| *spans == [(0..3, Keyword)]));
    }

    #[test]
    fn stops_when_nobody_wants_more() {
        let patch = new_file(&"let a;\n".repeat(2000));
        let mut calls = 0;

        highlight(&RepoPath::new("a.rs"), &patch, &mut |_, _| {
            calls += 1;
            calls < 2
        });

        assert_eq!(calls, 2);
    }

    #[test]
    fn sends_nothing_for_a_language_it_does_not_know() {
        for path in ["LICENSE", "a.unknown", "directory.rs/file"] {
            assert_eq!(batches(path, &new_file("let a = 1;")), [], "{path}");
        }
    }

    #[test]
    fn knows_a_script_by_its_first_line() {
        let script = new_file("#!/usr/bin/env bash\nif x; then\n");
        assert_eq!(colors("bin/tool", &script)[1][0], ("if", Keyword));

        let middle = hunks("@@ -7,0 +8 @@\n+#!/usr/bin/env bash\n");
        assert_eq!(batches("bin/tool", &middle), []);
    }
}
