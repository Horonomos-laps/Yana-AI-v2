//! Compares a shell path pattern with a protected path without expanding it on disk.

use super::same_name::folded;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Neither.
    No,
    /// The pattern can name the protected path itself or something below it.
    Inside,
    /// The pattern can name a folder that holds the protected path.
    Above,
}

pub fn is_pattern(path: &str) -> bool {
    path.contains(['*', '?', '['])
}

/// `dots` for a shell with `dotglob`; by default a leading dot must be written explicitly.
pub fn reach(pattern: &str, protected: &str, dots: bool) -> Reach {
    compare(pattern, protected, dots).0
}

/// Can the pattern name exactly this path?
pub fn names(pattern: &str, path: &str, dots: bool) -> bool {
    compare(pattern, path, dots).1
}

fn components(path: &str) -> impl Iterator<Item = &str> {
    path.split('/')
        .filter(|part| !part.is_empty())
        .skip_while(|part| *part == ".")
}

/// The reach, and whether the pattern can name the protected path itself.
fn compare(pattern: &str, protected: &str, dots: bool) -> (Reach, bool) {
    if pattern.starts_with('/') != protected.starts_with('/') {
        return (Reach::No, false);
    }
    let names: Vec<_> = components(protected).map(Name::new).collect();
    let mut prefixes = vec![false; names.len() + 1];
    prefixes[0] = true;
    let mut inside = names.is_empty();

    // Each cell says whether the pattern so far names that prefix of the protected path.
    for part in components(pattern) {
        if part == "**" {
            for (i, name) in names.iter().enumerate() {
                prefixes[i + 1] |= prefixes[i] && (dots || !name.text.starts_with('.'));
            }
        } else {
            let tokens = tokens(part);
            inside = inside
                && tokens
                    .iter()
                    .enumerate()
                    .all(|(i, token)| token.can_match(dots || i != 0));
            for (i, name) in names.iter().enumerate().rev() {
                prefixes[i + 1] = prefixes[i]
                    && (dots || !name.text.starts_with('.') || part.starts_with('.'))
                    && name.matches(&tokens);
            }
            prefixes[0] = false;
        }
        inside |= prefixes[names.len()];
        if !inside && !prefixes.iter().any(|&matched| matched) {
            return (Reach::No, false);
        }
    }

    let reach = if inside {
        Reach::Inside
    } else if prefixes.iter().any(|&matched| matched) {
        Reach::Above
    } else {
        Reach::No
    };
    (reach, prefixes[names.len()])
}

struct Name {
    text: String,
    offsets: Vec<usize>,
    boundary: Vec<bool>,
}

impl Name {
    fn new(name: &str) -> Self {
        let mut text = String::new();
        let mut offsets = vec![0];
        for c in name.chars() {
            push_folded(&mut text, c);
            offsets.push(text.len());
        }
        let mut boundary = vec![false; text.len() + 1];
        for &offset in &offsets {
            boundary[offset] = true;
        }
        Self {
            text,
            offsets,
            boundary,
        }
    }

    /// Keep character boundaries so a wildcard consumes a whole character even when it folds
    /// to several, while a literal run can match the full folded spelling.
    fn matches(&self, tokens: &[Token]) -> bool {
        if let [Token::Literal(literal)] = tokens {
            return self.text == *literal;
        }
        let len = self.text.len();
        let mut current = vec![false; len + 1];
        let mut next = vec![false; len + 1];
        current[0] = true;
        for token in tokens {
            next.fill(false);
            if matches!(token, Token::Star) {
                next[len] = current[len];
            }
            for pair in self.offsets.windows(2) {
                let (start, end) = (pair[0], pair[1]);
                match token {
                    Token::Star => {
                        next[start] |= current[start];
                        next[end] |= next[start];
                    }
                    Token::One if current[start] => next[end] = true,
                    Token::Class(class)
                        if current[start] && class.matches(&self.text[start..end]) =>
                    {
                        next[end] = true;
                    }
                    Token::Literal(text)
                        if current[start] && self.text[start..].starts_with(text) =>
                    {
                        let stop = start + text.len();
                        next[stop] |= self.boundary[stop];
                    }
                    _ => {}
                }
            }
            std::mem::swap(&mut current, &mut next);
        }
        current[len]
    }
}

