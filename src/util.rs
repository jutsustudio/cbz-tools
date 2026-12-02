//! Small helpers: sorting, names, chapter numbers, image sniffing, atomic writes.

use crate::{Context, Result};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

/// Natural, case-insensitive order: `p2.jpg` < `p10.jpg`; digit runs compare numerically.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let (start_i, start_j) = (i, j);
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let (run_a, run_b) = (&ab[start_i..i], &bb[start_j..j]);
            let zeros_a = run_a.iter().take_while(|b| **b == b'0').count();
            let zeros_b = run_b.iter().take_while(|b| **b == b'0').count();
            let (num_a, num_b) = (&run_a[zeros_a..], &run_b[zeros_b..]);
            let by_value = num_a.len().cmp(&num_b.len()).then_with(|| num_a.cmp(num_b));
            if by_value != Ordering::Equal {
                return by_value;
            }
            let by_zeros = zeros_a.cmp(&zeros_b);
            if by_zeros != Ordering::Equal {
                return by_zeros;
            }
        } else {
            let char_a = a[i..].chars().next().unwrap();
            let char_b = b[j..].chars().next().unwrap();
            let by_char = char_a.to_lowercase().cmp(char_b.to_lowercase());
            if by_char != Ordering::Equal {
                return by_char;
            }
            i += char_a.len_utf8();
            j += char_b.len_utf8();
        }
    }
    a.cmp(b)
}

/// First decimal number in a file stem, the way tanaki reads it: `0010.5` -> 10.5.
pub fn number_from_name(stem: &str) -> Option<f32> {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            return stem[start..i].parse::<f32>().ok();
        }
        i += 1;
    }
    None
}

/// Chapter number as text without a trailing `.0`: 10.0 -> `10`, 10.5 -> `10.5`.
pub fn number_string(n: f32) -> String {
    if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") }
}

/// Image MIME type from a file name's extension, or None for non-images.
pub fn mime_from_ext(name: &str) -> Option<&'static str> {
    const IMAGE_EXTENSIONS: [(&str, &str); 7] = [
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("png", "image/png"),
        ("webp", "image/webp"),
        ("gif", "image/gif"),
        ("avif", "image/avif"),
        ("jxl", "image/jxl"),
    ];
    let (_, ext) = name.rsplit_once('.')?;
    IMAGE_EXTENSIONS.iter().find_map(|(suffix, mime)| ext.eq_ignore_ascii_case(suffix).then_some(*mime))
}

/// Image extension from the file's magic bytes; None for anything tanaki would not serve.
pub fn sniff(data: &[u8]) -> Option<&'static str> {
    let at = |i: usize, magic: &[u8]| data.get(i..i + magic.len()) == Some(magic);
    if at(0, b"\xFF\xD8\xFF") {
        Some("jpg")
    } else if at(0, b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Some("webp")
    } else if at(0, b"GIF8") {
        Some("gif")
    } else if at(4, b"ftypavif") || at(4, b"ftypavis") {
        Some("avif")
    } else if at(0, b"\xFF\x0A") || at(0, b"\0\0\0\x0CJXL \r\n\x87\n") {
        Some("jxl")
    } else {
        None
    }
}

/// Folder name for a series title: no path or reserved characters, at most 200 bytes.
pub fn folder_name(title: &str) -> String {
    let mapped: String =
        title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let mut out = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    // 200 bytes leaves room for the chapter file name within the common 255-byte limit.
    while out.len() > 200 {
        out.pop();
    }
    let out = out.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    if out.is_empty() { "untitled".into() } else { out.into() }
}

/// `7` -> `0007.cbz`, `10.5` -> `0010.5.cbz`: names that sort and that tanaki reads the number from.
pub fn chapter_file_name(n: f32) -> String {
    let text = number_string(n);
    let (int, frac) = text.split_once('.').map_or((text.as_str(), String::new()), |(i, f)| (i, format!(".{f}")));
    format!("{int:0>4}{frac}.cbz")
}

/// What a book's file name says about it.
#[derive(Debug, Default, PartialEq)]
pub struct NameParts {
    /// Text before the first number, cleaned up; None when the name starts with a number.
    pub series: Option<String>,
    pub number: Option<f32>,
    pub volume: Option<f32>,
}

// Longer words first: `chapter` must win over `c`.
const CHAPTER_WORDS: [&str; 9] = ["chapter", "episode", "chap", "глава", "ep", "ch", "гл", "c", "#"];
const VOLUME_WORDS: [&str; 6] = ["volume", "vol", "том", "v", "т", "t"];

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Chapter,
    Volume,
    Bare,
}

