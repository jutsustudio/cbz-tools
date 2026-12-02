//! `series`: shows or edits a series folder's series.json and cover. Keys the flags do not
//! name, including ones tanaki does not know, are kept as they are.

use crate::{Context, Result, meta, util};
use serde_json::{Map, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

pub const COVERS: [&str; 4] = ["cover.jpg", "cover.jpeg", "cover.png", "cover.webp"];

#[derive(clap::Args, Debug)]
#[command(after_help = "An empty value (\"\") removes the key; for repeated flags, a single \"\" clears the list.")]
pub struct Args {
    /// Series folder inside a library; created when missing
    pub folder: PathBuf,
    /// Series title
    #[arg(long)]
    pub title: Option<String>,
    /// Another title; repeat for more
    #[arg(long = "alt-title")]
    pub alt_titles: Vec<String>,
    /// Series summary
    #[arg(long)]
    pub summary: Option<String>,
    /// ongoing, completed, hiatus or cancelled
    #[arg(long, value_parser = parse_status)]
    pub status: Option<String>,
    /// manga, manhwa, manhua or comic
    #[arg(long = "type", value_parser = parse_type)]
    pub kind: Option<String>,
    /// ltr, rtl, vertical or webtoon
    #[arg(long, value_parser = parse_direction)]
    pub direction: Option<String>,
    /// Minimum reader age, such as 13
    #[arg(long, value_parser = parse_int)]
    pub age_rating: Option<String>,
    /// Year the series started
    #[arg(long, value_parser = parse_int)]
    pub year: Option<String>,
    /// Publisher name
    #[arg(long)]
    pub publisher: Option<String>,
    /// Language code, such as en or ja
    #[arg(long)]
    pub language: Option<String>,
    /// "Name" or "Name:role", such as "Aoi Mori:writer"; repeat for more
    #[arg(long = "author")]
    pub authors: Vec<String>,
    /// Repeat for more
    #[arg(long = "genre")]
    pub genres: Vec<String>,
    /// Repeat for more
    #[arg(long = "tag")]
    pub tags: Vec<String>,
    /// JPEG, PNG or WebP image to use as the series cover
    #[arg(long)]
    pub cover: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<()> {
    let json_path = args.folder.join("series.json");
    let changes = changes(&args);
    if changes.is_empty() && args.cover.is_none() {
        return show(&args);
    }
    fs::create_dir_all(&args.folder).context(args.folder.display())?;
    if !changes.is_empty() {
        let mut map = match fs::read(&json_path) {
            Ok(bytes) => match serde_json::from_slice(&bytes).context(json_path.display())? {
                Value::Object(map) => map,
                _ => return Err(format!("{}: not a JSON object", json_path.display()).into()),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(e) => return Err(format!("{}: {e}", json_path.display()).into()),
        };
        for (key, value) in changes {
            match value {
                Some(value) => map.insert(key.to_string(), value),
                None => map.remove(key),
            };
        }
        let body = serde_json::to_string_pretty(&map)? + "\n";
        meta::parse_series_json(body.as_bytes())?;
        util::atomic_write(&json_path, |mut file| Ok(file.write_all(body.as_bytes())?))?;
        println!("wrote {}", json_path.display());
    }
    if let Some(cover) = &args.cover {
        let data = fs::read(cover).context(cover.display())?;
        let ext = match util::sniff(&data) {
            Some(ext @ ("jpg" | "png" | "webp")) => ext,
            Some(other) => return Err(format!("{other} covers are not served; convert it to JPEG, PNG or WebP").into()),
            None => return Err(format!("{}: not an image", cover.display()).into()),
        };
        let name = format!("cover.{ext}");
        util::atomic_write(&args.folder.join(&name), |mut file| Ok(file.write_all(&data)?))?;
        // tanaki takes whichever cover file it lists last, so only one may stay.
        for old in COVERS.iter().filter(|c| **c != name) {
            let _ = fs::remove_file(args.folder.join(old));
        }
        println!("wrote {}", args.folder.join(name).display());
    }
    Ok(())
}

fn show(args: &Args) -> Result<()> {
    if !args.folder.is_dir() {
        return Err(format!("{}: no such folder", args.folder.display()).into());
    }
    match fs::read_to_string(args.folder.join("series.json")) {
        Ok(text) => println!("{}", text.trim_end()),
        Err(_) => println!("(no series.json)"),
    }
    let covers: Vec<&str> = COVERS.into_iter().filter(|c| args.folder.join(c).is_file()).collect();
    println!("cover: {}", if covers.is_empty() { "none".into() } else { covers.join(", ") });
    Ok(())
}

/// (key, new value) for every flag given; None removes the key.
fn changes(args: &Args) -> Vec<(&'static str, Option<Value>)> {
    let text = |v: &Option<String>| v.as_deref().map(|s| Some(s.trim()).filter(|s| !s.is_empty()).map(Value::from));
    let int = |v: &Option<String>| v.as_deref().map(|s| s.parse::<i64>().ok().map(Value::from));
    let list = |items: &[String], to_value: fn(&str) -> Value| {
        let values: Vec<Value> = items.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).map(to_value).collect();
        (!items.is_empty()).then(|| (!values.is_empty()).then_some(Value::Array(values)))
    };
    let plain = |s: &str| Value::from(s);
    let fields = [
        ("title", text(&args.title)),
        ("altTitles", list(&args.alt_titles, plain)),
        ("summary", text(&args.summary)),
        ("status", text(&args.status)),
        ("type", text(&args.kind)),
        ("readingDirection", text(&args.direction)),
        ("ageRating", int(&args.age_rating)),
        ("year", int(&args.year)),
        ("publisher", text(&args.publisher)),
        ("language", text(&args.language)),
        ("authors", list(&args.authors, author)),
        ("genres", list(&args.genres, plain)),
        ("tags", list(&args.tags, plain)),
    ];
    fields.into_iter().filter_map(|(key, change)| change.map(|value| (key, value))).collect()
}

fn author(spec: &str) -> Value {
    match spec.rsplit_once(':').map(|(name, role)| (name.trim(), role.trim())) {
        Some((name, role)) if !name.is_empty() && !role.is_empty() => serde_json::json!({ "name": name, "role": role }),
        _ => serde_json::json!({ "name": spec.trim_end_matches(':').trim() }),
    }
}

fn one_of(s: &str, allowed: &[&str]) -> Result<String, String> {
    let s = s.trim().to_lowercase();
    match s.is_empty() || allowed.contains(&s.as_str()) {
        true => Ok(s),
        false => Err(format!("expected {}, or \"\" to remove it", allowed.join(", "))),
    }
}

fn parse_status(s: &str) -> Result<String, String> {
    one_of(s, &["ongoing", "completed", "hiatus", "cancelled"])
}

fn parse_type(s: &str) -> Result<String, String> {
    one_of(s, &["manga", "manhwa", "manhua", "comic"])
}

fn parse_direction(s: &str) -> Result<String, String> {
    let short = one_of(s, &["ltr", "rtl", "vertical", "webtoon"])?;
    Ok(match short.as_str() {
        "ltr" => "LEFT_TO_RIGHT",
        "rtl" => "RIGHT_TO_LEFT",
        "vertical" => "VERTICAL",
        "webtoon" => "WEBTOON",
        _ => "",
    }
    .into())
}

fn parse_int(s: &str) -> Result<String, String> {
    let s = s.trim();
    match s.is_empty() || s.parse::<u16>().is_ok() {
        true => Ok(s.into()),
        false => Err("expected a whole number, or \"\" to remove it".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: Args,
    }

    fn changes_for(flags: &[&str]) -> Vec<(&'static str, Option<Value>)> {
        let cli = Cli::try_parse_from(["series", "dir"].iter().chain(flags)).unwrap();
        changes(&cli.args)
    }

    #[test]
    fn flags_become_json_changes() {
        let got =
            changes_for(&["--title", " Neon Koi ", "--direction", "rtl", "--author", "Aoi Mori:writer", "--year", ""]);
        assert_eq!(
            got,
            [
                ("title", Some(Value::from("Neon Koi"))),
                ("readingDirection", Some(Value::from("RIGHT_TO_LEFT"))),
                ("year", None),
                ("authors", Some(serde_json::json!([{ "name": "Aoi Mori", "role": "writer" }]))),
            ]
        );
        assert_eq!(changes_for(&["--genre", ""]), [("genres", None)]);
        assert!(changes_for(&[]).is_empty());
        assert!(Cli::try_parse_from(["series", "dir", "--status", "paused"]).is_err());
    }
}
