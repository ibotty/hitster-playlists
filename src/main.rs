mod checker;
use crate::checker::check_all;
use crate::checker::Checker;
use crate::checker::check_set;
use crate::checker::generate_hashes;
use crate::record::ParsedRecord;
use crate::record::Record;
use log::warn;
use rayon::iter::IntoParallelIterator;
use rayon::iter::ParallelIterator;
mod csv_parser;
mod record;
mod song;
mod spotify;
use clap::{Parser, Subcommand};
use log::info;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Output folder for the updated playlists
    #[arg(short, long, default_value = "", global = true)]
    output_folder: String,
    /// Input folder containing the original playlists
    #[arg(short, long, default_value = "playlists/", global = true)]
    input_folder: String,
    /// List of files to check
    #[arg(short, long, global = true)]
    file: Vec<String>,
    /// Set the logging level (error, warn, info, debug, trace)
    #[arg(short, long, default_value = "info", global = true)]
    log_level: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args, Debug)]
struct Country {
    /// Countrycode for checking the urls
    #[arg(short, long, default_value = "DE")]
    country: String,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Validate the hash and videoid of the songs in the playlists (local checks only)
    Validate,
    /// Check completeness of all playlists
    Check {
        /// Also check YouTube availability (slow, uses API quota)
        #[arg(long)]
        api: bool,
        #[command(flatten)]
        country: Country,
    },
    /// Check availability of songs
    Availability(Country),
    /// Replace blocked Video urls of songs
    UpdateUrls(Country),
    /// Update metadata of songs
    Metadata,
    /// Generate Hashes
    Hashes,
    /// Build playlists from Hitster's set database
    Spotify {
        /// Hitster's set database
        #[arg(long, default_value = "hitster-datasets/current.json", global = true)]
        database: String,
        #[command(subcommand)]
        command: SpotifyCommand,
    },
}

#[derive(clap::Args, Debug)]
struct Incremental {
    /// Redo everything and rewrite the output file instead of appending missing items
    #[arg(long)]
    all: bool,
    /// Stop after this many lookups
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(Subcommand, Debug)]
enum SpotifyCommand {
    /// Look up title, artist, ISRC and year of the tracks (all_songs.csv)
    Tracks(Incremental),
    /// Search a YouTube video by ISRC (songs.jsonl, errors.jsonl)
    Videos(Incremental),
    /// Write one playlist per set into output/
    Playlists,
    /// Write the set list (playlists.csv)
    Sets,
    /// Fetch a new database, keep the sets it dropped in dropped-<updated_on>.json
    Fetch {
        /// Read this already downloaded file instead of downloading
        #[arg(long)]
        file: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(&args.log_level))
        .init();

    let error_count = AtomicUsize::new(0);

    let all_sets = Record::get_sets(&args.input_folder)?;
    let mut output_folder = args.output_folder;
    if output_folder.is_empty() {
        output_folder = args.input_folder.clone();
    }

    if let Command::Spotify { database, command } = &args.command {
        if let SpotifyCommand::Fetch { file } = command {
            spotify::fetch(database, file.as_deref()).await?;
            return Ok(());
        }
        let spotify = spotify::Spotify::from_json(database);
        match command {
            SpotifyCommand::Tracks(i) => spotify.tracks(i.all, i.limit).await,
            SpotifyCommand::Videos(i) => spotify.videos(i.all, i.limit).await,
            SpotifyCommand::Playlists => spotify.playlists(),
            SpotifyCommand::Sets => spotify.sets(),
            SpotifyCommand::Fetch { .. } => unreachable!(),
        }
        return Ok(());
    }

    let sets: Vec<Record> = if args.file.is_empty() {
        all_sets
    } else {
        all_sets
            .into_iter()
            .filter(|set| args.file.contains(&set.file))
            .collect()
    };

    if let Command::Check { api, country } = &args.command {
        let (reports, duplicates) = check_all(&sets, &args.input_folder, &country.country, *api).await;
        let mut total_ok = 0;
        let mut total_fail = 0;
        for report in &reports {
            if report.is_ok() {
                total_ok += 1;
                info!("OK   {} ({} cards)", report.file, report.actual_cards);
            } else {
                total_fail += 1;
                warn!(
                    "FAIL {} ({} cards, {} issues)",
                    report.file,
                    report.actual_cards,
                    report.issues.len()
                );
                for issue in &report.issues {
                    warn!("  - {}", issue);
                }
            }
        }
        println!();
        println!(
            "Summary: {} OK, {} FAIL, {} total playlists",
            total_ok,
            total_fail,
            reports.len()
        );
        if !duplicates.is_empty() {
            println!();
            println!("Duplicates (same YT ID in multiple playlists):");
            for (id, files) in &duplicates {
                let unique: Vec<&str> = files.iter().map(|s| s.as_str()).collect();
                println!("  {} -> {} files: {}", id, files.len(), unique.join(", "));
            }
        }
        return Ok(());
    }

    if let Command::Validate = args.command {
        sets.clone()
            .into_par_iter()
            .for_each(|record| {
                let report = check_set(&record.file, &args.input_folder);
                if !report.is_ok() {
                    error_count.fetch_add(1, Ordering::SeqCst);
                    warn!(
                        "FAIL {} ({} cards, {} issues)",
                        report.file,
                        report.actual_cards,
                        report.issues.len()
                    );
                    for issue in &report.issues {
                        warn!("  - {}", issue);
                    }
                }
            });
    }
    if let Command::Hashes = args.command {
        sets.clone()
            .into_par_iter()
            .for_each(|record| generate_hashes(&record.file, &args.input_folder, &output_folder));
    }
    let (metadata, update_urls, country) = match &args.command {
        Command::Metadata => (true, false, None),
        Command::Availability(c) => (false, false, Some(&c.country)),
        Command::UpdateUrls(c) => (false, true, Some(&c.country)),
        _ => (false, false, None),
    };
    if metadata || country.is_some() {
        let checker = Checker::new();
        for set in sets {
            info!("Checking: {}", set.file);
            let mut parsed = ParsedRecord::from_record(set.clone(), &args.input_folder);
            if parsed.songs.is_empty() {
                warn!("No songs found for {} - skipping", set.file);
                error_count.fetch_add(1, Ordering::SeqCst);
                continue;
            }

            if !parsed.validate_urls() {
                error_count.fetch_add(1, Ordering::SeqCst);
            }

            if metadata {
                let n = checker.update_metadata(&mut parsed.songs).await?;
                info!("Updated metadata for {n} songs");
                parsed.write_songs_csv(&output_folder)?;
            }

            if let Some(country) = country {
                let blocked = parsed.check_availability(country).await.unwrap();

                for i in blocked {
                    let song = &mut parsed.songs[i];

                    info!(
                        "BLOCKED in {}: {} - {} ({})",
                        country, song.artist, song.title, song.url
                    );

                    error_count.fetch_add(1, Ordering::SeqCst);
                    if update_urls {
                        checker.update_song_url(song).await?;
                        info!("New Url: {}", song.url);
                    }
                }

                parsed.write_songs_csv(&output_folder)?;
            }
        }
    }
    let final_errors = error_count.load(Ordering::SeqCst);
    if final_errors > 0 {
        std::process::exit(1);
    }
    Ok(())
}