enum Token {
    Literal(String),
    Star,
    One,
    Class(Class),
}

impl Token {
    fn can_match(&self, dots: bool) -> bool {
        match self {
            Self::Class(class) => class.can_match(dots),
            _ => true,
        }
    }
}

struct Class {
    negated: bool,
    any: bool,
    ranges: Vec<(String, String)>,
}

impl Class {
    fn matches(&self, c: &str) -> bool {
        self.negated
            != (self.any
                || self
                    .ranges
                    .iter()
                    .any(|(low, high)| low.as_str() <= c && c <= high.as_str()))
    }

    fn can_match(&self, dots: bool) -> bool {
        if self.any {
            return !self.negated;
        }
        self.negated
            || self
                .ranges
                .iter()
                .any(|(low, high)| low <= high && (dots || low != "." || high != "."))
    }
}

fn fold_char(c: char) -> String {
    folded(c.encode_utf8(&mut [0; 4]))
}

fn push_folded(text: &mut String, c: char) {
    if c.is_ascii() {
        text.push(c.to_ascii_lowercase());
    } else {
        text.push_str(&fold_char(c));
    }
}

fn tokens(part: &str) -> Vec<Token> {
    let chars: Vec<_> = part.chars().collect();
    let closes = class_closes(&chars);
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        i += 1;
        match c {
            '*' => tokens.push(Token::Star),
            '?' => tokens.push(Token::One),
            '[' => {
                let negated = matches!(chars.get(i), Some('!' | '^'));
                let start = i + usize::from(negated);
                let search = start + usize::from(chars.get(start) == Some(&']'));
                if let Some(end) = closes[search] {
                    tokens.push(Token::Class(parse_class(&chars[start..end], negated)));
                    i = end + 1;
                } else {
                    push_literal(&mut tokens, c);
                }
            }
            _ => push_literal(&mut tokens, c),
        }
    }
    tokens
}

fn push_literal(tokens: &mut Vec<Token>, c: char) {
    if let Some(Token::Literal(previous)) = tokens.last_mut() {
        push_folded(previous, c);
    } else {
        tokens.push(Token::Literal(fold_char(c)));
    }
}

/// Index closing brackets once so unmatched openings never rescan the rest of the component.
fn class_closes(chars: &[char]) -> Vec<Option<usize>> {
    let mut closes = vec![None; chars.len() + 1];
    for i in (0..chars.len()).rev() {
        closes[i] = match chars[i] {
            ']' => Some(i),
            _ => closes[i + named_class_len(&chars[i..]).unwrap_or(1)],
        };
    }
    closes
}

fn named_class_len(chars: &[char]) -> Option<usize> {
    let rest = chars.strip_prefix(&['[', ':'])?;
    let letters = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    (letters > 0 && rest[letters..].starts_with(&[':', ']'])).then_some(letters + 4)
}

fn parse_class(mut chars: &[char], negated: bool) -> Class {
    let mut class = Class {
        negated,
        any: false,
        ranges: Vec::new(),
    };
    while let Some((&c, rest)) = chars.split_first() {
        if named_class_len(chars).is_some() {
            class.any = true;
            return class;
        } else if let ['-', end, tail @ ..] = rest {
            if named_class_len(&rest[1..]).is_some() {
                class.any = true;
                return class;
            }
            class.ranges.push((fold_char(c), fold_char(*end)));
            chars = tail;
        } else {
            let value = fold_char(c);
            class.ranges.push((value.clone(), value));
            chars = rest;
        }
    }
    class
}

#[cfg(test)]
mod tests;
