//! The functions in the text of a file.
//!
//! A name comes from the syntax definitions, the end of a function from the indentation. Counting
//! braces instead would lose every function below a missing one.

use std::{
    iter,
    ops::{Range, RangeInclusive},
    sync::LazyLock,
};

use syntect::parsing::{ParseState, Scope, ScopeStack, ScopeStackOp, SyntaxReference};

use crate::{
    model::{Function, RepoPath},
    patch::{self, MAX_STYLED_CHARS},
    syntax::{self, SYNTAXES},
};

/// In a larger file no functions are looked for. This much takes about 4 s in TypeScript, the
/// slowest language, and 1 s in Rust. It is 10,000 lines or more.
const MAX_BYTES: usize = 512 * 1024;

type Scopes<const N: usize> = LazyLock<[Scope; N]>;

/// The second is the one of Swift.
static NAMES: Scopes<2> = Scopes::new(|| scopes(["entity.name.function", "entity.type.function"]));

/// Right around the name of a call. Only TypeScript names a call like a definition. Further out
/// they say nothing: a function can be defined in the arguments of a call.
static CALLS: Scopes<2> =
    Scopes::new(|| scopes(["meta.function-call.ts", "meta.function-call.tsx"]));

/// A name in here is not one of the file. The second is an example in Markdown.
static QUOTED: Scopes<2> = Scopes::new(|| scopes(["string", "markup.raw"]));

/// What can go on over several lines, with any indentation.
static TEXTS: Scopes<4> = Scopes::new(|| {
    scopes([
        "comment",
        "meta.literal.string",
        "meta.preprocessor",
        "string",
    ])
});

/// What can stand in a body with less indentation than the body.
static ASIDES: Scopes<3> =
    Scopes::new(|| scopes(["comment", "entity.name.label", "meta.preprocessor"]));

/// Go has no scope for its labels, which start like an expression.
static GO_VARIABLES: Scopes<1> = Scopes::new(|| scopes(["variable.other.go"]));

static KEYWORDS: Scopes<1> = Scopes::new(|| scopes(["keyword"]));

/// Rust writes the first at the indentation of its function, Ruby the others.
const INNER_KEYWORDS: [&str; 3] = ["where", "rescue", "ensure"];

fn scopes<const N: usize>(names: [&str; N]) -> [Scope; N] {
    names.map(|name| Scope::new(name).expect("a scope of few parts"))
}

fn is_one_of(scope: Scope, known: &[Scope]) -> bool {
    known.iter().any(|prefix| prefix.is_prefix_of(scope))
}

fn is_in(stack: &[Scope], known: &[Scope]) -> bool {
    stack.iter().any(|&scope| is_one_of(scope, known))
}

/// Whether a piece of text with these scopes is the name of a function that is defined there.
fn is_name(stack: &[Scope]) -> bool {
    let name = stack.iter().rposition(|&scope| is_one_of(scope, &*NAMES));
    name.is_some_and(|name| {
        let around = stack[..name].last();
        !around.is_some_and(|&scope| is_one_of(scope, &*CALLS)) && !is_in(stack, &*QUOTED)
    })
}

/// The functions of a file, in its order, without those inside another one.
pub fn find(path: &RepoPath, content: &[u8]) -> Vec<Function> {
    if content.len() > MAX_BYTES || patch::is_binary(content) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(content);
    let Some(syntax) = syntax::of(path, text.lines().next()) else {
        return Vec::new();
    };
    let mut reader = Reader::new(syntax);
    let lines: Vec<Line> = text.lines().map(|line| reader.read(line)).collect();
    let mut functions = Vec::new();
    let mut outside = 0;
    for (first, line) in lines.iter().enumerate() {
        let Some(name) = &line.name else {
            continue;
        };
        if first < outside {
            continue;
        }
        let last = last_line(&lines, first);
        outside = last + 1;
        functions.push(Function {
            name: name.clone(),
            lines: number(first)..=number(last),
        });
    }
    functions
}

fn number(index: usize) -> u32 {
    u32::try_from(index + 1).expect("fewer lines than u32::MAX")
}

struct Line<'a> {
    /// Without the spaces around it.
    text: &'a str,
    indent: usize,
    role: Role,
    /// Of the first function that is defined here.
    name: Option<String>,
}

