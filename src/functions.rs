//! The functions in the text of a file.
//!
//! A name comes from the syntax definitions, the end of a function from the indentation. Counting
//! braces instead would lose every function below a missing one.

use std::{
    iter,
    ops::{Range, RangeInclusive},
    panic::resume_unwind,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices};
use syntect::parsing::{ParseState, Scope, ScopeStack, ScopeStackOp, SyntaxReference};

use crate::{
    model::{Function, RepoPath},
    patch::{self, MAX_STYLED_CHARS},
    syntax::{self, SYNTAXES},
};

/// In a larger file no functions are looked for. This much takes one core about 4 s in TypeScript, the
/// slowest language, and 1 s in Rust. It is 10,000 lines or more.
pub(crate) const MAX_BYTES: usize = 512 * 1024;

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
    Outline::of(path, content).functions
}

/// The functions of a file, and what it takes to read another text in the place of one.
#[derive(Default)]
pub struct Outline {
    /// In the order of the file, without those inside another one.
    pub functions: Vec<Function>,
    /// Right before the first line of each function. They know what it stands in, such as a class.
    readers: Vec<Reader>,
}

impl Outline {
    pub fn of(path: &RepoPath, content: &[u8]) -> Self {
        if content.len() > MAX_BYTES || patch::is_binary(content) {
            return Self::default();
        }
        let text = String::from_utf8_lossy(content);
        let Some(syntax) = syntax::of(path, text.lines().next()) else {
            return Self::default();
        };
        Self::read(Reader::new(syntax), &text)
    }

    /// None if the file does not have this function.
    pub fn surroundings_of(&self, function: &Function) -> Option<Surroundings> {
        let index = self.functions.iter().position(|own| own == function)?;
        Some(Surroundings(self.readers[index].clone()))
    }

    fn read(reader: Reader, text: &str) -> Self {
        let Stretch { readers, lines, .. } =
            Stretch::read_in_parts(reader, &text.lines().collect::<Vec<_>>());
        let mut outline = Self::default();
        let mut outside = 0;
        for ((first, line), reader) in lines.iter().enumerate().zip(readers) {
            let Some(name) = &line.name else {
                continue;
            };
            if first < outside {
                continue;
            }
            let last = last_line(&lines, first);
            outside = last + 1;
            outline.functions.push(Function {
                name: name.clone(),
                lines: number(first)..=number(last),
            });
            outline.readers.push(reader);
        }
        outline
    }
}

/// Fewer lines are not worth a part of their own.
const MIN_PART: usize = 64;

/// With more parts at once, more are read twice after a wrong guess.
const MOST_AT_ONCE: usize = 16;

/// Lines of a file that follow each other, each with the reader as it was right before it.
struct Stretch<'a> {
    readers: Vec<Reader>,
    lines: Vec<Line<'a>>,
    /// After the last line.
    after: Reader,
}

impl<'a> Stretch<'a> {
    fn read(mut reader: Reader, lines: &[&'a str]) -> Self {
        let mut readers = Vec::with_capacity(lines.len());
        let lines = lines.iter().map(|line| {
            readers.push(reader.clone());
            reader.read(line)
        });
        Self {
            lines: lines.collect(),
            readers,
            after: reader,
        }
    }

    /// The same, with several parts read at the same time.
    ///
    /// What a line is depends on all lines above it. But most parts end as they started, with the same
    /// things open around them, if any. So the next ones are read as if all of them did. From the first
    /// that did not, they are read again. More are read at once as long as that was right, so that little is
    /// read twice in a file where it often is not.
    fn read_in_parts(reader: Reader, lines: &[&'a str]) -> Self {
        let parts = parts(lines);
        let mut all = Self::read(reader, &[]);
        let mut left = &parts[..];
        let mut at_once = 1;
        while !left.is_empty() {
            let next = &left[..left.len().min(at_once)];
            let before = all.after.clone();
            let read = at_the_same_time(next, |lines| Self::read(before.clone(), lines));
            let mut right = 0;
            for part in read {
                if all.after != before {
                    break;
                }
                all.add(part);
                right += 1;
            }
            at_once = if right == next.len() {
                MOST_AT_ONCE.min(at_once * 4)
            } else {
                1
            };
            left = &left[right..];
        }
        all
    }

    fn add(&mut self, next: Self) {
        self.readers.extend(next.readers);
        self.lines.extend(next.lines);
        self.after = next.after;
    }
}

/// Each part but the first starts with a line without an indentation, below an empty one.
fn parts<'l, 'a>(lines: &'l [&'a str]) -> Vec<&'l [&'a str]> {
    let mut parts = Vec::new();
    let mut start = 0;
    for index in MIN_PART..lines.len() {
        let is_outside = lines[index - 1].is_empty() && indent(lines[index]) == 0;
        if is_outside && !lines[index].is_empty() && index - start >= MIN_PART {
            parts.push(&lines[start..index]);
            start = index;
        }
    }
    parts.push(&lines[start..]);
    parts
}

