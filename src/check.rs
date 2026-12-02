//! `check`: reports what tanaki would reject, skip or read differently in a library.

use crate::series::COVERS;
use crate::{Context, Result, cbz, input, meta, util};
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use zip::{CompressionMethod, ZipArchive};

/// Enough of a page to sniff its type and read its size.
const HEAD: u64 = 256 << 10;
/// tanaki ignores a larger ComicInfo.xml.
const MAX_COMIC_INFO: u64 = 1 << 20;
const DIRECTIONS: [&str; 4] = ["LEFT_TO_RIGHT", "RIGHT_TO_LEFT", "VERTICAL", "WEBTOON"];

#[derive(clap::Args, Debug)]
pub struct Args {
    /// A library folder (series folders inside) or one series folder
    pub path: PathBuf,
}

#[derive(Default)]
struct Report {
    errors: usize,
    warnings: usize,
}

impl Report {
    fn error(&mut self, at: &str, msg: impl Display) {
        println!("error: {at}: {msg}");
        self.errors += 1;
    }

    fn warning(&mut self, at: &str, msg: impl Display) {
        println!("warning: {at}: {msg}");
        self.warnings += 1;
    }

    fn note(&self, at: &str, msg: impl Display) {
        println!("note: {at}: {msg}");
    }
}

pub fn run(args: Args) -> Result<()> {
    let root = &args.path;
    if !root.is_dir() {
        return Err(format!("{}: not a folder", root.display()).into());
    }
    let direct = util::entries(root)?;
    let is_series = direct
        .iter()
        .any(|p| p.is_file() && (util::name(p).eq_ignore_ascii_case("series.json") || util::ext(p) == "cbz"));
    let series: Vec<PathBuf> = match is_series {
        true => vec![root.clone()],
        false => direct.into_iter().filter(|p| p.is_dir()).collect(),
    };
    if series.is_empty() {
        return Err(format!("{}: no series folders or .cbz files", root.display()).into());
    }
    let mut report = Report::default();
    let mut books = 0;
    for dir in &series {
        books += check_series(dir, &mut report)?;
    }
    println!("{} series, {books} books: {} errors, {} warnings", series.len(), report.errors, report.warnings);
    match report.errors {
        0 => Ok(()),
        n => Err(format!("{n} errors found").into()),
    }
}

/// Checks a series folder the way tanaki scans it; returns the number of books.
fn check_series(dir: &Path, report: &mut Report) -> Result<usize> {
    let series = util::name(dir);
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).context(dir.display())? {
        entries.push(entry?.path());
    }
    entries.sort_by(|a, b| util::natural_cmp(&util::name(a), &util::name(b)));

    let (mut books, mut covers) = (Vec::new(), Vec::new());
    for path in entries {
        let name = util::name(&path);
        let at = format!("{series}/{name}");
        if name.to_lowercase().ends_with(".part") {
            report.note(&at, "unfinished write; tanaki skips it");
            continue;
        }
        if util::ignored(&name) || name == "__MACOSX" {
            continue;
        }
        if path.is_dir() {
            report.note(&at, "folders inside a series are not read; move its books up");
        } else if !path.is_file() {
            continue;
        } else if util::ext(&path) == "cbz" {
            books.push(path);
        } else if name.eq_ignore_ascii_case("series.json") {
            check_series_json(&path, &at, report);
        } else if COVERS.contains(&name.to_lowercase().as_str()) {
            covers.push(name);
        } else if input::is_book_file(&path) {
            report.note(&at, "tanaki reads only .cbz; convert it with `cbz-tools pack`");
        }
    }
    if covers.len() > 1 {
        let msg = format!("{} cover files ({}); tanaki picks one at random, keep one", covers.len(), covers.join(", "));
        report.warning(&series, msg);
    }
    if books.is_empty() {
        report.warning(&series, "no .cbz books");
        return Ok(0);
    }

    let mut numbers = Vec::new();
    for book in &books {
        let at = format!("{series}/{}", util::name(book));
        if let Some(n) = check_book(book, &at, report) {
            numbers.push((n, at));
        }
    }
    numbers.sort_by(|a, b| a.0.total_cmp(&b.0));
    for pair in numbers.windows(2) {
        if pair[0].0 == pair[1].0 {
            report
                .warning(&pair[1].1, format!("chapter {} again, as in {}", util::number_string(pair[0].0), pair[0].1));
        }
    }
    let mut whole: Vec<i64> = numbers.iter().filter(|n| n.0.fract() == 0.0).map(|n| n.0 as i64).collect();
    whole.dedup();
    let gaps: Vec<String> = whole
        .windows(2)
        .filter(|w| w[1] - w[0] > 1)
        .map(|w| match w[1] - w[0] {
            2 => (w[0] + 1).to_string(),
            _ => format!("{}-{}", w[0] + 1, w[1] - 1),
        })
        .collect();
    if !gaps.is_empty() {
        report.note(&series, format!("missing chapters {}", gaps.join(", ")));
    }
    Ok(books.len())
}

fn check_series_json(path: &Path, at: &str, report: &mut Report) {
    let parsed = fs::read(path).map_err(|e| e.to_string()).and_then(|bytes| meta::parse_series_json(&bytes));
    let json = match parsed {
        Ok(json) => json,
        Err(e) => return report.error(at, e),
    };
    if let Some(status) = &json.status
        && !["ongoing", "completed", "hiatus", "cancelled"].contains(&status.to_lowercase().as_str())
    {
        report.warning(at, format!("status `{status}` reads as ongoing"));
    }
    if let Some(kind) = &json.kind
        && !["manga", "manhwa", "manhua", "comic"].contains(&kind.to_lowercase().as_str())
    {
        report.warning(at, format!("type `{kind}` is ignored; use manga, manhwa, manhua or comic"));
    }
    if let Some(direction) = &json.reading_direction
        && !DIRECTIONS.contains(&direction.as_str())
    {
        report.warning(at, format!("readingDirection `{direction}` is ignored; use {}", DIRECTIONS.join(", ")));
    }
    if let Some(mode) = &json.reading_mode
        && !["paged", "webtoon"].contains(&mode.as_str())
    {
        report.warning(at, format!("readingMode `{mode}` is ignored; use paged or webtoon"));
    }
}

