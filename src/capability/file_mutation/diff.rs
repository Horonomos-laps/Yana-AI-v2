//! A line-by-line rendering for a person to read. It is never used to make the change.

/// Largest comparison table. Past it the changed middle part is shown as removed, then added:
/// still accurate, and the memory stays bounded.
const MAX_CELLS: usize = 4_000_000;

pub(super) fn line_diff(before: &str, after: &str) -> String {
    // Line endings are part of the comparison, or a change of only those would look like none.
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    let head = common(old.iter(), new.iter());
    let tail = common(old[head..].iter().rev(), new[head..].iter().rev());
    let (old_end, new_end) = (old.len() - tail, new.len() - tail);

    let mut out = String::new();
    old[..head].iter().for_each(|line| kept(&mut out, line));
    changed_part(&mut out, &old[head..old_end], &new[head..new_end]);
    old[old_end..].iter().for_each(|line| kept(&mut out, line));
    out
}

fn common<'a>(
    old: impl Iterator<Item = &'a &'a str>,
    new: impl Iterator<Item = &'a &'a str>,
) -> usize {
    old.zip(new).take_while(|(a, b)| a == b).count()
}

fn changed_part(out: &mut String, old: &[&str], new: &[&str]) {
    let (mut i, mut j) = (0, 0);
    if (old.len() + 1).saturating_mul(new.len() + 1) <= MAX_CELLS {
        let table = Table::new(old, new);
        while i < old.len() && j < new.len() {
            if old[i] == new[j] {
                kept(out, old[i]);
                i += 1;
                j += 1;
            } else if table.at(i + 1, j) >= table.at(i, j + 1) {
                changed(out, "- ", old[i]);
                i += 1;
            } else {
                changed(out, "+ ", new[j]);
                j += 1;
            }
        }
    }
    old[i..].iter().for_each(|line| changed(out, "- ", line));
    new[j..].iter().for_each(|line| changed(out, "+ ", line));
}

/// `at(i, j)`: how many lines `old[i..]` and `new[j..]` have in common, in order.
struct Table {
    width: usize,
    cells: Vec<u32>,
}

impl Table {
    fn new(old: &[&str], new: &[&str]) -> Self {
        let width = new.len() + 1;
        let cells = vec![0; (old.len() + 1) * width];
        let mut table = Self { width, cells };
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                table.cells[i * width + j] = if old[i] == new[j] {
                    table.at(i + 1, j + 1) + 1
                } else {
                    table.at(i + 1, j).max(table.at(i, j + 1))
                };
            }
        }
        table
    }

    fn at(&self, i: usize, j: usize) -> u32 {
        self.cells[i * self.width + j]
    }
}

fn kept(out: &mut String, line: &str) {
    out.push_str("  ");
    out.push_str(line.trim_end_matches(['\r', '\n']));
    out.push('\n');
}

/// A changed line shows a carriage return as `\r` and says when the final newline is missing.
fn changed(out: &mut String, sign: &str, line: &str) {
    out.push_str(sign);
    let body = line.strip_suffix('\n');
    out.push_str(&body.unwrap_or(line).replace('\r', "\\r"));
    out.push('\n');
    if body.is_none() {
        out.push_str("\\ No newline at end of file\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_removed_and_added_lines_are_shown_in_order() {
        assert_eq!(
            line_diff("a\nb\nc\nd\n", "a\nX\nc\nY\nd\n"),
            "  a\n- b\n+ X\n  c\n+ Y\n  d\n"
        );
        assert_eq!(line_diff("same\n", "same\n"), "  same\n");
        assert_eq!(line_diff("", ""), "");
    }

    #[test]
    fn repeated_lines_are_not_counted_twice() {
        assert_eq!(line_diff("a\na\n", "a\n"), "  a\n- a\n");
        assert_eq!(line_diff("a\n", "a\na\na\n"), "  a\n+ a\n+ a\n");
    }

    #[test]
    fn a_change_of_only_line_endings_is_visible() {
        assert_eq!(line_diff("a\r\n", "a\n"), "- a\\r\n+ a\n");
        assert_eq!(
            line_diff("a", "a\n"),
            "- a\n\\ No newline at end of file\n+ a\n"
        );
    }

    #[test]
    fn a_huge_rewrite_is_shown_whole_without_a_huge_table() {
        let old = "a\n".repeat(100_000);
        let new = "b\n".repeat(100_000);
        let diff = line_diff(&old, &new);
        assert_eq!(diff.matches("- a").count(), 100_000);
        assert_eq!(diff.matches("+ b").count(), 100_000);
    }
}
