use crate::checker::Checker;
use crate::csv_parser::read_csv;
use crate::song::Song;
use log::{debug, error};
use rand::RngExt;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use reqwest::Client;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::format;
use std::fs::OpenOptions;
use std::io::BufRead;
use std::io::Write;
use std::process::Command;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time;
use std::{
    fs::File,
    io::BufReader,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
#[derive(Debug, serde::Deserialize, Serialize)]
struct VideoResult {
    id: String,
    title: String,
    url: String,
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct ExtendedVideoResult {
    #[serde(flatten)]
    pub video: VideoResult,

    pub spotify_id: String,
}

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct Spotify {
    pub updated_on: i64,
    pub gamesets: Vec<SpotifyGameset>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct SpotifyGameset {
    pub sku: String,
    pub gameset_data: SpotifyGamesetData,
}

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct SpotifyGamesetData {
    pub gameset_language: String,
    pub gameset_name: String,
    pub cards: Vec<SpotifyCard>,
}
#[derive(Debug, serde::Deserialize, Serialize)]
pub struct SpotifyCard {
    #[serde(deserialize_with = "deserialize_number_from_string")]
    pub CardNumber: u32,
    pub Spotify: String,
    pub ArtistType: Option<String>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct APIResponse {
    pub spotify_id: String,
    pub title: String,
    pub artist: String,
    pub isrc: String,
    pub release_year: Option<u16>,
}
#[derive(Debug, serde::Deserialize, Serialize, Clone)]
pub struct Card {
    pub spotify_id: String,
    pub title: String,
    pub artist: String,
    pub isrc: String,
    pub release_year: Option<u16>,
    pub CardNumber: u32,
}

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct PlaylistInfo {
    #[serde(rename = "Game")]
    pub gameset_name: String,
    #[serde(rename = "File")]
    pub filename: String,
}
#[derive(Debug, Deserialize)]
struct ErrorLog {
    spotify_id: String,
    error: String,
    output: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FinalVideoResult {
    pub id: String,
    pub title: String,
    pub url: String,
    pub spotify_id: String,
}
fn deserialize_number_from_string<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    // Wir versuchen, den Wert erst als String einzulesen
    let s = String::deserialize(deserializer)?;
    // Und parsen diesen String dann in einen u32
    u32::from_str(&s).map_err(serde::de::Error::custom)
}
impl SpotifyGamesetData {
    pub fn guess_country_code(&self) -> String {
        let lang = self.gameset_language.trim().to_lowercase();

        let code = match lang.as_str() {
            "hungary" => "hu",
            "poland" | "polands" => "pl",
            "spain" => "es",
            "canada" => "ca",
            "baltics" => "baltics", // oder evtl. "lt", "ee",  "lv", je nach Inhalt
            "united kingdom" => "gb",
            "croatia" => "hr",
            "israel" => "il",
            "brazil" => "br",
            "mexico" => "mx",
            "peru" => "pe",
            "france" => "fr",
            "germany" => "de",
            "germany " => "de",
            "chile" => "cl",
            "belgium" => "be",
            "new zealand" => "nz",
            "italy" => "it",
            "korea" => "kr",
            "australia" => "au",
            "netherlands" => "nl",
            "united states of america" => "us",
            "us" => "us",
            "usa" => "us",
            "nordics" => "nordics", // NO, SE, DK, FI – einen auswählen ("no" norwegen als neutral)
            "japan" => "jp",
            "argentina" => "ar",
            "switzerland" => "ch",
            "iceland" => "is",
            "taiwan" => "tw",
            "hong kong" => "hk",
            "portugal" => "pt",
            "romania" => "ro",
            "czechia" | "czechia/slovakia" => "cz",
            "slovakia" => "sk",
            "philipinnes" | "philippines" => "ph", // Tippfehler und richtig
            "greece" => "gr",
            "lebanon" => "lb",
            "austria" => "at", // Ergänzung (falls noch nicht drin)
            "denmark" => "dk", // Ergänzung (falls noch nicht drin)
            "norway" => "no",  // Ergänzung (falls noch nicht drin)
            "finland" => "fi",
            "sweden" => "se",
            "global" => "global",
            _ => {
                debug!("Unknown country: {:?}", lang);
                // Wenn unbekannt, geben wir einfach den bearbeiteten Original-String zurück
                return lang;
            }
        };

        // Hier wird der gefundene Ländercode (z.B. "hu") einmalig in einen String gewandelt
        code.to_string()
    }
}

impl Spotify {
    pub fn from_json(file_path: &str) -> Self {
        debug!("Reading JSON from {}", file_path);

        // Datei öffnen
        let file = match File::open(file_path) {
            Ok(f) => f,
            Err(e) => {
                error!("Failed to open file {}: {}", file_path, e);
                panic!("Critical error opening file.");
            }
        };

        // Ein gepufferter Reader ist bei 2.6 MB (deine JSON-Größe) deutlich schneller
        let reader = BufReader::new(file);

        // Deserialisierung
        match serde_json::from_reader(reader) {
            Ok(spotify) => {
                debug!("Successfully parsed Spotify data");
                spotify
            }
            Err(e) => {
                error!("Failed to parse JSON in {}: {}", file_path, e);
                panic!("Mapping error.");
            }
        }
    }
    pub fn create_files(&self) {
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_thread = Arc::clone(&request_count);
        let start_time = Instant::now();
        // Spawne Logger-Thread für RPS
        /*
               thread::spawn(move || {
                   let mut last = Instant::now();
                   let mut last_count = 0;
                   loop {
                       thread::sleep(Duration::from_secs(1));
                       let total = request_count_thread.load(Ordering::Relaxed);
                       let now = Instant::now();
                       let rps = total - last_count;
                       println!(">>> Requests/Sekunde: {}", rps);
                       last_count = total;
                       last = now;
                   }
               });
        */

        let all_cards: Vec<Card> = read_csv("all_songs.csv").unwrap();

        let all_card_map: HashMap<String, Card> = all_cards
            .clone()
            .into_iter()
            .map(|card| (card.spotify_id.clone(), card))
            .collect();
        let mut cards_url = HashMap::new();
        if let Ok(file) = File::open("songs.jsonl") {
            let reader = BufReader::new(file);
            for line in reader.lines().flatten() {
                if let Ok(song) = serde_json::from_str::<FinalVideoResult>(&line) {
                    cards_url.insert(song.spotify_id.clone(), song);
                }
            }
        }

        self.gamesets.par_iter().for_each(|gameset| {
            let country_code = gameset.gameset_data.guess_country_code();
            let sku = &gameset.sku;
            let filename;
            if gameset.gameset_data.gameset_name == "Hitster Original" {
                filename = format!("output/hitster-{}.csv", country_code);
            } else {
                filename = format!("output/hitster-{}-{}.csv", country_code, sku);
            }
            println!("Generierter Dateiname: {}", filename);
            // Ergebnis: hitster-hu-aaae0013.csv
            let mut wtr = csv::Writer::from_path(filename).unwrap();
            let cards: Vec<Song> = gameset
                .gameset_data
                .cards
                .par_iter()
                .filter_map(|card| {
                    let urls = cards_url.get(&card.Spotify);
                    let song = all_card_map.get(&card.Spotify);
                    if let (Some(urls), Some(song)) = (urls, song) {
                        Some(Song {
                            number: card.CardNumber,
                            title: song.title.clone(),
                            artist: song.artist.clone(),
                            year: song.release_year.unwrap_or(6666),
                            url: urls.url.clone(),
                            hashed: "".to_string(),
                            youtube_title: urls.title.clone(),
                        })
                    } else {
                        None
                    }
                })
                .collect();
            /* let client = reqwest::blocking::Client::builder()
                .pool_max_idle_per_host(5000)
                .build()
                .unwrap();
            let cards: Vec<Card> = gameset
                .gameset_data
                .cards
                .par_iter()
                .filter_map(|card| {
                    let api_response = fetch_api_response(&client, &card.Spotify);
                    request_count.fetch_add(1, Ordering::Relaxed);
                    match api_response {
                        Some(api_data) => Some(Card {
                            spotify_id: api_data.spotify_id,
                            title: api_data.title,
                            artist: api_data.artist,
                            isrc: api_data.isrc,
                            release_year: api_data.release_year,
                            CardNumber: card.CardNumber.clone(),
                        }),
                        None => {
                            error!(
                                "API request failed for ID {}: {}",
                                card.Spotify, card.CardNumber
                            );
                            None
                        }
                    }
                })
                .collect();
                */
            for card in &cards {
                wtr.serialize(card).unwrap();
            }

            wtr.flush().unwrap();
        });
        /*

        let duration = start_time.elapsed();
        println!("---");
        println!("Fertig! Gesamtdauer: {:.2?}", duration);
        println!(
            "Gesamtanzahl Requests: {}",
            request_count.load(Ordering::Relaxed)
        );
        println!("---");
        let mut cards = HashMap::new();
        self.gamesets.iter().for_each(|gameset| {
            let country_code = gameset.gameset_data.guess_country_code();
            let sku = &gameset.sku;
            let filename = format!("output/hitster-{}-{}.csv", country_code, sku);
            let records: Vec<Option<Card>> = read_csv(&filename).unwrap_or_else(|e| {
                error!("Error while reading File '{}': {}", filename, e);
                Vec::new()
            });
            for record in records.into_iter().flatten() {
                cards.insert(record.spotify_id.clone(), record);
            }
        });
        println!("{}", cards.len());

        let mut wtr = csv::Writer::from_path("all_songs.csv").unwrap();
        cards.iter().for_each(|(_spotify_id, card)| {
            let _ = wtr.serialize(card);
        });
        wtr.flush().unwrap();

         */
        let mut wtr = csv::Writer::from_path("playlists.csv").unwrap();
        self.gamesets
            .iter()
            .filter(|gameset| {
                let data = &gameset.gameset_data;
                !data.cards.is_empty() && !data.gameset_name.contains("TESTING")
            })
            .for_each(|gameset| {
            let country_code = gameset.gameset_data.guess_country_code();
            let sku = &gameset.sku;
            let filename;
            println!("{}", gameset.gameset_data.gameset_name);
            if gameset.gameset_data.gameset_name == "Hitster Original" {
                filename = format!("hitster-{}.csv", country_code);
            } else {
                filename = format!("hitster-{}-{}.csv", country_code, sku);
            }
            let _ = wtr.serialize(PlaylistInfo {
                gameset_name: gameset.gameset_data.gameset_name.clone(),
                filename,
            });
            wtr.flush().unwrap();
        });
        /*
        let cards: Vec<Card> = read_csv("all_songs.csv").unwrap();

        let mut error_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open("errors.jsonl") // JSONL ist super für spätere Auswertungen
            .unwrap();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open("songs.jsonl")
            .unwrap();
        let mut rng = rand::rng();
        cards.iter().for_each(|card| {
            let output = Command::new("yt-dlp")
                .arg(format!("ytsearch1:\"{}\"", card.isrc))
                .arg("--flat-playlist")
                .arg("--print")
                .arg(r#"{"id": "%(id)s", "title": "%(title)s", "url": "%(url)s"}"#)
                .arg("--no-warnings")
                .output()
                .expect("Fehler beim Ausführen von yt-dlp");

            if output.status.success() {
                let stdout_str = String::from_utf8_lossy(&output.stdout);

                match serde_json::from_str::<VideoResult>(&stdout_str) {
                    Ok(video) => {
                        println!("Titel: {}", video.title);
                        let json_string = serde_json::to_string(&ExtendedVideoResult {
                            video,
                            spotify_id: card.spotify_id.clone(),
                        })
                        .unwrap();
                        file.write_all(json_string.as_bytes()).unwrap();
                        file.write_all(b"\n").unwrap(); // Zeilenumbruch für Lesbarkeit
                    }
                    Err(e) => {
                        eprintln!("Fehler beim Parsen des JSON: {} - {}", e, stdout_str);

                        let error_msg = format!(
                                        "{{\"spotify_id\": \"{}\", \"error\": \"Parse Error: {}\", \"output\": {:?}}}\n",
                                        card.spotify_id, e, stdout_str
                                    );
                        error_file.write_all(error_msg.as_bytes()).unwrap();
                        error!("JSON Parse Error für {}: {}", card.spotify_id, e);
                    }
                }
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                eprintln!("yt-dlp Fehler: {}", stderr);

            }
            let wait_time: u64 = rng.random_range(1500..4000);

            println!("Warte {}ms bis zum nächsten Aufruf...", wait_time);
            thread::sleep(Duration::from_millis(wait_time));
        });
        */

        /*
        let mut output_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open("songs.jsonl")
            .unwrap();

        let mut error_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open("errors.jsonl")
            .unwrap();

        let mut rng = rand::rng();
        for card in all_cards {
            if !cards.contains_key(&card.spotify_id) {
                println!(
                    "{} - {} - {} - {}",
                    card.spotify_id, card.artist, card.isrc, card.title
                );

                match search_youtube(&card) {
                    Some(video_result) => {
                        // Erfolg: Als JSON-Zeile speichern
                        let json_line = serde_json::to_string(&video_result).unwrap();
                        if let Err(e) = writeln!(output_file, "{}", json_line) {
                            eprintln!("Schreibfehler in songs.jsonl: {}", e);
                        }
                        println!("  ✅ Gefunden: {}", video_result.title);
                    }
                    None => {
                        // Fehler: In die Error-Datei schreiben für späteren Re-run
                        let error_entry = format!(
                            "{{\"spotify_id\": \"{}\", \"title\": \"{}\", \"error\": \"No result or yt-dlp failed\"}}\n",
                            card.spotify_id, card.title
                        );
                        let _ = error_file.write_all(error_entry.as_bytes());
                        eprintln!("  ❌ Kein Ergebnis für {}", card.spotify_id);
                    }
                }

                // 4. Rate-Limiting (WICHTIG!)
                // YouTube mag zu viele schnelle Anfragen nicht.
                let wait_ms = rng.random_range(1500..3500);
                thread::sleep(Duration::from_millis(wait_ms));
            }
        }

               let mut processed_ids = HashSet::new();
               let mut output_file = OpenOptions::new()
                   .create(true)
                   .append(true)
                   .open("songs.jsonl")
                   .unwrap();
               let mut error_file = OpenOptions::new()
                   .create(true)
                   .append(true)
                   .open("errors.jsonl") // JSONL ist super für spätere Auswertungen
                   .unwrap();

               let mut rng = rand::rng();
               // --- 2. Fehler einlesen und ggf. reparieren ---
               if let Ok(file) = File::open("errors.jsonl") {
                   let reader = BufReader::new(file);
                   for line in reader.lines().flatten() {
                       if let Ok(err_log) = serde_json::from_str::<ErrorLog>(&line) {
                           processed_ids.insert(err_log.spotify_id.clone());

                           if !err_log.output.is_empty() {
                               /* let raw_output = err_log.output.trim();

                               // 1. Attempt standard parse
                               match serde_json::from_str::<FinalVideoResult>(raw_output) {
                                   Ok(v) => println!("Success: {}", v.title),
                                   Err(_) => {
                                       // 2. Fallback: Try to fix escaped quotes in the title
                                       // This regex looks for quotes inside the "title": "..." block
                                       // and attempts a naive fix, or you can use a more surgical replacement:
                                       let fixed_output = fix_json_quotes(raw_output);

                                       match serde_json::from_str::<VideoResult>(&fixed_output) {
                                           Ok(v) => {
                                               let json_string =
                                                   serde_json::to_string(&ExtendedVideoResult {
                                                       video: v,
                                                       spotify_id: err_log.spotify_id.clone(),
                                                   })
                                                   .unwrap();
                                               output_file.write_all(json_string.as_bytes()).unwrap();
                                               output_file.write_all(b"\n").unwrap(); // Zeilenumbruch für Lesbarkeit
                                           }
                                           Err(e) => {
                                               eprintln!("Still bad for {}: {}", err_log.spotify_id, e);
                                               println!("Raw: {}", raw_output);
                                           }
                                       }
                                   }
                               }*/
                           } /*else {
                               if let Some(card) = card_map.get(&err_log.spotify_id) {
                                   println!("Gefunden: {} von {}", card.title, card.artist);

                                   let output = Command::new("yt-dlp")
                                       .arg(format!("ytsearch1: {} {} ", card.title, card.artist))
                                       .arg("--flat-playlist")
                                       .arg("--print")
                                       .arg(r#"{"id": "%(id)s", "title": "%(title)s", "url": "%(url)s"}"#)
                                       .arg("--no-warnings")
                                       .output()
                                       .expect("Fehler beim Ausführen von yt-dlp");

                                   if output.status.success() {
                                       let stdout_str = String::from_utf8_lossy(&output.stdout);

                                       match serde_json::from_str::<VideoResult>(&stdout_str) {
                                           Ok(video) => {
                                               println!("Titel: {}", video.title);
                                               let json_string =
                                                   serde_json::to_string(&ExtendedVideoResult {
                                                       video,
                                                       spotify_id: card.spotify_id.clone(),
                                                   })
                                                   .unwrap();
                                               output_file.write_all(json_string.as_bytes()).unwrap();
                                               output_file.write_all(b"\n").unwrap(); // Zeilenumbruch für Lesbarkeit
                                           }
                                           Err(e) => {
                                               eprintln!(
                                                   "Fehler beim Parsen des JSON: {} - {}",
                                                   e, stdout_str
                                               );

                                               let error_msg = format!(
                                                   "{{\"spotify_id\": \"{}\", \"error\": \"Parse Error: {}\", \"output\": {:?}}}\n",
                                                   card.spotify_id, e, stdout_str
                                               );
                                               error_file.write_all(error_msg.as_bytes()).unwrap();
                                               error!("JSON Parse Error für {}: {}", card.spotify_id, e);
                                           }
                                       }
                                   } else {
                                       let stderr = String::from_utf8_lossy(&output.stderr);
                                       eprintln!("yt-dlp Fehler: {}", stderr);
                                   }
                                   let wait_time: u64 = rng.random_range(1500..4000);

                                   println!("Warte {}ms bis zum nächsten Aufruf...", wait_time);
                                   thread::sleep(Duration::from_millis(wait_time));
                               } else {
                                   println!("ID nicht in der Map enthalten.");
                               }
                           }*/
                       }
                   }
               }
        */
    }
}
pub fn search_youtube(card: &Card) -> Option<FinalVideoResult> {
    let output = Command::new("yt-dlp")
        .arg(format!("ytsearch1:\"{}\"", card.isrc))
        .arg("--flat-playlist")
        .arg("--print")
        // Wichtig: Wir bauen das JSON-Template für yt-dlp
        .arg(r#"{"id": "%(id)s", "title": "%(title)s", "url": "%(url)s"}"#)
        .arg("--no-warnings")
        .output()
        .ok()?; // Gibt None zurück, falls yt-dlp nicht gefunden wird

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let raw_json = stdout.trim();

        if raw_json.is_empty() {
            return None;
        }

        // Versuche das JSON zu parsen. Falls es wegen Anführungszeichen scheitert,
        // wenden wir die Reparatur-Logik an.
        match serde_json::from_str::<serde_json::Value>(raw_json) {
            Ok(val) => Some(FinalVideoResult {
                id: val["id"].as_str()?.to_string(),
                title: val["title"].as_str()?.to_string(),
                url: val["url"].as_str()?.to_string(),
                spotify_id: card.spotify_id.clone(),
            }),
            Err(_) => {
                // Reparatur-Versuch für kaputte Titel-Quotes
                let fixed = fix_json_quotes(raw_json);
                let val: serde_json::Value = serde_json::from_str(&fixed).ok()?;
                Some(FinalVideoResult {
                    id: val["id"].as_str()?.to_string(),
                    title: val["title"].as_str()?.to_string(),
                    url: val["url"].as_str()?.to_string(),
                    spotify_id: card.spotify_id.clone(),
                })
            }
        }
    } else {
        None
    }
}
fn fix_json_quotes(input: &str) -> String {
    // This looks for the content between "title": " and ", "url"
    // and escapes any double quotes found inside that specific range.
    if let (Some(start), Some(end)) = (input.find(r#""title": ""#), input.find(r#"", "url""#)) {
        let prefix = &input[..start + 10];
        let middle = &input[start + 10..end];
        let suffix = &input[end..];

        let fixed_middle = middle.replace('"', "\\\"");
        return format!("{}{}{}", prefix, fixed_middle, suffix);
    }
    input.to_string()
}
fn fetch_api_response(client: &reqwest::blocking::Client, spotify_id: &str) -> Option<APIResponse> {
    let url = format!("https://sp-api.dominikstahl.dev/api/isrc/{}", spotify_id);
    let json: Value = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .ok()?;

    Some(APIResponse {
        spotify_id: json.get("id")?.as_str()?.to_string(),
        title: json.get("name")?.as_str()?.to_string(),
        artist: json
            .get("artists")?
            .as_array()?
            .iter()
            .filter_map(|artist| artist.get("name")?.as_str())
            .collect::<Vec<_>>()
            .join(" - "),
        isrc: json
            .get("external_ids")?
            .get("isrc")
            .and_then(|v| v.as_str())
            .unwrap_or("null")
            .to_string(),
        release_year: json
            .get("album")?
            .get("release_date")?
            .as_str()?
            .get(0..4)?
            .parse::<u16>()
            .ok(),
    })
}
