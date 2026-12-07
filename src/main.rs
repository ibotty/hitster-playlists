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
use clap::Parser;
use log::info;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Path to the CSV file containing the playlists
    #[arg(short, long, default_value = "playlists.csv")]
    playlists: String,
    /// Output folder for the updated playlists
    #[arg(short, long, default_value = "")]
    output_folder: String,
    /// Input folder containing the original playlists
    #[arg(short, long, default_value = "playlists/")]
    input_folder: String,
    /// List of files to check
    #[arg(short, long)]
    file: Vec<String>,
    /// Update metadata of songs
    #[arg(short, long)]
    metadata: bool,
    /// Check availability of songs
    #[arg(short, long)]
    availability: bool,
    /// Update Video urls of songs to given location
    #[arg(short, long)]
    update_urls: bool,
    /// Countrycode for checking the urls
    #[arg(short, long, default_value = "DE")]
    country: String,
    /// Validate the hash and videoid of the songs in the playlists
    #[arg(short, long)]
    validate: bool,
    /// Set the logging level (error, warn, info, debug, trace)
    #[arg(short, long, default_value = "info")]
    log_level: String,
    #[arg(short, long)]
    spotify: bool,
    /// Generate Hashes
    #[arg(short, long)]
    generate: bool,
    /// Check completeness of all playlists (local checks only)
    #[arg(long)]
    check: bool,
    /// Also check YouTube availability (slow, uses API quota)
    #[arg(long)]
    check_api: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(&args.log_level))
        .init();

    let error_count = AtomicUsize::new(0);

    let all_sets = Record::get_sets(&args.playlists)?;
    let mut output_folder = args.output_folder;
    if output_folder.is_empty() {
        output_folder = args.input_folder.clone();
    }

    if args.spotify {
        let spotify = spotify::Spotify::from_json(&"spotify.json");
        spotify.create_files();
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

    if args.check {
        let (reports, duplicates) = check_all(&sets, &args.input_folder, &args.country, args.check_api).await;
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

    if args.validate {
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
    if args.generate {
        sets.clone()
            .into_par_iter()
            .for_each(|record| generate_hashes(&record.file, &args.input_folder, &output_folder));
    }
    if args.metadata || args.availability || args.update_urls {
        let checker = Checker::new();
        for set in sets {
            info!("Checking: {}", set.game);
            let mut parsed = ParsedRecord::from_record(set.clone(), &args.input_folder);
            if parsed.songs.is_empty() {
                warn!("No songs found for {} - skipping", set.game);
                error_count.fetch_add(1, Ordering::SeqCst);
                continue;
            }

            if !parsed.validate_urls() {
                error_count.fetch_add(1, Ordering::SeqCst);
            }

            if args.metadata {
                let n = checker.update_metadata(&mut parsed.songs).await?;
                info!("Updated metadata for {n} songs");
                parsed.write_songs_csv(&output_folder)?;
            }

            if args.availability || args.update_urls {
                let blocked = parsed.check_availability(&args.country).await.unwrap();

                for i in blocked {
                    let song = &mut parsed.songs[i];

                    info!(
                        "BLOCKED in {}: {} - {} ({})",
                        args.country, song.artist, song.title, song.url
                    );

                    error_count.fetch_add(1, Ordering::SeqCst);
                    if args.update_urls {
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