/// What a line can be to a function that starts above it, at the same indentation.
enum Role {
    Blank,
    /// Starts inside a text that an earlier line opened, and goes with that line.
    Continued,
    /// Says nothing: the function can go on below it or not.
    Aside,
    /// Is a part of it, and not its last line.
    Inner,
    /// Closes it.
    End,
    Other,
}

/// The index of the last line of the function whose name is in the line `first`.
fn last_line(lines: &[Line], first: usize) -> usize {
    let Line { text, indent, .. } = lines[first];
    // A macro, a declaration without a body, or all of it in one line.
    let is_whole = matches!(lines[first].role, Role::Aside) || text.ends_with([';', '}']);
    let mut belongs = true;
    let mut last = first;
    for (index, line) in lines.iter().enumerate().skip(first + 1) {
        match line.role {
            Role::Blank => continue,
            Role::Continued => {}
            Role::Aside if is_whole => return last,
            Role::Aside => belongs = line.indent > indent,
            _ if line.indent > indent => belongs = true,
            Role::Inner if line.indent == indent => belongs = true,
            Role::End if line.indent == indent => return index,
            _ => return last,
        }
        if belongs {
            last = index;
        }
    }
    last
}

/// Reads the lines of a file one after the other.
struct Reader {
    state: ParseState,
    scopes: ScopeStack,
}

impl Reader {
    fn new(syntax: &SyntaxReference) -> Self {
        Self {
            state: ParseState::new(syntax),
            scopes: ScopeStack::new(),
        }
    }

    fn read<'a>(&mut self, text: &'a str) -> Line<'a> {
        let is_continued = is_in(self.scopes.as_slice(), &*TEXTS);
        let first = text.len() - text.trim_start().len();
        let mut role = Role::Blank;
        let mut name: Option<Range<usize>> = None;
        let mut start = 0;
        let rest = iter::once((text.len(), ScopeStackOp::Noop));
        for (end, operation) in self.parse(text).into_iter().chain(rest) {
            let end = end.min(text.len());
            let stack = self.scopes.as_slice();
            if (start..end).contains(&first) {
                role = if is_continued {
                    Role::Continued
                } else {
                    role_of(text.trim(), stack)
                };
            }
            if start < end && is_name(stack) {
                match &mut name {
                    None => name = Some(start..end),
                    Some(name) if name.end == start => name.end = end,
                    Some(_) => {}
                }
            }
            start = end;
            if self.scopes.apply(&operation).is_err() {
                break;
            }
        }
        Line {
            text: text.trim(),
            indent: indent(text),
            role,
            name: name.map(|name| text[name].trim().to_owned()),
        }
    }

    /// Nothing for a line that is very long, or that the definition cannot read. Such a line has
    /// no names, and its indentation still counts.
    fn parse(&mut self, text: &str) -> Vec<(usize, ScopeStackOp)> {
        if text.chars().count() > MAX_STYLED_CHARS {
            return Vec::new();
        }
        // The definitions expect the newline.
        let operations = self.state.parse_line(&format!("{text}\n"), &SYNTAXES);
        operations.unwrap_or_default()
    }
}

/// In columns, with a tab stop every 8.
fn indent(text: &str) -> usize {
    let spaces = text.chars().take_while(|c| c.is_whitespace());
    spaces.fold(0, |column, space| match space {
        '\t' => (column / 8 + 1) * 8,
        _ => column + 1,
    })
}

/// `text` starts with something else than a space, and that has the scopes of `stack`.
fn role_of(text: &str, stack: &[Scope]) -> Role {
    let opens = text.ends_with(['{', '(', ':']);
    let is_over = text.ends_with(['}', ';', ',']);
    match text.as_bytes()[0] {
        b'{' => Role::Inner,
        b'}' | b']' if opens => Role::Inner,
        b')' | b'>' if !is_over => Role::Inner,
        b'}' | b']' | b')' | b'>' => Role::End,
        _ if is_in(stack, &*ASIDES) => Role::Aside,
        _ if text.ends_with(':') && is_in(stack, &*GO_VARIABLES) => Role::Aside,
        _ if !is_in(stack, &*KEYWORDS) => Role::Other,
        _ if INNER_KEYWORDS.iter().any(|word| text.starts_with(word)) => Role::Inner,
        _ if text.starts_with("end") => Role::End,
        _ => Role::Other,
    }
}

/// One version of a file.
#[derive(Clone, Copy, Debug)]
pub struct Version<'a> {
    pub content: &'a [u8],
    pub functions: &'a [Function],
}