/// Reads series, chapter and volume from names like `Neon Koi v02 c012.5 [Group]`.
/// A chapter keyword wins (`ch`, `глава`, `#`); then the first number after a volume; then
/// the volume alone (a volume book); then the first number. Bracketed text is skipped.
pub fn parse_name(stem: &str) -> NameParts {
    let chars: Vec<char> = stem.chars().collect();
    // One lowercase char per source char keeps indexes aligned with `chars`.
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut tokens: Vec<(Kind, f32, usize)> = Vec::new();
    let mut i = 0;
    while i < lower.len() {
        let close = match lower[i] {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            _ => None,
        };
        if let Some(close) = close {
            i = lower[i..].iter().position(|c| *c == close).map_or(lower.len(), |p| i + p + 1);
            continue;
        }
        // Numbers and keywords start a word: `S2` and `Koi2` are not chapter 2.
        if i > 0 && lower[i - 1].is_alphanumeric() {
            i += 1;
            continue;
        }
        if let Some((value, end)) = number_at(&lower, i) {
            if lower.get(end).is_none_or(|c| !c.is_alphabetic()) {
                tokens.push((Kind::Bare, value, i));
            }
            i = end;
            continue;
        }
        let words =
            CHAPTER_WORDS.iter().map(|w| (Kind::Chapter, *w)).chain(VOLUME_WORDS.iter().map(|w| (Kind::Volume, *w)));
        let found = words.into_iter().find_map(|(kind, word)| {
            let word: Vec<char> = word.chars().collect();
            if !lower[i..].starts_with(&word) {
                return None;
            }
            let mut j = i + word.len();
            while j < lower.len() && matches!(lower[j], '.' | ' ' | '-' | '_') {
                j += 1;
            }
            number_at(&lower, j).map(|(value, end)| (kind, value, end))
        });
        match found {
            Some((kind, value, end)) => {
                tokens.push((kind, value, i));
                i = end;
            }
            None => i += 1,
        }
    }
    let first = |kind: Kind| tokens.iter().find(|t| t.0 == kind);
    let volume = first(Kind::Volume);
    let after_volume = volume.and_then(|v| tokens.iter().find(|t| t.0 == Kind::Bare && t.2 > v.2));
    let number = first(Kind::Chapter).or(after_volume).or(volume).or(first(Kind::Bare)).map(|t| t.1);
    let end = tokens.first().map_or(chars.len(), |t| t.2);
    NameParts { series: clean_series(&chars[..end]), number, volume: volume.map(|v| v.1) }
}

/// `12` or `12.5` starting at `i`.
fn number_at(chars: &[char], i: usize) -> Option<(f32, usize)> {
    let digits = |from: usize| chars[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int = digits(i);
    if int == 0 {
        return None;
    }
    let mut end = i + int;
    if end + 1 < chars.len() && chars[end] == '.' && chars[end + 1].is_ascii_digit() {
        end += 1 + digits(end + 1);
    }
    let text: String = chars[i..end].iter().collect();
    text.parse().ok().map(|n| (n, end))
}

fn clean_series(chars: &[char]) -> Option<String> {
    let mut text = String::new();
    let mut depth = 0i32;
    for c in chars {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            c if depth == 0 => text.push(*c),
            _ => {}
        }
    }
    if !text.contains(' ') {
        text = text.replace('_', " ");
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_matches(|c: char| " -_.#~:,".contains(c));
    (!text.is_empty()).then(|| text.to_string())
}

/// The rest of `stem` after a leading `series` (case-insensitive, `_` equals space).
pub fn strip_series<'a>(stem: &'a str, series: &str) -> Option<&'a str> {
    let norm = |c: char| if c == '_' { ' ' } else { c.to_lowercase().next().unwrap_or(c) };
    let mut rest = stem.char_indices();
    for want in series.chars() {
        let (_, have) = rest.next()?;
        if norm(have) != norm(want) {
            return None;
        }
    }
    let tail = &stem[rest.next().map_or(stem.len(), |(i, _)| i)..];
    // Series `Room 13` must not match `Room 135`.
    let word_end =
        tail.is_empty() || !tail.starts_with(char::is_alphanumeric) || !series.ends_with(char::is_alphanumeric);
    word_end.then_some(tail)
}

/// Writes `path` through `.name.part` and a rename, so readers never see half a file.
pub fn atomic_write(path: &Path, write: impl FnOnce(File) -> Result<()>) -> Result<()> {
    let name = path.file_name().ok_or("path has no file name")?.to_string_lossy();
    let part = path.with_file_name(format!(".{name}.part"));
    let result = File::create(&part).map_err(Into::into).and_then(write).and_then(|()| Ok(fs::rename(&part, path)?));
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

/// Hidden files and leftovers that tanaki skips.
pub fn ignored(name: &str) -> bool {
    name.starts_with('.') || name.to_lowercase().ends_with(".part") || name == "lost+found"
}

/// A folder's entries in natural order, without the ones tanaki skips.
pub fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).context(dir.display())? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !ignored(&name) && name != "__MACOSX" {
            paths.push(entry.path());
        }
    }
    paths.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    Ok(paths)
}

