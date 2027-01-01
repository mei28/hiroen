//! Which language a file is in, and the definitions to read it with.

use std::{ffi::OsStr, path::Path, sync::LazyLock};

use syntect::parsing::{SyntaxReference, SyntaxSet};

use crate::model::RepoPath;

/// File names and extensions that the syntax set does not know, with one it does.
const ALIASES: [(&str, &str); 6] = [
    ("cjs", "js"),
    ("flake.lock", "json"),
    ("jsonc", "json"),
    ("jsx", "tsx"),
    ("mjs", "js"),
    ("plist", "xml"),
];

pub(crate) static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// By the name of the file, or else by its first line. None when the language is unknown.
pub(crate) fn of(path: &RepoPath, first_line: Option<&str>) -> Option<&'static SyntaxReference> {
    let named = |name: Option<&OsStr>| {
        let name = name?.to_str()?;
        let alias = ALIASES.iter().find(|(unknown, _)| *unknown == name);
        SYNTAXES.find_syntax_by_extension(alias.map_or(name, |(_, known)| known))
    };
    let path = Path::new(path.as_os_str());
    named(path.file_name())
        .or_else(|| named(path.extension()))
        .or_else(|| SYNTAXES.find_syntax_by_first_line(first_line?))
}
