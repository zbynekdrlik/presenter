use std::path::PathBuf;
use std::{env, process};

use anyhow::{Context, Result};
use presenter_importer::ProPresenterImporter;
use presenter_persistence::{DatabaseSettings, Repository};

const DEFAULT_DB_URL: &str = "sqlite://presenter_dev.db";

#[derive(Debug)]
struct CliConfig {
    root: PathBuf,
    purge: bool,
}

impl CliConfig {
    fn parse() -> Result<Self> {
        let mut args = env::args().skip(1);
        let mut root = None;
        let mut purge = true;

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--root" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow::anyhow!("--root requires a value"))?;
                    root = Some(PathBuf::from(value));
                }
                "--purge" => purge = true,
                "--keep" | "--keep-existing" => purge = false,
                "--help" | "-h" => {
                    print_usage();
                    process::exit(0);
                }
                other => anyhow::bail!("unknown argument: {other}"),
            }
        }

        let root = root.context("the folder of the libraries is missing (--root PATH)")?;
        Ok(Self { root, purge })
    }
}

fn print_usage() {
    eprintln!("Usage: import_propresenter [--purge|--keep] --root PATH\n");
    eprintln!("Options:");
    eprintln!("  --purge            Remove all libraries and playlists before importing (default)");
    eprintln!("  --keep             Replace only the libraries that have the name of a folder");
    eprintln!("  --root PATH        The folder with one folder for each library");
    eprintln!("  -h, --help         Show this help message");
}

#[tokio::main]
async fn main() -> Result<()> {
    let config = CliConfig::parse()?;
    let db_url = env::var("PRESENTER_DB_URL").unwrap_or_else(|_| DEFAULT_DB_URL.to_string());

    let repository = Repository::connect(&DatabaseSettings::new(&db_url))
        .await
        .with_context(|| format!("failed to connect to database at {db_url}"))?;

    if config.purge {
        repository
            .purge_presentation_content()
            .await
            .context("failed to purge existing ProPresenter content")?;
    }

    let importer = ProPresenterImporter::new(&repository);
    let summaries = importer.import_root(&config.root).await.with_context(|| {
        format!(
            "failed to import presentations from {}",
            config.root.display()
        )
    })?;

    if summaries.is_empty() {
        println!(
            "No ProPresenter libraries found under {}",
            config.root.display()
        );
    } else {
        for summary in summaries {
            println!(
                "Imported '{}' ({} presentations, {} slides) from {}",
                summary.library_name,
                summary.presentation_count,
                summary.slide_count,
                summary.source.display()
            );
        }
    }

    repository.close().await
}