/// What `work` makes of each item, on all cores but one. That one is for the keys and the screen.
fn at_the_same_time<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    // A core that is slower than the others takes fewer of them.
    let work_on_some = || {
        let indexes = iter::repeat_with(|| next.fetch_add(1, Ordering::Relaxed));
        let some = indexes.map_while(|index| Some((index, work(items.get(index)?))));
        some.collect::<Vec<_>>()
    };
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let mut done = thread::scope(|scope| {
        let others = 1..items.len().min(cores - 1);
        let others: Vec<_> = others.map(|_| scope.spawn(work_on_some)).collect();
        let mut done = work_on_some();
        for other in others {
            done.extend(other.join().unwrap_or_else(|panic| resume_unwind(panic)));
        }
        done
    });
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

/// What a function stands in, such as a class. With it a few lines of another version of the file can be
/// read as if they stood there, without a search through that version.
pub struct Surroundings(Reader);

impl Surroundings {
    pub fn functions_in(&self, text: &str) -> Vec<Function> {
        Outline::read(self.0.clone(), text).functions
    }

    /// Whether one of the lines names the same function.
    pub fn is_named_in(&self, text: &str, named: Named) -> bool {
        text.lines().any(|line| self.names(line, named))
    }

    /// The functions of a file that have the same name and start in one of the lines `within`, the last
    /// one first. The next one is only read when it is asked for.
    pub fn namesakes<'a>(
        &'a self,
        file: &'a [&str],
        within: Range<usize>,
        named: Named<'a>,
    ) -> impl Iterator<Item = Function> + 'a {
        let lines = within
            .rev()
            .filter(move |&line| self.names(file[line], named));
        lines.map(move |first| Function {
            name: named.name.to_owned(),
            lines: number(first)..=number(self.last_line(file, first)),
        })
    }

    /// Of the function that starts in the line `first`.
    fn last_line(&self, file: &[&str], first: usize) -> usize {
        let mut reader = self.0.clone();
        let mut lines = vec![reader.read(file[first])];
        for line in &file[first + 1..] {
            let line = reader.read(line);
            let is_outside = match line.role {
                Role::Blank | Role::Continued | Role::Aside => false,
                Role::Inner => line.indent < lines[0].indent,
                Role::End | Role::Other => line.indent <= lines[0].indent,
            };
            lines.push(line);
            if is_outside {
                break;
            }
        }
        first + last_line(&lines, 0)
    }

    /// Reads only a line that starts with the same words, because a search through all lines can take
    /// longer than a page may.
    fn names(&self, line: &str, named: Named) -> bool {
        let rest = line.trim_start().strip_prefix(named.start());
        rest.is_some_and(|rest| !rest.starts_with(joins_words))
            && self.0.clone().read(line).name.as_deref() == Some(named.name)
    }
}

/// A function by its name and the line that gives it.
#[derive(Clone, Copy)]
pub struct Named<'a> {
    pub name: &'a str,
    pub line: &'a str,
}

impl<'a> Named<'a> {
    /// The line up to the end of the name.
    fn start(&self) -> &'a str {
        let mut places = self.line.match_indices(self.name);
        let is_whole = |&(start, _): &(usize, &str)| !self.line[..start].ends_with(joins_words);
        let end = places
            .find(is_whole)
            .map_or(0, |(start, name)| start + name.len());
        self.line[..end].trim_start()
    }
}

fn joins_words(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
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

/// Reads the lines of a file one after the other. Two that are equal read the same in any line.
#[derive(Clone, PartialEq, Eq)]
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
pub(crate) fn indent(text: &str) -> usize {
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
///
/// A name that both versions have just once decides. Otherwise it is the function to which the
/// lines have gone, if that has the same name or, after a renaming, more than half of the lines.
pub fn follow<'a>(function: &Function, old: Version, new: Version<'a>) -> Option<&'a Function> {
    if let Some(same) = by_name(&function.name, old, new) {
        return Some(same);
    }
    let difference = Difference::between(old.content, new.content);
    let claims = new.functions.iter().filter_map(|candidate| {
        let claim = difference.claim(function, candidate)?;
        let is_free = by_name(&candidate.name, old, new).is_none();
        is_free.then_some((claim, candidate))
    });
    let (claim, heir) = claims.max_by_key(|(claim, _)| *claim)?;
    // When one of two functions of the same name is deleted, the lines of both can lead to the one
    // that is left.
    let mut others = old.functions.iter();
    let is_taken = others.any(|other| difference.claim(other, heir) > Some(claim));
    (!is_taken).then_some(heir)
}

