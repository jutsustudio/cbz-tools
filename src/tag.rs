//! `tag`: shows or edits ComicInfo.xml inside CBZ files; pages are copied untouched.

use crate::comicinfo::Doc;
use crate::fields::Fields;
use crate::{Context, Result, cbz, util};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// CBZ files, or folders searched for them; without flags, prints their ComicInfo.xml
    #[arg(required = true)]
    pub files: Vec<PathBuf>,
    #[command(flatten)]
    pub fields: Fields,
}

pub fn run(args: Args) -> Result<()> {
    let mut files = Vec::new();
    for path in &args.files {
        collect(path, &mut files)?;
    }
    if files.is_empty() {
        return Err("no .cbz files found".into());
    }
    let show = args.fields.is_empty();
    if !show
        && files.len() > 1
        && let Some(flag) = args.fields.per_book()
    {
        return Err(format!("{flag} applies to one book, but {} were found", files.len()).into());
    }
    let mut failed = 0;
    for file in &files {
        let result = cbz::read_comic_info(file).and_then(|xml| {
            if show {
                if files.len() > 1 {
                    println!("== {} ==", file.display());
                }
                println!("{}", xml.as_deref().map_or("(no ComicInfo.xml)", str::trim_end));
                return Ok(());
            }
            let mut doc = Doc::load(xml.as_deref(), file);
            args.fields.apply(&mut doc);
            cbz::replace_comic_info(file, &doc.to_xml())?;
            println!("tagged {}", file.display());
            Ok(())
        });
        if let Err(e) = result {
            eprintln!("error: {}: {e}", file.display());
            failed += 1;
        }
    }
    crate::finish(failed, files.len())
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    if !path.is_dir() {
        fs::metadata(path).context(path.display())?;
        files.push(path.to_path_buf());
        return Ok(());
    }
    for entry in util::entries(path)? {
        if entry.is_dir() {
            collect(&entry, files)?;
        } else if util::ext(&entry) == "cbz" {
            files.push(entry);
        }
    }
    Ok(())
}