/// File name as text, for messages and name parsing.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// File name without its extension.
pub fn stem(path: &Path) -> String {
    path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Lowercase extension, empty when there is none.
pub fn ext(path: &Path) -> String {
    path.extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_cmp_orders_numbers() {
        assert_eq!(natural_cmp("p2.jpg", "p10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("a1", "a01"), Ordering::Less);
        assert_eq!(natural_cmp("Page_9", "page_10"), Ordering::Less);
        assert_eq!(natural_cmp("Ёж 2", "Ёж 10"), Ordering::Less);
        assert_eq!(natural_cmp("same", "same"), Ordering::Equal);
        let longer = format!("1{}", "0".repeat(40));
        assert_eq!(natural_cmp(&"9".repeat(40), &longer), Ordering::Less);
    }

    #[test]
    fn number_from_name_finds_first_number() {
        assert_eq!(number_from_name("0010.5"), Some(10.5));
        assert_eq!(number_from_name("Chapter 12 - x"), Some(12.0));
        assert_eq!(number_from_name("abc"), None);
        assert_eq!(number_from_name("12."), Some(12.0));
    }

    #[test]
    fn number_string_drops_trailing_zero() {
        assert_eq!(number_string(10.0), "10");
        assert_eq!(number_string(10.5), "10.5");
    }

    #[test]
    fn mime_from_ext_maps_images() {
        assert_eq!(mime_from_ext("a.JPG"), Some("image/jpeg"));
        assert_eq!(mime_from_ext("a.jxl"), Some("image/jxl"));
        assert_eq!(mime_from_ext("a.txt"), None);
        assert_eq!(mime_from_ext("noext"), None);
    }

    #[test]
    fn sniff_reads_magic_bytes() {
        assert_eq!(sniff(b"\xFF\xD8\xFF\xE0rest"), Some("jpg"));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff(b"GIF89a"), Some("gif"));
        assert_eq!(sniff(b"\0\0\0\x1cftypavif"), Some("avif"));
        assert_eq!(sniff(b"\xFF\x0A\0"), Some("jxl"));
        assert_eq!(sniff(b"\0\0\0\x0CJXL \r\n\x87\n"), Some("jxl"));
        assert_eq!(sniff(b"<html>"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn folder_name_is_safe() {
        assert_eq!(folder_name("Neon Koi"), "Neon Koi");
        assert_eq!(folder_name(" a/b:c*?  d. "), "a b c d");
        assert_eq!(folder_name("..hidden"), "hidden");
        assert_eq!(folder_name("..."), "untitled");
        assert!(folder_name(&"ё".repeat(300)).len() <= 200);
    }

    #[test]
    fn chapter_file_name_pads_integer_part() {
        assert_eq!(chapter_file_name(7.0), "0007.cbz");
        assert_eq!(chapter_file_name(10.5), "0010.5.cbz");
        assert_eq!(chapter_file_name(12345.0), "12345.cbz");
    }

    fn parts(series: Option<&str>, number: Option<f32>, volume: Option<f32>) -> NameParts {
        NameParts { series: series.map(Into::into), number, volume }
    }

    #[test]
    fn parse_name_reads_common_layouts() {
        let cases = [
            ("Neon Koi - Chapter 12", parts(Some("Neon Koi"), Some(12.0), None)),
            ("Neon Koi v02 c012.5 [Group]", parts(Some("Neon Koi"), Some(12.5), Some(2.0))),
            ("Neon Koi Vol. 3 Ch. 20", parts(Some("Neon Koi"), Some(20.0), Some(3.0))),
            ("Neon Koi v03 021", parts(Some("Neon Koi"), Some(21.0), Some(3.0))),
            ("Neon Koi Vol.04", parts(Some("Neon Koi"), Some(4.0), Some(4.0))),
            ("Neon_Koi_c007", parts(Some("Neon Koi"), Some(7.0), None)),
            ("[Group] Neon Koi (2019) 015", parts(Some("Neon Koi"), Some(15.0), None)),
            ("Неон Кои Том 2 Глава 9", parts(Some("Неон Кои"), Some(9.0), Some(2.0))),
            ("Neon Koi #31", parts(Some("Neon Koi"), Some(31.0), None)),
            ("Neon Koi Ep.8", parts(Some("Neon Koi"), Some(8.0), None)),
            ("Neon Koi S2 05", parts(Some("Neon Koi S2"), Some(5.0), None)),
            ("Neon Koi 2nd Run 3", parts(Some("Neon Koi 2nd Run"), Some(3.0), None)),
            ("Chronicles 5", parts(Some("Chronicles"), Some(5.0), None)),
            ("0010.5", parts(None, Some(10.5), None)),
            ("Chapter 5", parts(None, Some(5.0), None)),
            ("Neon Koi", parts(Some("Neon Koi"), None, None)),
        ];
        for (name, want) in cases {
            assert_eq!(parse_name(name), want, "{name}");
        }
    }

    #[test]
    fn strip_series_matches_whole_prefix() {
        assert_eq!(strip_series("Neon Koi - 012", "neon koi"), Some(" - 012"));
        assert_eq!(strip_series("Neon_Koi_012", "Neon Koi"), Some("_012"));
        assert_eq!(strip_series("Room 13 005", "Room 13"), Some(" 005"));
        assert_eq!(strip_series("Room 135", "Room 13"), None);
        assert_eq!(strip_series("Neon", "Neon Koi"), None);
        assert_eq!(strip_series("Neon Koi", "Neon Koi"), Some(""));
    }
}
