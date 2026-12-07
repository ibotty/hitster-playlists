use crate::csv_parser::read_csv;
use crate::song::Song;
use log::{debug, error, info, warn};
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
use std::{
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct Dataset {
    pub updated_on: i64,
    pub gamesets: Vec<Gameset>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct Gameset {
    pub sku: String,
    pub gameset_data: GamesetData,
}

#[derive(Debug, serde::Deserialize, Serialize)]
pub struct GamesetData {
    pub gameset_language: String,
    pub gameset_name: String,
    pub cards: Vec<GamesetCard>,
}
#[derive(Debug, serde::Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct GamesetCard {
    #[serde(deserialize_with = "deserialize_number_from_string")]
    pub card_number: u32,
    pub spotify: String,
    pub artist_type: Option<String>,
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
    #[serde(rename = "CardNumber")]
    pub card_number: u32,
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
impl GamesetData {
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

impl Dataset {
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
            Ok(dataset) => {
                debug!("Successfully parsed the dataset");
                dataset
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

fn playlist_name(gameset: &Gameset) -> String {
    let country_code = gameset.gameset_data.guess_country_code();
    if gameset.gameset_data.gameset_name == "Hitster Original" {
        format!("hitster-{}.csv", country_code)
    } else {
        format!("hitster-{}-{}.csv", country_code, gameset.sku)
    }
}

impl Dataset {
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
        let unique: Vec<&GamesetCard> = self
            .gamesets
            .iter()
            .flat_map(|g| &g.gameset_data.cards)
            .filter(|card| seen.insert(&card.spotify))
            .collect();
        let unknown: Vec<_> = unique
            .iter()
            .filter(|card| !known.contains(&card.spotify))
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
        let client = http_client();
        let mut failed = 0;
        for card in todo {
            let result = match fetch_api_response(&client, &card.spotify).await {
                Ok(api) => Ok(api),
                Err(e) => {
                    warn!("{}: {e}, trying Spotify's embed page and Deezer", card.spotify);
                    fetch_fallback(&client, &card.spotify).await
                }
            };
            match result {
                Ok(api) => wtr
                    .serialize(Card {
                        spotify_id: api.spotify_id,
                        title: api.title,
                        artist: api.artist,
                        isrc: api.isrc,
                        release_year: api.release_year,
                        card_number: card.card_number,
                    })
                    .unwrap(),
                Err(e) => {
                    failed += 1;
                    error!("Lookup failed for ID {}: {e}", card.spotify);
                }
            }
            // per row, so an interrupted run leaves no partial row
            wtr.flush().unwrap();
        }
        info!("Looked up {}, failed {failed}", todo.len() - failed);
    }

    /// Search a YouTube video by ISRC for rows of `all_songs.csv` missing in `songs.jsonl`;
    /// without a hit, take the video Odesli links to the Spotify track.
    pub async fn videos(&self, all: bool, limit: Option<usize>) {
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
        let client = http_client();
        let mut failed = 0;
        let mut last_odesli: Option<Instant> = None;
        for (i, card) in todo.iter().enumerate() {
            if i > 0 {
                // YouTube dislikes quick successive requests.
                thread::sleep(Duration::from_millis(rng.random_range(1500..3500)));
            }
            info!("{} - {} - {}", card.spotify_id, card.artist, card.title);
            let mut video = match card.isrc.as_str() {
                "null" => None,
                _ => search_youtube(card),
            };
            if video.is_none() {
                // Odesli's free tier allows 10 requests per minute.
                let wait = last_odesli
                    .and_then(|last| Duration::from_millis(6500).checked_sub(last.elapsed()));
                if let Some(wait) = wait {
                    tokio::time::sleep(wait).await;
                }
                last_odesli = Some(Instant::now());
                match odesli_youtube(&client, &card.spotify_id).await {
                    Ok(found) => video = Some(found),
                    Err(e) => warn!("Odesli: {e}"),
                }
            }
            match video {
                Some(video) => {
                    writeln!(output_file, "{}", serde_json::to_string(&video).unwrap()).unwrap()
                }
                None => {
                    failed += 1;
                    error!("No result for {}", card.spotify_id);
                    let entry = serde_json::json!({
                        "spotify_id": card.spotify_id,
                        "title": card.title,
                        "error": "No result from yt-dlp or Odesli",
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
                let video = videos.get(&card.spotify)?;
                let song = all_card_map.get(&card.spotify)?;
                Some(Song {
                    number: card.card_number,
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
async fn fetch_api_response(
    client: &Client,
    spotify_id: &str,
) -> Result<APIResponse, Box<dyn std::error::Error>> {
    let url = format!("https://sp-api.dominikstahl.dev/api/isrc/{}", spotify_id);
    let json: Value = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let parse = || {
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
    };
    parse().ok_or_else(|| format!("unexpected response: {json:.200}").into())
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.get(..10)?.split('-').map(|part| part.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    Some(365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 719469)
}

/// For tracks the lookup service refuses: title, artists and release date from Spotify's public
/// embed page, the ISRC (if any) from the matching Deezer track.
async fn fetch_fallback(
    client: &Client,
    spotify_id: &str,
) -> Result<APIResponse, Box<dyn std::error::Error>> {
    let html = client
        .get(format!("https://open.spotify.com/embed/track/{spotify_id}"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let data = regex::Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#)?
        .captures(&html)
        .ok_or("no data in Spotify's embed page")?;
    let page: Value = serde_json::from_str(&data[1])?;
    let entity = &page["props"]["pageProps"]["state"]["data"]["entity"];
    let title = entity["name"].as_str().ok_or("no title in Spotify's embed page")?;
    let artists: Vec<&str> = entity["artists"]
        .as_array()
        .ok_or("no artists in Spotify's embed page")?
        .iter()
        .filter_map(|artist| artist["name"].as_str())
        .collect();
    let date = entity["releaseDate"]["isoString"].as_str().unwrap_or_default();
    // some tracks have none: then no Deezer track can be told apart, so no ISRC
    let day = day_number(date);

    let hits = deezer(
        client,
        reqwest::Url::parse_with_params(
            "https://api.deezer.com/search",
            [("q", format!("{} {title}", artists.join(" ")).as_str()), ("limit", "5")],
        )?,
    )
    .await?;
    // The track released within a day of Spotify's date, else the first of the same title and artist.
    let mut isrc = None;
    let mut same_name = None;
    let same = |value: &Value, name: &str| value.as_str().is_some_and(|v| v.to_lowercase() == name.to_lowercase());
    for hit in hits["data"].as_array().into_iter().flatten() {
        let url = format!("https://api.deezer.com/track/{}", hit["id"]).parse()?;
        let track = deezer(client, url).await?;
        let released = track["release_date"].as_str().and_then(day_number);
        if let (Some(day), Some(released)) = (day, released)
            && (released - day).abs() <= 1
        {
            isrc = track["isrc"].as_str().map(str::to_string);
            break;
        }
        if same_name.is_none()
            && same(&track["title"], title)
            && artists.first().is_some_and(|artist| same(&track["artist"]["name"], artist))
        {
            same_name = track["isrc"].as_str().map(str::to_string);
        }
    }
    let isrc = isrc.or(same_name);
    if isrc.is_none() {
        warn!("{spotify_id}: no Deezer track \"{} {title}\", no ISRC", artists.join(" "));
    }
    Ok(APIResponse {
        spotify_id: spotify_id.to_string(),
        title: title.to_string(),
        artist: artists.join(" - "),
        // "null": `videos` then asks Odesli instead of searching by ISRC
        isrc: isrc.unwrap_or_else(|| "null".to_string()),
        release_year: date.get(..4).and_then(|year| year.parse().ok()),
    })
}

/// A Deezer API response. Deezer reports errors, like an exceeded quota, with status 200.
async fn deezer(client: &Client, url: reqwest::Url) -> Result<Value, Box<dyn std::error::Error>> {
    // Deezer allows 50 requests per 5 seconds.
    tokio::time::sleep(Duration::from_millis(120)).await;
    let response: Value = client.get(url).send().await?.error_for_status()?.json().await?;
    match response.get("error") {
        Some(error) => Err(format!("Deezer: {error}").into()),
        None => Ok(response),
    }
}

/// Some services refuse requests without a user agent.
fn http_client() -> Client {
    Client::builder().user_agent("hitster-playlists").build().unwrap()
}

/// The YouTube video Odesli (song.link) links to a Spotify track.
async fn odesli_youtube(
    client: &Client,
    spotify_id: &str,
) -> Result<FinalVideoResult, Box<dyn std::error::Error>> {
    let links: Value = client
        .get(format!("https://api.song.link/v1-alpha.1/links?url=spotify:track:{spotify_id}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let entity = &links["entitiesByUniqueId"][links["linksByPlatform"]["youtube"]["entityUniqueId"].as_str().unwrap_or_default()];
    let (Some(id), Some(title)) = (entity["id"].as_str(), entity["title"].as_str()) else {
        return Err(format!("no YouTube video for {spotify_id}").into());
    };
    Ok(FinalVideoResult {
        id: id.to_string(),
        title: title.to_string(),
        url: format!("https://www.youtube.com/watch?v={id}"),
        spotify_id: spotify_id.to_string(),
    })
}

const DATABASE_URL: &str = "https://hitster.jumboplay.com/hitster-assets/gameset_database.json";

fn gamesets(db: &Value) -> &[Value] {
    db["gamesets"].as_array().map_or(&[], |v| v.as_slice())
}

fn describe(sets: &[&Value]) -> String {
    sets.iter()
        .map(|s| format!("{} {}", s["sku"], s["gameset_data"]["gameset_name"]))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Replace the database at `database` by a new one and keep the sets it dropped.
pub async fn fetch(database: &str, file: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let current: Option<Value> = match std::fs::read(database) {
        Ok(b) => Some(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let bytes = match file {
        Some(f) => std::fs::read(f)?,
        None => {
            let r = Client::new().get(DATABASE_URL).send().await?.error_for_status()?;
            r.bytes().await?.to_vec()
        }
    };
    let new: Value = serde_json::from_slice(&bytes)?;
    let new_on = new["updated_on"].as_i64().ok_or("new data has no updated_on")?;
    if gamesets(&new).is_empty() {
        return Err("new data has no gamesets".into());
    }
    let Some(current) = current else {
        std::fs::write(database, &bytes)?;
        info!("Wrote {} ({} sets)", database, gamesets(&new).len());
        return Ok(());
    };
    let old_on = current["updated_on"].as_i64().ok_or("current data has no updated_on")?;
    if new_on == old_on {
        info!("Already current (updated_on {})", old_on);
        return Ok(());
    }
    if new_on < old_on {
        return Err(format!("new data (updated_on {new_on}) is older than current ({old_on})").into());
    }

    let skus = |db| -> HashSet<&str> { gamesets(db).iter().filter_map(|s| s["sku"].as_str()).collect() };
    let (old_skus, new_skus) = (skus(&current), skus(&new));
    let dropped: Vec<&Value> = gamesets(&current)
        .iter()
        .filter(|s| s["sku"].as_str().is_none_or(|k| !new_skus.contains(k)))
        .collect();
    let added: Vec<&Value> = gamesets(&new)
        .iter()
        .filter(|s| s["sku"].as_str().is_none_or(|k| !old_skus.contains(k)))
        .collect();

    let mut dropped_file = None;
    if !dropped.is_empty() {
        let dir = std::path::Path::new(database).parent().unwrap_or(".".as_ref());
        let path = dir.join(format!("dropped-{old_on}.json"));
        let mut doc: Value = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                serde_json::json!({ "updated_on": old_on, "gamesets": [] })
            }
            Err(e) => return Err(e.into()),
        };
        let have: HashSet<String> = gamesets(&doc).iter().filter_map(|s| s["sku"].as_str().map(String::from)).collect();
        let list = doc["gamesets"].as_array_mut().ok_or("dropped file has no gamesets")?;
        list.extend(dropped.iter().filter(|s| !s["sku"].as_str().is_some_and(|k| have.contains(k))).map(|s| (*s).clone()));
        std::fs::write(&path, serde_json::to_string_pretty(&doc)? + "\n")?;
        dropped_file = Some(path);
    }
    std::fs::write(database, &bytes)?;

    info!("updated_on: {} -> {}", old_on, new_on);
    info!("sets: {} -> {}", gamesets(&current).len(), gamesets(&new).len());
    info!("added {}: {}", added.len(), describe(&added));
    info!("dropped {}: {}", dropped.len(), describe(&dropped));
    if let Some(p) = dropped_file {
        info!("dropped sets saved to {}", p.display());
    }
    Ok(())
}
