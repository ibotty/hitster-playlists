use crate::csv_parser::read_csv;
use crate::song::Song;
use log::{debug, error, info};
use rand::RngExt;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use reqwest::Client;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::process::Command;
use std::str::FromStr;
use std::{thread, time::Duration};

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
}

fn read_videos() -> HashMap<String, FinalVideoResult> {
    let Ok(file) = File::open("songs.jsonl") else {
        return HashMap::new();
    };
    BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<FinalVideoResult>(&line).ok())
        .map(|video| (video.spotify_id.clone(), video))
        .collect()
}

/// Open `name` for appending, or truncate it if `all`.
fn open_output(name: &str, all: bool) -> File {
    OpenOptions::new()
        .create(true)
        .write(true)
        .append(!all)
        .truncate(all)
        .open(name)
        .unwrap()
}

fn playlist_name(gameset: &SpotifyGameset) -> String {
    let country_code = gameset.gameset_data.guess_country_code();
    if gameset.gameset_data.gameset_name == "Hitster Original" {
        format!("hitster-{}.csv", country_code)
    } else {
        format!("hitster-{}-{}.csv", country_code, gameset.sku)
    }
}

impl Spotify {
    /// Look up title, artist, ISRC and year of unknown tracks and append them to `all_songs.csv`.
    pub async fn tracks(&self, all: bool, limit: Option<usize>) {
        let known: HashSet<String> = if all {
            HashSet::new()
        } else {
            read_csv::<Card>("all_songs.csv")
                .unwrap_or_default()
                .into_iter()
                .map(|card| card.spotify_id)
                .collect()
        };
        let mut seen = HashSet::new();
        let unique: Vec<&SpotifyCard> = self
            .gamesets
            .iter()
            .flat_map(|g| &g.gameset_data.cards)
            .filter(|card| seen.insert(&card.Spotify))
            .collect();
        let unknown: Vec<_> = unique
            .iter()
            .filter(|card| !known.contains(&card.Spotify))
            .collect();
        let todo = &unknown[..unknown.len().min(limit.unwrap_or(usize::MAX))];
        info!(
            "{} of {} tracks already known, {} unknown, looking up {}",
            unique.len() - unknown.len(),
            unique.len(),
            unknown.len(),
            todo.len()
        );

        let file = open_output("all_songs.csv", all);
        let mut wtr = csv::WriterBuilder::new()
            .has_headers(file.metadata().unwrap().len() == 0)
            .from_writer(file);
        let client = Client::new();
        let mut failed = 0;
        for card in todo {
            match fetch_api_response(&client, &card.Spotify).await {
                Some(api) => wtr
                    .serialize(Card {
                        spotify_id: api.spotify_id,
                        title: api.title,
                        artist: api.artist,
                        isrc: api.isrc,
                        release_year: api.release_year,
                        CardNumber: card.CardNumber,
                    })
                    .unwrap(),
                None => {
                    failed += 1;
                    error!("API request failed for ID {}", card.Spotify);
                }
            }
        }
        wtr.flush().unwrap();
        info!("Looked up {}, failed {failed}", todo.len() - failed);
    }

    /// Search a YouTube video by ISRC for rows of `all_songs.csv` missing in `songs.jsonl`.
    pub fn videos(&self, all: bool, limit: Option<usize>) {
        let cards: Vec<Card> = read_csv("all_songs.csv").unwrap();
        let known = if all { HashMap::new() } else { read_videos() };
        let unknown: Vec<&Card> = cards
            .iter()
            .filter(|card| !known.contains_key(&card.spotify_id))
            .collect();
        let todo = &unknown[..unknown.len().min(limit.unwrap_or(usize::MAX))];
        info!(
            "{} of {} songs already have a video, {} without, searching {}",
            cards.len() - unknown.len(),
            cards.len(),
            unknown.len(),
            todo.len()
        );
        let mut output_file = open_output("songs.jsonl", all);
        let mut error_file = open_output("errors.jsonl", false);
        let mut rng = rand::rng();
        let mut failed = 0;
        for (i, card) in todo.iter().enumerate() {
            if i > 0 {
                // YouTube dislikes quick successive requests.
                thread::sleep(Duration::from_millis(rng.random_range(1500..3500)));
            }
            info!("{} - {} - {}", card.spotify_id, card.artist, card.title);
            match search_youtube(card) {
                Some(video) => {
                    writeln!(output_file, "{}", serde_json::to_string(&video).unwrap()).unwrap()
                }
                None => {
                    failed += 1;
                    error!("No result for {}", card.spotify_id);
                    let entry = serde_json::json!({
                        "spotify_id": card.spotify_id,
                        "title": card.title,
                        "error": "No result or yt-dlp failed",
                    });
                    writeln!(error_file, "{entry}").unwrap();
                }
            }
        }
        info!("Found {}, failed {failed}", todo.len() - failed);
    }

    /// Write one playlist per set into `output/`.
    pub fn playlists(&self) {
        let all_card_map: HashMap<String, Card> = read_csv::<Card>("all_songs.csv")
            .unwrap()
            .into_iter()
            .map(|card| (card.spotify_id.clone(), card))
            .collect();
        let videos = read_videos();

        self.gamesets.par_iter().for_each(|gameset| {
            let filename = format!("output/{}", playlist_name(gameset));
            debug!("Writing {}", filename);
            let mut wtr = csv::Writer::from_path(filename).unwrap();
            let cards = gameset.gameset_data.cards.iter().filter_map(|card| {
                let video = videos.get(&card.Spotify)?;
                let song = all_card_map.get(&card.Spotify)?;
                Some(Song {
                    number: card.CardNumber,
                    title: song.title.clone(),
                    artist: song.artist.clone(),
                    year: song.release_year.unwrap_or(6666),
                    url: video.url.clone(),
                    hashed: "".to_string(),
                    youtube_title: video.title.clone(),
                })
            });
            for song in cards {
                wtr.serialize(song).unwrap();
            }
            wtr.flush().unwrap();
        });
    }

    /// Write the set list to `playlists.csv`.
    pub fn sets(&self) {
        let mut wtr = csv::Writer::from_path("playlists.csv").unwrap();
        for gameset in self.gamesets.iter().filter(|gameset| {
            let data = &gameset.gameset_data;
            !data.cards.is_empty() && !data.gameset_name.contains("TESTING")
        }) {
            wtr.serialize(PlaylistInfo {
                gameset_name: gameset.gameset_data.gameset_name.clone(),
                filename: playlist_name(gameset),
            })
            .unwrap();
        }
        wtr.flush().unwrap();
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
async fn fetch_api_response(client: &Client, spotify_id: &str) -> Option<APIResponse> {
    let url = format!("https://sp-api.dominikstahl.dev/api/isrc/{}", spotify_id);
    let json: Value = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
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