/// The function with this name in the `new` version, if both versions have just one.
fn by_name<'a>(name: &str, old: Version, new: Version<'a>) -> Option<&'a Function> {
    only(old.functions, name).and_then(|_| only(new.functions, name))
}

fn only<'a>(functions: &'a [Function], name: &str) -> Option<&'a Function> {
    let mut named = functions.iter().filter(|function| function.name == name);
    let first = named.next()?;
    named.next().is_none().then_some(first)
}

/// Where `lines` of the `old` text are in the `new` one. None when nothing is there in their place.
pub fn follow_lines(
    lines: &RangeInclusive<u32>,
    old: &[u8],
    new: &[u8],
) -> Option<RangeInclusive<u32>> {
    let place = Difference::between(old, new).place(&indexes(lines))?;
    Some(number(place.start)..=number(place.end - 1))
}

fn indexes(lines: &RangeInclusive<u32>) -> Range<usize> {
    *lines.start() as usize - 1..*lines.end() as usize
}

/// What stays and what changes between the lines of two texts.
struct Difference<'a> {
    old: Vec<&'a [u8]>,
    new: Vec<&'a [u8]>,
    parts: Vec<DiffOp>,
}

/// How well a function of the new text goes with one of the old text: whether it has the same name,
/// and then how many lines both have.
type Claim = (bool, usize);

impl<'a> Difference<'a> {
    fn between(old: &'a [u8], new: &'a [u8]) -> Self {
        let lines_of = |text: &'a [u8]| text.split_inclusive(|&byte| byte == b'\n').collect();
        let (old, new): (Vec<_>, Vec<_>) = (lines_of(old), lines_of(new));
        let parts = capture_diff_slices(Algorithm::Myers, &old, &new);
        Self { old, new, parts }
    }

    /// From the first to the last line of the new text that is there for one of `lines`. In a part
    /// that changed, the first old line has become the first new one, the second the second, and
    /// the last one all that are left.
    fn place(&self, lines: &Range<usize>) -> Option<Range<usize>> {
        let mut places = self.parts.iter().filter_map(|part| {
            let (old, new) = (part.old_range(), part.new_range());
            let (start, end) = (lines.start.max(old.start), lines.end.min(old.end));
            if start >= end {
                return None;
            }
            let place = |line: usize| (new.start + (line - old.start)).min(new.end);
            let until = if end == old.end { new.end } else { place(end) };
            (place(start) < until).then(|| place(start)..until)
        });
        let first = places.next()?;
        let end = places.next_back().map_or(first.end, |last| last.end);
        Some(first.start..end)
    }

    /// None when `new` is not where `old` was, or has another name and at most half of its lines.
    fn claim(&self, old: &Function, new: &Function) -> Option<Claim> {
        let (old_lines, new_lines) = (indexes(&old.lines), indexes(&new.lines));
        let place = self.place(&old_lines)?;
        if place.end <= new_lines.start || new_lines.end <= place.start {
            return None;
        }
        let shared = self.shared(&old_lines, &new_lines);
        let has_same_name = old.name == new.name;
        (has_same_name || shared * 2 > old_lines.len()).then_some((has_same_name, shared))
    }

    /// Compares only these lines. The difference of the whole texts can give a `}` of one function
    /// to the next one.
    fn shared(&self, old: &Range<usize>, new: &Range<usize>) -> usize {
        let (old, new) = (&self.old[old.clone()], &self.new[new.clone()]);
        let parts = capture_diff_slices(Algorithm::Myers, old, new);
        let same = parts.iter().filter(|part| part.tag() == DiffTag::Equal);
        same.map(|part| part.old_range().len()).sum()
    }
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

