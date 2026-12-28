//! A file write or tool output is not necessarily a diff. Count only complete
//! unified hunks whose old and new lengths match the declared ranges.
pub fn counts(diff: &str) -> Option<(usize, usize)> {
    fn span(range: &str, side: char) -> Option<usize> {
        let token = range.strip_prefix(side)?;
        let (at, amount) = token.split_once(',').unwrap_or((token, "1"));
        at.parse::<usize>().ok()?;
        amount.parse().ok()
    }
    let mut hunk = false;
    let (mut old, mut new, mut added, mut removed) = (0usize, 0usize, 0usize, 0usize);
    for line in diff.lines() {
        if let Some(header) = line.strip_prefix("@@ ") {
            if old != 0 || new != 0 {
                return None;
            }
            let mut parts = header.split_ascii_whitespace();
            old = span(parts.next()?, '-')?;
            new = span(parts.next()?, '+')?;
            if parts.next()? != "@@" {
                return None;
            }
            hunk = true;
        } else if !hunk {
            if !line.is_empty()
                && ![
                    "--- ",
                    "+++ ",
                    "index ",
                    "diff --git ",
                    "new file mode ",
                    "deleted file mode ",
                ]
                .iter()
                .any(|prefix| line.starts_with(prefix))
            {
                return None;
            }
        } else if line.starts_with(' ') {
            old = old.checked_sub(1)?;
            new = new.checked_sub(1)?;
        } else if line.starts_with('+') {
            new = new.checked_sub(1)?;
            added += 1;
        } else if line.starts_with('-') {
            old = old.checked_sub(1)?;
            removed += 1;
        } else if line != "\\ No newline at end of file" {
            return None;
        }
    }
    (hunk && old == 0 && new == 0 && added + removed > 0).then_some((added, removed))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_hunks_have_totals() {
        assert_eq!(
            counts(
                "--- a\n+++ b\n@@ -1,2 +1,3 @@\n keep\n-old\n+first\n+second\n@@ -7 +8 @@ note\n-a\n+b\n"
            ),
            Some((3, 2))
        );
        assert_eq!(
            counts("@@ -0,0 +1 @@\n+++ a line beginning with plus"),
            Some((1, 0))
        );
        assert_eq!(counts("-old\n+new\n"), None);
        assert_eq!(counts("@@ -1,2 +1,2 @@\n-first\n+second\n"), None);
    }
}
