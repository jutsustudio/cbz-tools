//! cbz-tools turns comics you already have into a library tanaki can serve.

use clap::{Parser, Subcommand};
use std::fmt::Display;
use std::process::ExitCode;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Prints a warning to stderr; warnings never change the exit code.
macro_rules! warn {
    ($($arg:tt)*) => { eprintln!("warning: {}", format_args!($($arg)*)) };
}

mod cbz;
mod check;
mod comicinfo;
mod epub;
mod fields;
mod input;
mod meta;
mod organize;
mod pack;
mod pdf;
mod series;
mod tag;
mod util;
mod webtoon;

/// Adds what was being done to an error message.
pub trait Context<T> {
    fn context(self, what: impl Display) -> Result<T>;
}

impl<T, E: Display> Context<T> for std::result::Result<T, E> {
    fn context(self, what: impl Display) -> Result<T> {
        self.map_err(|e| format!("{what}: {e}").into())
    }
}

#[derive(Parser)]
#[command(version, about = "Prepare comics you already own for a tanaki library", max_term_width = 100)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert image folders, ZIP, CBR, CB7, CBT, PDF and EPUB files into CBZ
    Pack(pack::Args),
    /// Copy books into a library as <Series>/0001.cbz
    Organize(organize::Args),
    /// Show or edit ComicInfo.xml inside CBZ files
    Tag(tag::Args),
    /// Show or edit a series folder's series.json and cover
    Series(series::Args),
    /// Find problems in a library before tanaki scans it
    Check(check::Args),
    /// Cut long-strip pages into pages of even height
    Webtoon(webtoon::Args),
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Pack(args) => pack::run(args),
        Command::Organize(args) => organize::run(args),
        Command::Tag(args) => tag::run(args),
        Command::Series(args) => series::run(args),
        Command::Check(args) => check::run(args),
        Command::Webtoon(args) => webtoon::run(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Every book gets its turn; the command fails afterwards if any of them did.
fn finish(failed: usize, total: usize) -> Result<()> {
    match failed {
        0 => Ok(()),
        _ => Err(format!("{failed} of {total} books failed").into()),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    /// Clap checks argument definitions only when a command is parsed; this checks them all.
    #[test]
    fn cli_definition_is_valid() {
        super::Cli::command().debug_assert();
    }
}