    /// A long file is read in several places at the same time. Each line here stands below an empty one and
    /// looks as if nothing were open above it, but in the middle it is a part of the text.
    #[test]
    fn finds_the_functions_above_and_below_a_long_text_and_none_in_it() {
        for (path, function, opens, closes) in [
            ("a.rs", "fn b() {}", "/*", "*/"),
            ("a.rs", "fn b() {}", "const TEXT: &str = r#\"", "\"#;"),
            ("a.py", "def b(): pass", "TEXT = \"\"\"", "\"\"\""),
            ("a.ts", "function b() {}", "const text = `", "`;"),
            ("a.lua", "function b() end", "--[[", "]]"),
            ("a.go", "func b() {}", "var text = `", "`"),
            ("a.c", "void b(void) {}", "/*", "*/"),
        ] {
            let many = format!("\n{function}\n").repeat(200);
            let text = format!("{many}{opens}\n{many}{closes}\n{many}");
            let above = (1..=200).map(|nth| 2 * nth);
            let below = (1..=200).map(|nth| 802 + 2 * nth);
            let lines = above.chain(below);
            let expected: Vec<_> = lines.map(|line| ("b".to_owned(), line, line)).collect();
            assert_eq!(found(path, text.as_bytes()), expected, "{path} {opens}");
        }
    }

