//! Text offsets: minimal edits, and byte and UTF-16 positions (the browser counts in UTF-16).

pub(crate) use diotypst::textarea::{byte_index, utf16_index};

/// The smallest single edit turning `old` into `new`: the byte range of `old` to replace and
/// its replacement. Keeps edits local, so Typst reparses (and re-lays out) only what changed.
pub(crate) fn diff(old: &str, new: &str) -> (std::ops::Range<usize>, String) {
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((i, _), _)| i);
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    (
        prefix..old.len() - suffix,
        new[prefix..new.len() - suffix].to_owned(),
    )
}

/// A selection endpoint follows the same text across a host replacement.
pub(crate) fn translate(byte: usize, range: &std::ops::Range<usize>, inserted: usize) -> usize {
    if byte < range.start {
        byte
    } else {
        range.start + inserted + byte.saturating_sub(range.end)
    }
}

/// Translate a queued keystroke past a concurrent host replacement. Don't
/// delete the new host text if a local deletion overlaps it.
pub(crate) fn rebase(
    old: &str,
    current: &str,
    local: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
    let (host, inserted) = diff(old, current);
    if local.start < host.start {
        return local.start..local.end.min(host.start);
    }
    let shift = |i| translate(i, &host, inserted.len());
    shift(local.start)..shift(local.end)
}

/// The textarea exposes both CRLF and CR as one LF. Keep each displayed character's
/// original byte index so edits and selections use the same coordinate system.
fn textarea_chars(text: &str) -> impl Iterator<Item = (usize, char)> {
    text.char_indices().filter_map(|(i, c)| match c {
        '\n' if text[..i].ends_with('\r') => None,
        '\r' => Some((i, '\n')),
        _ => Some((i, c)),
    })
}

/// Apply only the changed part of the browser value to the original file, preserving
/// even mixed line endings. New lines follow the file's first line ending.
pub(crate) fn textarea_input(old: &str, value: String) -> String {
    let Some((before, after)) = old.split_once('\r') else {
        return value;
    };
    let displayed: String = textarea_chars(old).map(|(_, c)| c).collect();
    let (range, mut replacement) = diff(&displayed, &value);
    let start = source_byte(old, range.start);
    let end = source_byte(old, range.end);
    if replacement.contains('\n') && !before.contains('\n') {
        let ending = if after.starts_with('\n') {
            "\r\n"
        } else {
            "\r"
        };
        replacement = replacement.replace('\n', ending);
    }
    let mut source = old.to_owned();
    source.replace_range(start..end, &replacement);
    source
}

// The diff is in displayed UTF-8 bytes, not DOM selection units.
fn source_byte(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (i, c) in textarea_chars(text) {
        if units >= offset {
            return i;
        }
        units += c.len_utf8();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(old: &str, new: &str) -> String {
        let (range, replacement) = diff(old, new);
        let mut s = old.to_owned();
        s.replace_range(range, &replacement);
        s
    }

    #[test]
    fn diff_finds_minimal_edits() {
        assert_eq!(
            diff("hello world", "hello brave world"),
            (6..6, "brave ".into())
        );
        assert_eq!(diff("abc", "ac"), (1..2, String::new()));
        assert_eq!(diff("aaa", "aaaa"), (3..3, "a".into()));
        assert_eq!(diff("", "x"), (0..0, "x".into()));
        assert_eq!(diff("x", ""), (0..1, String::new()));
        for (old, new) in [
            ("héllo", "hállo"),
            ("日本語", "日語"),
            ("a😀b", "a😁b"),
            ("éé", "é"),
            ("abc", "abc"),
        ] {
            assert_eq!(apply(old, new), new, "{old} -> {new}");
        }
    }

    #[test]
    fn diff_replaces_characters_of_different_byte_lengths() {
        assert_eq!(diff("这", "A"), (0..3, "A".into()));
        assert_eq!(diff("A", "这"), (0..1, "这".into()));
    }

    #[test]
    fn diff_preserves_mixed_utf8_suffix() {
        assert_eq!(diff("前这x😀尾", "前Ax😀尾"), (3..6, "A".into()));
        assert_eq!(diff("前Ax😀尾", "前这x😀尾"), (3..4, "这".into()));
    }

    #[test]
    fn index_conversions_round_trip() {
        let text = "a😀é\nb";
        for (byte, _) in text.char_indices() {
            assert_eq!(byte_index(text, utf16_index(text, byte)), byte);
        }
    }

    #[test]
    fn textarea_edits_preserve_unaffected_line_endings() {
        let old = "😀\r\nAuthor Name\r\né\n尾\r";
        assert_eq!(
            textarea_input(old, "😀\nNew Author\né\n尾\n".into()),
            old.replace("Author Name", "New Author")
        );
        assert_eq!(
            textarea_input(old, "😀\nAuthor\nName\né\n尾\n".into()),
            old.replace(' ', "\r\n")
        );
        assert_eq!(
            textarea_input(old, "😀\nAuthor Nameé\n尾\n".into()),
            old.replace("Name\r\n", "Name")
        );
    }

    #[test]
    fn textarea_positions_count_crlf_once() {
        let text = "😀\r\né\n尾\r";
        for (byte, utf16) in [(0, 0), (4, 2), (6, 3), (8, 4), (9, 5), (12, 6), (13, 7)] {
            assert_eq!(utf16_index(text, byte), utf16);
            assert_eq!(byte_index(text, utf16), byte);
        }
    }
}