/// Checks one CBZ the way tanaki reads it; returns its chapter number.
fn check_book(path: &Path, at: &str, report: &mut Report) -> Option<f32> {
    let opened = File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|file| ZipArchive::new(BufReader::new(file)).map_err(|e| e.to_string()));
    let mut zip = match opened {
        Ok(zip) => zip,
        Err(e) => {
            report.error(at, format!("cannot open as ZIP: {e}"));
            return None;
        }
    };

    let (mut pages, mut info, mut deflated, mut unreadable) = (Vec::new(), None, 0, 0);
    for i in 0..zip.len() {
        let entry = match zip.by_index_raw(i) {
            Ok(entry) => entry,
            Err(e) => {
                report.error(at, e);
                return None;
            }
        };
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            report.error(at, format!("entry {i} has a name that is not UTF-8"));
            return None;
        };
        if entry.is_dir() || cbz::skipped(&name) {
            continue;
        }
        if name.eq_ignore_ascii_case("ComicInfo.xml") {
            info = Some((i, entry.size()));
            continue;
        }
        if util::mime_from_ext(&name).is_none() {
            continue;
        }
        if entry.encrypted() {
            report.error(at, format!("{name}: encrypted; tanaki cannot read the book"));
            unreadable += 1;
            continue;
        }
        match entry.compression() {
            CompressionMethod::Stored => {}
            CompressionMethod::Deflated => deflated += 1,
            other => {
                report.error(at, format!("{name}: {other:?} compression; tanaki reads only stored or deflated pages"));
                unreadable += 1;
                continue;
            }
        }
        pages.push((name, i));
    }
    if pages.is_empty() && unreadable == 0 {
        report.error(at, "no image pages");
    }
    if deflated > 0 {
        report.warning(
            at,
            format!("{deflated} pages are deflated, so tanaki inflates them on every read; repack with `cbz-tools pack --overwrite`"),
        );
    }

    pages.sort_by(|a, b| util::natural_cmp(&a.0, &b.0));
    let mut dims = Vec::with_capacity(pages.len());
    for (name, i) in &pages {
        let mut head = Vec::new();
        let read = zip
            .by_index(*i)
            .map_err(|e| e.to_string())
            .and_then(|entry| entry.take(HEAD).read_to_end(&mut head).map_err(|e| e.to_string()));
        if let Err(e) = read {
            report.error(at, format!("{name}: {e}"));
            dims.push(None);
            continue;
        }
        let ext = match util::ext(Path::new(name.as_str())) {
            ext if ext == "jpeg" => "jpg".to_string(),
            ext => ext,
        };
        match util::sniff(&head) {
            None => report.error(at, format!("{name}: not an image tanaki can serve")),
            Some(kind) if kind != ext => {
                report.warning(at, format!("{name}: {kind} data under a .{ext} name, served with the wrong type"))
            }
            Some(_) => {}
        }
        let size = imagesize::blob_size(&head).ok().map(|s| (s.width as u32, s.height as u32));
        if size.is_none() {
            report.warning(at, format!("{name}: cannot read the image size"));
        }
        dims.push(size);
    }

    let info = match info {
        None => None,
        Some((_, size)) if size > MAX_COMIC_INFO => {
            report.warning(at, "ComicInfo.xml is over 1 MiB; tanaki ignores it");
            None
        }
        Some((i, _)) => {
            let mut xml = Vec::new();
            let read = zip
                .by_index(i)
                .map_err(|e| e.to_string())
                .and_then(|entry| entry.take(MAX_COMIC_INFO).read_to_end(&mut xml).map_err(|e| e.to_string()));
            match read {
                Err(e) => {
                    report.error(at, format!("ComicInfo.xml: {e}"));
                    None
                }
                Ok(_) => {
                    let parsed = meta::parse_comic_info(&String::from_utf8_lossy(&xml));
                    if parsed.is_none() {
                        report.warning(at, "ComicInfo.xml does not parse; tanaki ignores it");
                    }
                    parsed
                }
            }
        }
    };
    if let Some(info) = &info {
        if let Some(count) = info.page_count
            && count as usize != pages.len()
        {
            report.warning(at, format!("PageCount says {count}, the book has {} pages", pages.len()));
        }
        if !info.pages.is_empty() && info.pages.len() != pages.len() {
            report.warning(at, format!("<Pages> lists {}, the book has {} pages", info.pages.len(), pages.len()));
        }
        let wrong = info
            .pages
            .iter()
            .filter(|p| match dims.get(p.image as usize).copied().flatten() {
                Some((w, h)) => p.width.is_some_and(|pw| pw != w) || p.height.is_some_and(|ph| ph != h),
                None => false,
            })
            .count();
        if wrong > 0 {
            report.warning(
                at,
                format!("{wrong} <Page> sizes differ from the images; repack with `cbz-tools pack --overwrite`"),
            );
        }
    }

    let number = info
        .as_ref()
        .and_then(|i| i.number.as_deref())
        .and_then(|n| n.parse::<f32>().ok())
        .or_else(|| util::number_from_name(&util::stem(path)))
        .filter(|n| n.is_finite());
    if number.is_none() {
        report.warning(at, "no chapter number in ComicInfo or the file name");
    }
    number
}