    /// What is open around them changes in the middle of a part.
    #[test]
    fn finds_the_functions_before_in_and_after_a_long_namespace() {
        let many = "\nvoid b(int x)\n{\n  use(x);\n}\n".repeat(60);
        let text = format!("{many}namespace tea {{\n{many}}}\n{many}");
        let first_lines = |before: u32| (0..60).map(move |nth| before + 5 * nth + 2);
        let lines = [0, 301, 602].into_iter().flat_map(first_lines);
        let expected: Vec<_> = lines.map(|line| ("b".to_owned(), line, line + 3)).collect();
        assert_eq!(found("a.cpp", text.as_bytes()), expected);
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

    /// Texts of an old and a new version, a line of the old one where a function starts, and the
    /// name, the first and the last line of what it has become.
    type Step<'a> = (&'a str, u32, &'a str, Option<(&'a str, u32, u32)>);

    fn check_steps(steps: &[Step]) {
        let path = RepoPath::new("a.rs");
        for (old, first, new, expected) in steps {
            let (old_functions, new_functions) =
                (find(&path, old.as_bytes()), find(&path, new.as_bytes()));
            let mut started = old_functions.iter();
            let function = started.find(|function| function.lines.start() == first);
            let followed = follow(
                function.expect("a function starts there"),
                Version {
                    content: old.as_bytes(),
                    functions: &old_functions,
                },
                Version {
                    content: new.as_bytes(),
                    functions: &new_functions,
                },
            );
            let expected = expected.map(|(name, first, last)| Function {
                name: name.to_owned(),
                lines: first..=last,
            });
            assert_eq!(followed, expected.as_ref(), "{old}\n->\n{new}");
        }
    }

    #[test]
    fn follows_a_function_by_its_name() {
        let old = "fn a() {\n    b();\n    c();\n}\n\nfn d() { e() }\n\nfn f() {\n    g();\n}\n";
        check_steps(&[
            // Moved by the lines above it.
            (old, 8, &format!("use h;\n\n{old}"), Some(("f", 10, 12))),
            // Changed on its only line.
            (old, 6, &old.replace("e()", "h(1)"), Some(("d", 6, 6))),
            // Moved to the other end of the file, and changed.
            (
                old,
                1,
                "fn d() { e() }\n\nfn f() {\n    g();\n}\n\nfn a() {\n    h();\n}\n",
                Some(("a", 7, 9)),
            ),
        ]);
    }

    #[test]
    fn follows_lines_to_where_they_stand() {
        let old = "a\nb\nc\nd\ne\n";
        type Lines = RangeInclusive<u32>;
        let cases: &[(Lines, &str, Option<Lines>)] = &[
            (2..=4, old, Some(2..=4)),
            (2..=4, "x\ny\na\nb\nc\nd\ne\n", Some(4..=6)),
            (2..=4, "a\nb\nc\nd\nx\n", Some(2..=4)),
            // A line that is new inside of them, and one right above them.
            (2..=4, "a\nb\nx\nc\nd\ne\n", Some(2..=5)),
            (2..=4, "a\nx\nb\nc\nd\ne\n", Some(3..=5)),
            // Changed to fewer and to more.
            (2..=4, "a\nx\ne\n", Some(2..=2)),
            (2..=4, "a\nw\nx\ny\nz\ne\n", Some(2..=5)),
            // Only a part of what changed: the lines go in pairs, and the last one gets the rest.
            (1..=2, "a\nw\nx\ny\nz\ne\n", Some(1..=2)),
            (4..=5, "a\nw\nx\ny\nz\ne\n", Some(4..=6)),
            // Some are left.
            (1..=1, "a\ne\n", Some(1..=1)),
            (2..=4, "a\nd\ne\n", Some(2..=2)),
            // None is.
            (2..=4, "a\ne\n", None),
            (4..=4, "a\nx\ne\n", None),
            (2..=4, "", None),
        ];
        for (lines, new, expected) in cases {
            let followed = follow_lines(lines, old.as_bytes(), new.as_bytes());
            assert_eq!(followed, *expected, "{lines:?}\n{new}");
        }
    }

    #[test]
    fn follows_a_function_to_its_new_name() {
        let old = "fn a() {\n    b();\n    c();\n}\n\nfn d() { e() }\n\nfn f() {\n    g();\n}\n";
        check_steps(&[
            (old, 1, &old.replace("a()", "h()"), Some(("h", 1, 4))),
            // Three of its lines are left, below other ones and with a new one between them.
            (
                old,
                1,
                "use i;\n\nfn h() {\n    b();\n    i();\n    c();\n}\n",
                Some(("h", 3, 7)),
            ),
            // Half of its lines are left, one of three, and none of one.
            (old, 1, "fn h() {\n    i();\n    c();\n}\n", None),
            (
                old,
                8,
                &old.replace("f()", "h()").replace("g()", "i()"),
                None,
            ),
            (old, 6, &old.replace("d()", "h()"), None),
        ]);
    }

    /// Two functions of the same name, in the lines 2 to 4 and, together, 8 to 10.
    const IN_A: &str = "impl A {\n    fn new() {\n        a()\n    }\n}\n\n";
    const IN_B: &str = "impl B {\n    fn new() {\n        b()\n    }\n}\n";

    /// The same with nothing around them that tells them apart.
    const BARE_A: &str = "fn new() {\n    a()\n}\n\n";
    const BARE_B: &str = "fn new() {\n    b()\n}\n";

    #[test]
    fn knows_two_functions_of_the_same_name_by_their_lines() {
        let both = &format!("{IN_A}{IN_B}");
        let changed = &both.replace("a()", "c()");
        let with_third = &format!("{}{both}", IN_A.replace(['A', 'a'], "c"));
        let short = "fn new() { 1 }\n\nfn new() { 2 }\n";
        let bare = &format!("{BARE_A}{BARE_B}");
        let bare_with_third = &format!("{}{bare}", BARE_A.replace('a', "c"));
        let split = &format!("fn new() {{\n    c()\n}}\nfn c() {{\n    a()\n}}\n\n{BARE_B}");
        check_steps(&[
            (both, 2, both, Some(("new", 2, 4))),
            (both, 8, both, Some(("new", 8, 10))),
            (both, 2, changed, Some(("new", 2, 4))),
            (both, 8, changed, Some(("new", 8, 10))),
            // Changed on the only line, to what the other one is.
            (short, 1, &short.replace('1', "2"), Some(("new", 1, 1))),
            // A third one above them, and a second one above the only one.
            (both, 2, with_third, Some(("new", 8, 10))),
            (both, 8, with_third, Some(("new", 14, 16))),
            (IN_B, 2, both, Some(("new", 8, 10))),
            (bare, 1, bare_with_third, Some(("new", 5, 7))),
            (bare, 5, bare_with_third, Some(("new", 9, 11))),
            // Its lines are in another one now.
            (bare, 1, split, Some(("new", 1, 3))),
        ]);
    }

    #[test]
    fn knows_when_a_function_is_gone() {
        let (a, b, c) = (
            "fn a() {\n    x();\n    y();\n    z();\n}\n\n",
            "fn b() {\n    w();\n}\n\n",
            "fn c() {\n    x();\n    y();\n    z();\n}\n",
        );
        let all = &format!("{a}{b}{c}");
        check_steps(&[
            (all, 7, &format!("{a}{c}"), None),
            (all, 11, &format!("{a}{b}"), None),
            (all, 7, "", None),
            // Another one with nearly the same lines has changed too, or has moved to its place.
            (all, 1, &format!("{b}{c}").replace("y()", "v()"), None),
            (all, 1, &c.replace("y()", "v()"), None),
            (all, 1, &format!("{c}\n{b}"), None),
        ]);
    }

    #[test]
    fn knows_which_of_two_functions_of_the_same_name_is_gone() {
        let both = &format!("{IN_A}{IN_B}");
        let bare = &format!("{BARE_A}{BARE_B}");
        check_steps(&[
            (both, 2, IN_B, None),
            (both, 8, IN_B, Some(("new", 2, 4))),
            (both, 2, IN_A, Some(("new", 2, 4))),
            (both, 8, IN_A, None),
            (bare, 1, BARE_B, None),
            (bare, 5, BARE_B, Some(("new", 1, 3))),
            (bare, 1, BARE_A, Some(("new", 1, 3))),
            (bare, 5, BARE_A, None),
        ]);
    }
}
