//! `organize`: copies books into a library as `<Series>/0001.cbz`, the layout tanaki scans.
//! Sources are never changed or deleted.

use crate::fields::{Fields, Manga};
use crate::{Context, Result, input, meta, pack, util};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Books in any format `pack` reads, or folders holding them
    #[arg(required = true)]
    pub inputs: Vec<PathBuf>,
    /// Library folder; series folders are created inside it
    #[arg(short, long)]
    pub library: PathBuf,
    /// Series for every book, instead of reading it from ComicInfo, file or folder names
    #[arg(long)]
    pub series: Option<String>,
    /// Language code written to every book, such as en or ja
    #[arg(long)]
    pub language: Option<String>,
    /// Manga flag written to every book: rtl means read right to left
    #[arg(long, value_enum)]
    pub manga: Option<Manga>,
    /// Print where each book would go without writing anything
    #[arg(long)]
    pub dry_run: bool,
    /// Resolution for PDF pages that have to be rendered
    #[arg(long, default_value_t = 200)]
    pub dpi: u32,
}

#[derive(Debug, PartialEq)]
struct Plan {
    series: String,
    number: f32,
    volume: Option<u32>,
}

pub fn run(args: Args) -> Result<()> {
    let (mut placed, mut taken, mut failed, mut total) = (Vec::new(), HashSet::new(), 0, 0);
    for input in &args.inputs {
        for book in input::find_books(input)? {
            total += 1;
            let info = input::comic_info(&book).map(|xml| xml.and_then(|xml| meta::parse_comic_info(&xml)));
            let plan = info.and_then(|info| plan(&book, book != *input, info, args.series.as_deref()));
            let plan = match plan {
                Ok(plan) => plan,
                Err(e) => {
                    eprintln!("error: {}: {e}", book.display());
                    failed += 1;
                    continue;
                }
            };
            let dest = args.library.join(util::folder_name(&plan.series)).join(util::chapter_file_name(plan.number));
            if !taken.insert(dest.clone()) {
                warn!("{}: another book in this run is also {}; skipped", book.display(), dest.display());
            } else if dest.exists() {
                warn!("{}: {} exists; skipped", book.display(), dest.display());
            } else {
                placed.push((book, plan, dest));
            }
        }
    }
    for (book, plan, dest) in &placed {
        if args.dry_run {
            println!("{} -> {}", book.display(), dest.display());
            continue;
        }
        match place(book, plan, dest, &args) {
            Ok(pages) => println!("{} -> {} ({pages} pages)", book.display(), dest.display()),
            Err(e) => {
                eprintln!("error: {}: {e}", book.display());
                failed += 1;
            }
        }
    }
    crate::finish(failed, total)
}

/// Series, number and volume, from flags first, then ComicInfo, then the file and folder names.
fn plan(book: &Path, from_folder: bool, info: Option<meta::ComicInfo>, series: Option<&str>) -> Result<Plan> {
    let info = info.unwrap_or_default();
    // Folders keep dots in their names: `Ch. 5` is not `Ch` with extension ` 5`.
    let stem = if book.is_dir() { util::name(book) } else { util::stem(book) };
    let parent = book.parent().map(util::name).filter(|p| !p.is_empty());
    let series = series
        .map(str::to_string)
        .or(info.series)
        .or_else(|| parent.clone().filter(|p| util::strip_series(&stem, p).is_some()))
        .or_else(|| util::parse_name(&stem).series)
        .or(parent.filter(|_| from_folder))
        .ok_or("cannot tell the series from ComicInfo or the name; pass --series")?;
    let parts = util::parse_name(util::strip_series(&stem, &series).unwrap_or(&stem));
    let number = info
        .number
        .and_then(|n| n.parse::<f32>().ok())
        .filter(|n| n.is_finite() && *n >= 0.0)
        .or(parts.number)
        .ok_or("no chapter number in ComicInfo or the name; set one with `cbz-tools pack --number`")?;
    let volume =
        info.volume.and_then(|v| u32::try_from(v).ok()).or(parts.volume.filter(|v| v.fract() == 0.0).map(|v| v as u32));
    Ok(Plan { series, number, volume })
}

fn place(book: &Path, plan: &Plan, dest: &Path, args: &Args) -> Result<usize> {
    let dir = dest.parent().ok_or("library path has no parent")?;
    fs::create_dir_all(dir).context(dir.display())?;
    let json = dir.join("series.json");
    if !json.exists() {
        let body = serde_json::to_string_pretty(&serde_json::json!({ "title": plan.series }))? + "\n";
        util::atomic_write(&json, |mut file| Ok(file.write_all(body.as_bytes())?))?;
    }
    let opened = input::open(book, args.dpi)?;
    let fields = Fields {
        series: Some(plan.series.clone()),
        number: Some(util::number_string(plan.number)),
        volume: plan.volume.map(|v| v.to_string()),
        language: args.language.clone(),
        manga: args.manga,
        ..Fields::default()
    };
    let doc = pack::book_doc(&opened, book, &fields);
    pack::write(dest, doc, &opened.pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_for(path: &str, from_folder: bool, info: Option<meta::ComicInfo>) -> Result<Plan> {
        plan(Path::new(path), from_folder, info, None)
    }

    fn want(series: &str, number: f32, volume: Option<u32>) -> Plan {
        Plan { series: series.into(), number, volume }
    }

    #[test]
    fn plan_reads_names_and_folders() {
        assert_eq!(plan_for("in/Neon Koi v02 c012.5.cbr", false, None).unwrap(), want("Neon Koi", 12.5, Some(2)));
        assert_eq!(plan_for("Neon Koi/Chapter 7.cbz", true, None).unwrap(), want("Neon Koi", 7.0, None));
        assert_eq!(plan_for("Neon Koi/Neon Koi 013.zip", true, None).unwrap(), want("Neon Koi", 13.0, None));
        assert!(plan_for("downloads/Chapter 7.cbz", false, None).is_err());
        assert!(plan_for("Neon Koi/extra.cbz", true, None).is_err());
    }

    #[test]
    fn comic_info_and_flags_win() {
        let info =
            meta::ComicInfo { series: Some("Neon Koi".into()), number: Some("3.5".into()), ..Default::default() };
        assert_eq!(plan_for("x/Other 99.cbz", false, Some(info)).unwrap(), want("Neon Koi", 3.5, None));
        let flagged = plan(Path::new("x/Other 99.cbz"), false, None, Some("Neon Koi")).unwrap();
        assert_eq!(flagged, want("Neon Koi", 99.0, None));
    }
}
