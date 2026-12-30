//! Which rows of a page hold what a person has typed.

use crate::rows::{Item, Kind, Row, RowId};

/// What is typed, in lower case and split at white space. A row has to hold every word.
pub struct Words(Vec<String>);

impl Words {
    pub fn new(text: &str) -> Self {
        Self(text.split_whitespace().map(str::to_lowercase).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What a search knows a row by, in lower case. It can be more than the row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    text: String,
    /// Where the name of a file starts, behind its folders. Zero for anything else.
    name_start: usize,
}

impl Known {
    /// No word goes across two parts, because no word has a newline.
    pub fn by(parts: &[&str]) -> Self {
        Self {
            text: parts.join("\n").to_lowercase(),
            name_start: 0,
        }
    }

    pub fn by_path(folders: &str, name: &str) -> Self {
        let folders = folders.to_lowercase();
        Self {
            name_start: folders.len(),
            text: folders + &name.to_lowercase(),
        }
    }
}

/// The rows that hold every word, below their headings, which count them. Within a section those
/// come first that hold the words in the name of a file and not only in its folders. Everything
/// else goes: text, blank rows, and headings that nothing is left of.
pub fn narrow(rows: &[Row], words: &Words) -> Vec<Row> {
    let mut left = vec![];
    for section in rows.chunk_by(|_, next| next.kind != Kind::Heading) {
        let found = section.iter().filter_map(|row| {
            let only_in_folders = words_only_in_folders(row.item()?, words)?;
            Some((only_in_folders, row))
        });
        let mut found: Vec<_> = found.collect();
        found.sort_by_key(|(only_in_folders, _)| *only_in_folders);
        let heading = section.first().filter(|row| row.kind == Kind::Heading);
        if let Some(heading) = heading
            && !found.is_empty()
        {
            left.push(heading.counting(found.len()));
        }
        left.extend(found.into_iter().map(|(_, row)| row.clone()));
    }
    left
}

/// How many of the words are nowhere but in the folders. None if one is missing.
fn words_only_in_folders(item: &Item, words: &Words) -> Option<usize> {
    let known = item.known.as_ref()?;
    let name = &known.text[known.name_start..];
    let mut only_in_folders = 0;
    for word in &words.0 {
        if name.contains(word) || starts_the_sha(item, word) {
            continue;
        }
        if !known.text.contains(word) {
            return None;
        }
        only_in_folders += 1;
    }
    Some(only_in_folders)
}

/// A person copies a SHA from its start. Anywhere in it, two letters would find every seventh
/// commit.
fn starts_the_sha(item: &Item, word: &str) -> bool {
    matches!(&item.id, RowId::Commit(sha) if sha.as_str().starts_with(word))
}