/// What `function` of the `old` version has become in the `new` one. None when it is gone.
pub fn follow<'a>(_function: &Function, _old: Version, _new: Version<'a>) -> Option<&'a Function> {
    todo!()
}

/// Where `lines` of the `old` text are in the `new` one. None when nothing is there in their place.
pub fn follow_lines(
    _lines: &RangeInclusive<u32>,
    _old: &[u8],
    _new: &[u8],
) -> Option<RangeInclusive<u32>> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path, the text of the file, and the name, the first and the last line of its functions.
    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, u32, u32)]);

    fn found(path: &str, content: &[u8]) -> Vec<(String, u32, u32)> {
        find(&RepoPath::new(path), content)
            .into_iter()
            .map(|function| {
                let (first, last) = function.lines.into_inner();
                (function.name, first, last)
            })
            .collect()
    }

    fn check(cases: &[Case]) {
        for (path, text, expected) in cases {
            let expected: Vec<_> = expected
                .iter()
                .map(|&(name, first, last)| (name.to_owned(), first, last))
                .collect();
            assert_eq!(found(path, text.as_bytes()), expected, "{path}\n{text}");
        }
    }

    #[test]
    fn finds_the_functions_of_a_file() {
        check(&[
            (
                "a.rs",
                "use b;\n\
                 \n\
                 impl A {\n\
                 \x20   #[inline]\n\
                 \x20   pub fn new() -> Self {\n\
                 \x20       Self\n\
                 \x20   }\n\
                 }\n\
                 \n\
                 impl B {\n\
                 \x20   fn new() -> Self {\n\
                 \n\
                 \x20       Self\n\
                 \x20   }\n\
                 \x20   fn empty() {}\n\
                 }\n",
                &[("new", 5, 7), ("new", 11, 14), ("empty", 15, 15)],
            ),
            (
                "a.py",
                "@cached\n\
                 def 面積(幅):\n\
                 \x20   # 幅 は 正\n\
                 \x20   return 幅\n\
                 \n\
                 class A:\n\
                 \x20   async def go(self):\n\
                 \x20       pass\n\
                 \n\
                 x = 1\n",
                &[("面積", 2, 4), ("go", 7, 8)],
            ),
            (
                "a.lua",
                "local function a()\n\
                 \x20 return '静か'\n\
                 end\n\
                 function M.b() end\n\
                 M.c = function()\n\
                 end\n",
                &[("a", 1, 3), ("b", 4, 4), ("c", 5, 6)],
            ),
            (
                "a.ts",
                "export function a(): void {\n\
                 \x20 return;\n\
                 }\n\
                 const b = (x: number) => {\n\
                 \x20 return x;\n\
                 };\n\
                 class C {\n\
                 \x20 async d() {\n\
                 \x20   return 1;\n\
                 \x20 }\n\
                 }\n",
                &[("a", 1, 3), ("b", 4, 6), ("d", 8, 10)],
            ),
            (
                "a.go",
                "func a() {\n\
                 \tx := 1\n\
                 }\n\
                 \n\
                 func (t *T) B() error {\n\
                 \treturn nil\n\
                 }\n",
                &[("a", 1, 3), ("B", 5, 7)],
            ),
            (
                "a.sh",
                "a() {\n\
                 \x20 echo 1\n\
                 }\n\
                 function b {\n\
                 \x20 a\n\
                 }\n\
                 a\n",
                &[("a", 1, 3), ("b", 4, 6)],
            ),
            (
                "a.c",
                "static int a(int x)\n\
                 {\n\
                 \x20 return x;\n\
                 }\n\
                 #define TWICE(x) ((x) * 2)\n\
                 int b;\n",
                &[("a", 1, 4), ("TWICE", 5, 5)],
            ),
        ]);
    }

    #[test]
    fn leaves_out_the_functions_inside_another_one() {
        check(&[
            (
                "a.rs",
                "fn a() {\n\
                 \x20   fn b() {\n\
                 \x20   }\n\
                 }\n\
                 fn c() {}\n",
                &[("a", 1, 4), ("c", 5, 5)],
            ),
            (
                "a.py",
                "def a():\n\
                 \x20   def b():\n\
                 \x20       pass\n\
                 \x20   return b\n\
                 def c(): pass\n",
                &[("a", 1, 4), ("c", 5, 5)],
            ),
            (
                "a.ts",
                "function a() {\n\
                 \x20 const b = () => {\n\
                 \x20 };\n\
                 }\n",
                &[("a", 1, 4)],
            ),
        ]);
    }

    #[test]
    fn knows_a_call_from_a_definition() {
        check(&[
            (
                "a.ts",
                "a(1);\n\
                 b.c<T>(2);\n\
                 new D(3);\n\
                 @E({})\n\
                 class F {\n\
                 \x20 @G() h() {}\n\
                 }\n\
                 i`text`;\n",
                &[("h", 6, 6)],
            ),
            ("a.tsx", "a(1);\nconst b = () => <C />;\n", &[("b", 2, 2)]),
            ("a.py", "a(1)\n@b(2)\ndef c(): d(3)\n", &[("c", 3, 3)]),
            ("a.lua", "a(1)\nb.c(2)\nd:e(3)\nf{}\n", &[]),
            ("a.sh", "a 1\nb() { a 2; }\n", &[("b", 2, 2)]),
        ]);
    }

    #[test]
    fn finds_a_function_in_the_arguments_of_a_call() {
        check(&[
            (
                "a.ts",
                "a('静か', () => {\n\
                 \x20 function b() {\n\
                 \x20 }\n\
                 });\n",
                &[("b", 2, 3)],
            ),
            (
                "a.lua",
                "a('静か', function()\n\
                 \x20 local function b()\n\
                 \x20 end\n\
                 end)\n",
                &[("b", 2, 3)],
            ),
            ("a.fish", "function a\n\x20 b 1\nend\n", &[("a", 1, 3)]),
        ]);
    }

    #[test]
    fn follows_the_head_of_a_function_over_several_lines() {
        check(&[
            (
                "a.rs",
                "impl A {\n\
                 \x20   pub fn a<T>(\n\
                 \x20       x: T,\n\
                 \x20   ) -> Self\n\
                 \x20   where\n\
                 \x20       T: B,\n\
                 \x20   {\n\
                 \x20       x\n\
                 \x20   }\n\
                 \x20   fn b<\n\
                 \x20       T,\n\
                 \x20   >(\n\
                 \x20       x: T,\n\
                 \x20   ) {\n\
                 \x20   }\n\
                 }\n",
                &[("a", 2, 9), ("b", 10, 15)],
            ),
            (
                "a.py",
                "def a(\n\
                 \x20   x,\n\
                 ) -> int:\n\
                 \x20   return x\n\
                 def b(\n\
                 \x20   x,\n\
                 ): return x\n\
                 def c(x={\n\
                 }):\n\
                 \x20   pass\n\
                 x = 1\n",
                &[("a", 1, 4), ("b", 5, 7), ("c", 8, 10)],
            ),
            (
                "a.ts",
                "function a({\n\
                 \x20 x,\n\
                 }: {\n\
                 \x20 x: string;\n\
                 }) {\n\
                 \x20 return x;\n\
                 }\n\
                 const b = <\n\
                 \x20 T,\n\
                 >(\n\
                 \x20 x: T,\n\
                 ) => {\n\
                 \x20 return x;\n\
                 };\n\
                 function c<T extends {\n\
                 \x20 x: 1;\n\
                 }>(\n\
                 \x20 x: T,\n\
                 ) {\n\
                 }\n",
                &[("a", 1, 7), ("b", 8, 14), ("c", 15, 20)],
            ),
            (
                "a.go",
                "func a(\n\
                 \tx int,\n\
                 ) (\n\
                 \tint, error,\n\
                 ) {\n\
                 \treturn x, nil\n\
                 }\n",
                &[("a", 1, 7)],
            ),
            ("a.sh", "a()\n{\n\x20 b\n}\n", &[("a", 1, 4)]),
            (
                "a.c",
                "int a(\n\
                 \x20 int x\n\
                 );\n\
                 int b(int x);\n",
                &[("a", 1, 3), ("b", 4, 4)],
            ),
        ]);
    }

    #[test]
    fn knows_an_end_from_a_name_that_starts_like_one() {
        check(&[
            ("a.py", "def a():\n\x20   pass\nend = 1\n", &[("a", 1, 2)]),
            (
                "a.lua",
                "local function a() end\nendless()\n",
                &[("a", 1, 1)],
            ),
            ("a.sh", "a() { b; }\nwhereami\n", &[("a", 1, 1)]),
        ]);
    }

    #[test]
    fn goes_on_after_a_text_with_less_indentation() {
        check(&[
            (
                "a.rs",
                "fn a() {\n\
                 \x20   let x = \"\n\
                 静か\n\
                 }\n\
                 \";\n\
                 \x20   x\n\
                 }\n\
                 fn b() {}\n",
                &[("a", 1, 7), ("b", 8, 8)],
            ),
            (
                "a.py",
                "def a():\n\
                 \x20   \"\"\"静か\n\
                 な\n\
                 \n\
                 def b():\n\
                 \"\"\"\n\
                 def c(x):\n\
                 \x20   return f'''\n\
                 {x}\n\
                 '''\n",
                &[("a", 1, 6), ("c", 7, 10)],
            ),
            (
                "a.lua",
                "local function a()\n\
                 \x20 return [[\n\
                 b\n\
                 ]]\n\
                 end\n",
                &[("a", 1, 5)],
            ),
            (
                "a.ts",
                "const a = () => {\n\
                 \x20 return `\n\
                 ${b({\n\
                 })}\n\
                 `;\n\
                 };\n",
                &[("a", 1, 6)],
            ),
            (
                "a.go",
                "func a() string {\n\treturn `\n}\n`\n}\n",
                &[("a", 1, 5)],
            ),
            (
                "a.sh",
                "a() {\n\x20 cat <<EOF\n}\nEOF\n\x20 b\n}\n",
                &[("a", 1, 6)],
            ),
        ]);
    }

    #[test]
    fn goes_on_after_a_label_a_comment_or_an_if_of_the_preprocessor() {
        check(&[
            (
                "a.go",
                "func a() {\n\
                 \tfor {\n\
                 \n\
                 Cases:\n\
                 \t\tbreak Cases\n\
                 \t}\n\
                 }\n",
                &[("a", 1, 7)],
            ),
            (
                "a.c",
                "int a(int x)\n\
                 {\n\
                 #if X\n\
                 \x20 b(1);\n\
                 #define C(y) \\\n\
                 (y)\n\
                 \x20 c(2);\n\
                 out:\n\
                 \x20 return 0;\n\
                 }\n",
                &[("a", 1, 10)],
            ),
            (
                "a.py",
                "def a():\n\
                 \x20   b()\n\
                 #    c()\n\
                 \x20   d()\n",
                &[("a", 1, 4)],
            ),
            (
                "a.rs",
                "fn a() {\n\
                 \x20   b();\n\
                 /*\n\
                 \x20   c();\n\
                 */\n\
                 \x20   d();\n\
                 }\n",
                &[("a", 1, 7)],
            ),
        ]);
    }

    #[test]
    fn leaves_out_what_stands_between_two_functions() {
        check(&[
            (
                "a.py",
                "def a():\n\
                 \x20   pass\n\
                 \n\
                 # 次 の 関数\n\
                 def b():\n\
                 \x20   pass\n\
                 try:\n\
                 \x20   c()\n\
                 except D:\n\
                 \x20   pass\n",
                &[("a", 1, 2), ("b", 5, 6)],
            ),
            (
                "a.c",
                "int a(int x);\n\
                 /*\n\
                 \x20* 次 の 関数\n\
                 \x20*/\n\
                 int b(int x)\n\
                 {\n\
                 }\n\
                 /*\n\
                 \x20* 終わり\n\
                 \x20*/\n",
                &[("a", 1, 1), ("b", 5, 7)],
            ),
            (
                "a.h",
                "int a(int x);\n\
                 #if X\n\
                 \x20 int y;\n\
                 #endif\n\
                 #define B(x) \\\n\
                 \x20 c(x); \\\n\
                 d(x)\n\
                 #if X\n\
                 \x20 int z;\n\
                 #endif\n",
                &[("a", 1, 1), ("B", 5, 7)],
            ),
            (
                "a.h",
                "int a(\n\
                 \x20 int x\n\
                 );\n\
                 #if X\n\
                 \x20 int y;\n\
                 #endif\n",
                &[("a", 1, 3)],
            ),
        ]);
    }

    #[test]
    fn reads_tabs_as_the_columns_they_fill() {
        check(&[
            (
                "a.ts",
                "class A {\n\
                 \x20   a() {\n\
                 \tb();\n\
                 \x20   }\n\
                 \x20       c() {\n\
                 \t    d();\n\
                 \x20   \t}\n\
                 }\n",
                &[("a", 2, 4), ("c", 5, 7)],
            ),
            (
                "Makefile",
                "a: b\n\tc\n\n\td\ne:\n",
                &[("a", 1, 4), ("e", 5, 5)],
            ),
        ]);
    }

    #[test]
    fn numbers_the_lines_like_git() {
        check(&[
            (
                "a.rs",
                "\r\nfn a() {\r\n\r\n    b();\r\n}\r\nfn c() {\r\n}",
                &[("a", 2, 5), ("c", 6, 7)],
            ),
            (
                "a.py",
                "x = 'a\u{b}\u{c}\u{2028}b'\n\u{c}\ndef c():\n    pass",
                &[("c", 3, 4)],
            ),
        ]);
    }

    #[test]
    fn reads_bytes_that_are_not_utf_8() {
        let content = b"# \xff\ndef a():\n    return '\xe9'\n";
        assert_eq!(found("a.py", content), [("a".to_owned(), 2, 3)]);
    }

    #[test]
    fn finds_nothing_where_there_are_no_functions() {
        check(&[
            ("a.rs", "", &[]),
            ("a.rs", "\n", &[]),
            ("a.rs", "struct A;\n", &[]),
            ("a.unknown", "fn a() {}\n", &[]),
            ("a.rs", "fn a() {}\n\0", &[]),
            ("README.md", "# A\n\n```rust\nfn a() {}\n```\n", &[]),
        ]);
    }

    #[test]
    fn finds_the_functions_below_a_missing_brace() {
        check(&[
            (
                "a.rs",
                "impl A {\n\
                 \x20   fn a() {\n\
                 \x20       if x {\n\
                 \x20   }\n\
                 \x20   fn b() {\n\
                 \x20   }\n\
                 }\n\
                 fn c() {\n\
                 \x20   if x {\n\
                 fn d() {\n\
                 }\n",
                &[("a", 2, 4), ("b", 5, 6), ("c", 8, 9), ("d", 10, 11)],
            ),
            (
                "a.go",
                "func a() {\n\tif x {\n}\n\nfunc b() {\n}\n",
                &[("a", 1, 3), ("b", 5, 6)],
            ),
            (
                "a.ts",
                "function a() {\n\x20 if (x) {\n}\n\nfunction b() {\n}\n",
                &[("a", 1, 3), ("b", 5, 6)],
            ),
            (
                "a.lua",
                "function a()\n\x20 if x then\nend\n\nfunction b()\nend\n",
                &[("a", 1, 3), ("b", 5, 6)],
            ),
            (
                "a.sh",
                "a() {\n\x20 if x; then\n}\n\nb() {\n\x20 c\n}\n",
                &[("a", 1, 3), ("b", 5, 7)],
            ),
        ]);
    }

    #[test]
    fn reads_on_after_a_line_that_is_too_long() {
        let long = "長".repeat(2000);
        check(&[(
            "a.rs",
            &format!("fn a() {{\n    /* {long}\n}}\nfn b() {{ /* {long} */ }}\nfn c() {{}}\n"),
            &[("a", 1, 3), ("c", 5, 5)],
        )]);
    }

    #[test]
    fn finds_the_functions_of_more_languages() {
        check(&[
            (
                "a.swift",
                "class A {\n\
                 \x20   func a(x: Int) -> B {\n\
                 \x20       c(1)\n\
                 \x20       let d = \"\"\"\n\
                 静か\n\
                 \"\"\"\n\
                 \x20       return B(d)\n\
                 \x20   }\n\
                 }\n\
                 e(2)\n",
                &[("a", 2, 8)],
            ),
            (
                "a.rb",
                "def a\n\
                 \x20 b\n\
                 rescue C\n\
                 \x20 d\n\
                 ensure\n\
                 \x20 e\n\
                 end\n\
                 f\n",
                &[("a", 1, 7)],
            ),
        ]);
    }

    #[test]
    fn looks_into_a_file_up_to_a_size() {
        let largest = format!("fn a() {{}}\n{}", " ".repeat(512 * 1024 - 10));
        assert_eq!(found("a.rs", largest.as_bytes()).len(), 1);

        let too_large = format!("{largest} ");
        assert_eq!(found("a.rs", too_large.as_bytes()), []);
    }
}
