//! Finding books and reading their pages from every supported format.

use crate::cbz::{self, MAX_ENTRY, Page};
use crate::{Context, Result, epub, pdf, util};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Pages and whatever metadata the source carried.
#[derive(Debug, Default)]
pub struct Book {
    pub pages: Vec<Page>,
    pub comic_info: Option<String>,
    pub title: Option<String>,
    pub writers: Vec<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Folder,
    Zip,
    /// Read through bsdtar (libarchive).
    Archive,
    Pdf,
    Epub,
}

fn file_kind(path: &Path) -> Option<Kind> {
    match util::ext(path).as_str() {
        "cbz" | "zip" => Some(Kind::Zip),
        "cbr" | "rar" | "cb7" | "7z" | "cbt" | "tar" => Some(Kind::Archive),
        "pdf" => Some(Kind::Pdf),
        "epub" => Some(Kind::Epub),
        _ => None,
    }
}

fn kind(path: &Path) -> Result<Kind> {
    if path.is_dir() {
        return Ok(Kind::Folder);
    }
    file_kind(path).ok_or_else(|| format!("{}: not a supported book format", path.display()).into())
}

/// Whether a file name is one `find_books` would treat as a book.
pub fn is_book_file(path: &Path) -> bool {
    file_kind(path).is_some()
}

/// Books in every input, in order.
pub fn find_all(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut books = Vec::new();
    for input in inputs {
        books.extend(find_books(input)?);
    }
    Ok(books)
}

/// A book file, a folder of images, or a folder holding books (searched recursively).
pub fn find_books(input: &Path) -> Result<Vec<PathBuf>> {
    fs::metadata(input).context(input.display())?;
    if !input.is_dir() {
        kind(input)?;
        return Ok(vec![input.to_path_buf()]);
    }
    let mut books = Vec::new();
    collect(input, &mut books)?;
    if books.is_empty() {
        return Err(format!("{}: no images or books found", input.display()).into());
    }
    Ok(books)
}

fn collect(dir: &Path, books: &mut Vec<PathBuf>) -> Result<()> {
    let entries = util::entries(dir)?;
    let images = entries.iter().filter(|p| p.is_file() && util::mime_from_ext(&util::name(p)).is_some()).count();
    let nested = entries.iter().any(|p| p.is_dir() || is_book_file(p));
    if images > 0 && !nested {
        books.push(dir.to_path_buf());
        return Ok(());
    }
    if images > 0 {
        warn!("{}: {images} images sit next to other books or folders and are skipped", dir.display());
    }
    for path in entries {
        if path.is_dir() {
            collect(&path, books)?;
        } else if is_book_file(&path) {
            books.push(path);
        }
    }
    Ok(())
}

/// Reads every page of a book. `dpi` applies to PDF pages that have to be rendered.
pub fn open(path: &Path, dpi: u32) -> Result<Book> {
    match kind(path)? {
        Kind::Folder => {
            let (pages, comic_info) = read_tree(path)?;
            Ok(Book { pages, comic_info, ..Book::default() })
        }
        Kind::Zip => {
            let (pages, comic_info) = cbz::read(path)?;
            Ok(Book { pages, comic_info, ..Book::default() })
        }
        Kind::Archive => {
            let tmp = TempDir::new()?;
            let archive = std::path::absolute(path)?;
            run(
                "bsdtar",
                [OsStr::new("-x"), OsStr::new("-f"), archive.as_os_str(), OsStr::new("-C"), tmp.path().as_os_str()],
                "install libarchive (apt install libarchive-tools)",
            )?;
            let (pages, comic_info) = read_tree(tmp.path())?;
            Ok(Book { pages, comic_info, ..Book::default() })
        }
        Kind::Pdf => Ok(Book { pages: pdf::read(path, dpi)?, ..Book::default() }),
        Kind::Epub => epub::read(path),
    }
}

/// Only the book's ComicInfo.xml, without reading its pages.
pub fn comic_info(path: &Path) -> Result<Option<String>> {
    match kind(path)? {
        Kind::Folder => {
            let found = util::entries(path)?.into_iter().find(|p| util::name(p).eq_ignore_ascii_case("ComicInfo.xml"));
            found.map(|p| Ok(String::from_utf8_lossy(&fs::read(p)?).into_owned())).transpose()
        }
        Kind::Zip => cbz::read_comic_info(path),
        Kind::Archive => {
            let archive = std::path::absolute(path)?;
            let args =
                [OsStr::new("-x"), OsStr::new("-O"), OsStr::new("-f"), archive.as_os_str(), "ComicInfo.xml".as_ref()];
            // bsdtar fails when the entry is missing.
            Ok(run("bsdtar", args, "install libarchive (apt install libarchive-tools)")
                .ok()
                .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
                .filter(|xml| !xml.trim().is_empty()))
        }
        Kind::Pdf | Kind::Epub => Ok(None),
    }
}

/// Image files under `root` in natural order of their relative paths, and the root ComicInfo.xml.
fn read_tree(root: &Path) -> Result<(Vec<Page>, Option<String>)> {
    let (mut pages, mut comic_info) = (Vec::new(), None);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).context(dir.display())? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            let rel = path.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
            if file_type.is_symlink() || cbz::skipped(&rel) {
                continue;
            }
            if file_type.is_dir() {
                stack.push(path);
            } else if dir == root && rel.eq_ignore_ascii_case("ComicInfo.xml") {
                comic_info = Some(String::from_utf8_lossy(&fs::read(&path)?).into_owned());
            } else if util::mime_from_ext(&rel).is_some() {
                if entry.metadata()?.len() > MAX_ENTRY {
                    return Err(format!("{rel}: larger than 256 MiB").into());
                }
                pages.push(Page { data: fs::read(&path)?, name: rel });
            }
        }
    }
    pages.sort_by(|a, b| util::natural_cmp(&a.name, &b.name));
    Ok((pages, comic_info))
}

/// Runs an external tool and fails with its stderr when it does.
pub fn run<'a>(program: &str, args: impl IntoIterator<Item = &'a OsStr>, install: &str) -> Result<Output> {
    let out = Command::new(program).args(args).output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{program} not found; {install}"),
        _ => format!("{program}: {e}"),
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{program}: {}", stderr.trim()).into());
    }
    Ok(out)
}

/// A scratch folder removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Result<TempDir> {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("cbz-tools-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).context(path.display())?;
        Ok(TempDir(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
