use std::fs;
use std::path::{Path, PathBuf};

const QUOTES_AND_BRACES: [&str; 4] = ["'\"'", "'\\\"'", "'{'", "'}'"];

pub struct Literal<'a> {
    pub before: &'a str,
    pub text: String,
}

struct Scanner<'a> {
    source: &'a str,
    at: usize,
    found: Vec<Literal<'a>>,
}

// Also gives the literals of the code that Slint accepts inside a text.
pub fn literals(source: &str) -> Vec<Literal<'_>> {
    let mut scanner = Scanner {
        source,
        at: 0,
        found: Vec::new(),
    };
    scanner.code();
    scanner.found
}

impl Scanner<'_> {
    fn skip_past(&mut self, end: &str) {
        let rest = &self.source[self.at..];
        self.at += rest.find(end).map_or(rest.len(), |found| found + end.len());
    }

    fn step(&mut self) -> Option<char> {
        let letter = self.source[self.at..].chars().next()?;
        self.at += letter.len_utf8();
        Some(letter)
    }

    fn code(&mut self) {
        let mut open = 0;
        loop {
            let rest = &self.source[self.at..];
            let quote = QUOTES_AND_BRACES.iter().find(|q| rest.starts_with(**q));
            if rest.starts_with("//") {
                self.skip_past("\n");
            } else if rest.starts_with("/*") {
                self.skip_past("*/");
            } else if let Some(quote) = quote {
                self.at += quote.len();
            } else if let Some(hashes) = raw_string(self.source, self.at) {
                self.raw(hashes);
            } else {
                match self.step() {
                    Some('"') => self.string(),
                    Some('{') => open += 1,
                    Some('}') if open > 0 => open -= 1,
                    None | Some('}') => return,
                    Some(_) => {}
                }
            }
        }
    }

    fn raw(&mut self, hashes: usize) {
        let before = self.source[..self.at].trim_end();
        let start = self.at + "r\"".len() + hashes;
        let end = format!("\"{}", "#".repeat(hashes));
        self.at = start;
        self.skip_past(&end);
        let text = self.source[start..self.at - end.len()].to_owned();
        self.found.push(Literal { before, text });
    }

    fn string(&mut self) {
        let before = self.source[..self.at - 1].trim_end();
        let mut text = String::new();
        while let Some(letter) = self.step() {
            match letter {
                '"' => break,
                '\\' => match self.step() {
                    Some('{') => self.code(),
                    escaped => text.extend(escaped.filter(|letter| !letter.is_alphanumeric())),
                },
                _ => text.push(letter),
            }
        }
        self.found.push(Literal { before, text });
    }
}

fn raw_string(source: &str, at: usize) -> Option<usize> {
    let after = source[at..].strip_prefix('r')?;
    let hashes = after.len() - after.trim_start_matches('#').len();
    let in_a_name = source[..at].ends_with(|letter: char| letter.is_alphanumeric());
    (after[hashes..].starts_with('"') && !in_a_name).then_some(hashes)
}

pub fn files(folder: &str, extension: &str) -> Vec<(PathBuf, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    collect(&crates.join(folder), extension, &mut found);
    found
}

fn collect(folder: &Path, extension: &str, found: &mut Vec<(PathBuf, String)>) {
    for entry in fs::read_dir(folder).expect("folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            collect(&path, extension, found);
        } else if path.extension().is_some_and(|known| known == extension) {
            let source = fs::read_to_string(&path).expect("source");
            found.push((path, source));
        }
    }
}
