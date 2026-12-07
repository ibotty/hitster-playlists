use crate::csv_parser::{self, read_csv, write_csv};
use crate::record::Record;
use crate::song::Song;
use log::debug;
use rayon::iter::{IntoParallelIterator, IntoParallelRefIterator, ParallelIterator};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;

#[derive(Deserialize, Debug)]
struct VideoResponse {
    items: Vec<VideoItem>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct VideoItem {
    id: String,
    snippet: Option<VideosSnippet>,
    status: Option<Status>,
    content_details: Option<ContentDetails>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideosSnippet {
    title: String,
}
#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct ContentDetails {
    region_restriction: Option<RegionRestriction>,
}

#[derive(Deserialize, Debug)]
struct RegionRestriction {
    blocked: Option<Vec<String>>,
    allowed: Option<Vec<String>>,
}
#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Status {
    embeddable: bool,
    upload_status: String,
}
#[derive(Debug, Deserialize)]
pub struct SearchResponse {
    pub items: Vec<SearchItem>,
}

#[derive(Debug, Deserialize)]
pub struct SearchItem {
    pub id: SearchId,
    pub snippet: SearchSnippet,
}

#[derive(Debug, Deserialize)]
pub struct SearchSnippet {
    pub title: String,
}

#[derive(Debug, Deserialize)]
pub struct SearchId {
    #[serde(rename = "videoId")]
    pub video_id: String,
}

#[derive(Debug)]
pub enum Issue {
    MissingField(String),
    InvalidUrl(String),
    HashMismatch,
    PlaceholderYear,
    EmptyYoutubeTitle,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::MissingField(field) => write!(f, "missing field: {}", field),
            Issue::InvalidUrl(url) => write!(f, "invalid URL: {}", url),
            Issue::HashMismatch => write!(f, "hash mismatch"),
            Issue::PlaceholderYear => write!(f, "placeholder year (0 or 6666)"),
            Issue::EmptyYoutubeTitle => write!(f, "empty Youtube-Title"),
        }
    }
}

#[derive(Debug)]
pub struct CompletenessReport {
    pub file: String,
    pub game: String,
    pub actual_cards: usize,
    pub issues: Vec<Issue>,
}

impl CompletenessReport {
    pub fn is_ok(&self) -> bool {
        self.issues.is_empty()
    }
}

fn check_song(song: &Song) -> Vec<Issue> {
    let mut issues = Vec::new();

    if song.title.trim().is_empty() {
        issues.push(Issue::MissingField("Title".into()));
    }
    if song.artist.trim().is_empty() {
        issues.push(Issue::MissingField("Artist".into()));
    }
    if song.url.trim().is_empty() {
        issues.push(Issue::MissingField("URL".into()));
    }
    if song.hashed.trim().is_empty() {
        issues.push(Issue::MissingField("Hashed Info".into()));
    }
    if song.youtube_title.trim().is_empty() {
        issues.push(Issue::EmptyYoutubeTitle);
    }

    if song.year == 0 || song.year == 6666 {
        issues.push(Issue::PlaceholderYear);
    }

    if song.get_yt_id().is_none() && !song.url.trim().is_empty() {
        issues.push(Issue::InvalidUrl(song.url.clone()));
    }

    if !song.hashed.trim().is_empty() && !song.check_hash() {
        issues.push(Issue::HashMismatch);
    }

    issues
}

fn check_set_local(file: &str, folder: &str) -> (Vec<Song>, Vec<Issue>) {
    let path = format!("{}/{}", folder.trim_end_matches('/'), file);
    let songs: Vec<Song> = match read_csv(&path) {
        Ok(data) => data,
        Err(e) => {
            log::error!("skipping {} could not be read: ({})", file, e);
            return (Vec::new(), vec![Issue::MissingField(format!("read error: {}", e))]);
        }
    };

    let issues: Vec<Issue> = songs.iter().flat_map(check_song).collect();
    (songs, issues)
}

pub fn check_set(file: &str, folder: &str) -> CompletenessReport {
    let (songs, issues) = check_set_local(file, folder);
    CompletenessReport {
        file: file.to_string(),
        game: String::new(),
        actual_cards: songs.len(),
        issues,
    }
}

pub async fn check_all(
    sets: &[Record],
    folder: &str,
    country: &str,
    api_check: bool,
) -> (Vec<CompletenessReport>, HashMap<String, Vec<String>>) {
    println!("DEBUG: check_all started with {} sets", sets.len());
    let mut all_songs: Vec<(String, Song)> = Vec::new();

    println!("DEBUG: about to par_iter reports");
    let mut reports: Vec<CompletenessReport> = sets
        .iter()
        .map(|set| {
            let path = format!("{}/{}", folder.trim_end_matches('/'), set.file);
            let songs: Vec<Song> = read_csv(&path).unwrap_or_else(|e| {
                log::error!("skipping {} could not be read: ({})", set.file, e);
                Vec::new()
            });
            let count = songs.len();
            let issues: Vec<Issue> = songs.iter().flat_map(check_song).collect();
            CompletenessReport {
                file: set.file.clone(),
                game: set.game.clone(),
                actual_cards: count,
                issues,
            }
        })
        .collect();

    println!("DEBUG: reports collected. Gathering all songs sequentially");
    for set in sets {
        let path = format!("{}/{}", folder.trim_end_matches('/'), set.file);
        let songs: Vec<Song> = read_csv(&path).unwrap_or_default();
        for song in songs {
            all_songs.push((set.file.clone(), song));
        }
    }
    
    println!("DEBUG: all_songs gathered ({} songs total). Finding duplicates", all_songs.len());

    let mut id_map: HashMap<String, Vec<String>> = HashMap::new();
    for (file, song) in &all_songs {
        if let Some(id) = song.get_yt_id() {
            id_map.entry(id).or_default().push(file.clone());
        }
    }

    let duplicates: HashMap<String, Vec<String>> = id_map
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .collect();

    println!("DEBUG: Duplicates found: {}", duplicates.len());

    let unique_ids: Vec<String> = {
        let mut seen = std::collections::HashSet::new();
        all_songs
            .iter()
            .filter_map(|(_, song)| {
                let id = song.get_yt_id()?;
                if seen.insert(id.clone()) {
                    Some(id)
                } else {
                    None
                }
            })
            .collect()
    };
    
    println!("DEBUG: Unique IDs found: {}", unique_ids.len());

    if api_check && !unique_ids.is_empty() {
        println!("DEBUG: Running API check");
        let checker = Checker::new();
        let country = country.to_string();
        let mut unavailable: HashMap<String, bool> = HashMap::new();
        for chunk in unique_ids.chunks(50) {
            let id_refs: Vec<&str> = chunk.iter().map(|s| s.as_str()).collect();
            match checker.check_availability(id_refs, &country).await {
                Ok(results) => {
                    for (id, available) in results {
                        if !available {
                            unavailable.insert(id, true);
                        }
                    }
                }
                Err(e) => log::error!("API check failed: {}", e),
            }
        }

        for report in &mut reports {
            let path = format!("{}/{}", folder.trim_end_matches('/'), report.file);
            let songs: Vec<Song> = read_csv(&path).unwrap_or_default();
            for song in &songs {
                if let Some(id) = song.get_yt_id() {
                    if unavailable.contains_key(&id) {
                        report.issues.push(Issue::InvalidUrl(format!(
                            "unavailable in {}: {}",
                            country, song.url
                        )));
                    }
                }
            }
        }
    }

    (reports, duplicates)
}

pub fn generate_hashes(filename: &str, input_folder: &str, output_folder: &str) {
    let path = format!("{}/{}", input_folder.trim_end_matches('/'), filename);

    let records: Vec<Song> = match read_csv(&path) {
        Ok(data) => data,
        Err(e) => {
            log::error!("skipping {} could not be read: ({})", filename, e);
            return;
        }
    };

    let path = format!("{}/{}", output_folder.trim_end_matches('/'), filename);
    let new_records: Vec<Song> = records
        .into_par_iter()
        .map(|mut record| {
            record.hashed = record.generate_hash();
            record
        })
        .collect();

    if let Err(e) = write_csv(&path, &new_records) {
        eprintln!("Error while writing csv file: {}", e);
    }
}

pub struct Checker {
    api_key: String,
    pub client: reqwest::Client,
}
impl Checker {
    pub fn new() -> Self {
        dotenv::dotenv().ok();
        let api_key = std::env::var("API_KEY").expect("API_KEY nicht gefunden");
        Self {
            api_key,
            client: reqwest::Client::new(),
        }
    }

    pub async fn check_availability(
        &self,
        video_ids: Vec<&str>,
        country_code: &str,
    ) -> Result<HashMap<String, bool>, Box<dyn std::error::Error>> {
        let ids_param = video_ids.join(",");
        let url = format!(
            "https://www.googleapis.com/youtube/v3/videos?part=contentDetails,status&id={}&key={}",
            ids_param, self.api_key
        );
        let resp = self.client.get(&url).send().await?;
        let status = resp.status();
        let body = resp.text().await?;

        debug!("HTTP status: {status}");
        debug!("Body: {body}");
        let response: VideoResponse = serde_json::from_str(&body)?;
        let mut videos: std::collections::HashMap<String, bool> = response
            .items
            .par_iter()
            .map(|item| {
                let mut is_available = true;

                if let Some(details) = &item.content_details {
                    if let Some(restriction) = &details.region_restriction {
                        if let Some(blocked) = &restriction.blocked {
                            if blocked.contains(&country_code.to_string()) {
                                is_available = false;
                            }
                        }
                        if let Some(allowed) = &restriction.allowed {
                            if !allowed.contains(&country_code.to_string()) {
                                is_available = false;
                            }
                        }

                        if let Some(status) = &item.status {
                            if !status.embeddable || status.upload_status != "processed" {
                                is_available = false;
                            }
                        }
                    }
                }

                (item.id.clone(), is_available)
            })
            .collect();
        for id in video_ids {
            videos.entry(id.to_string()).or_insert(false);
        }
        Ok(videos)
    }
    pub async fn update_song_url(&self, song: &mut Song) -> Result<bool, reqwest::Error> {
        let query = format!("{} - {}", song.artist, song.title);

        let url = match reqwest::Url::parse_with_params(
            "https://www.googleapis.com/youtube/v3/search",
            &[
                ("part", "snippet"),
                ("type", "video"),
                ("maxResults", "1"),
                ("q", query.as_str()),
                ("key", self.api_key.as_str()),
            ],
        ) {
            Ok(u) => u,
            Err(_) => return Ok(false),
        };

        let resp: SearchResponse = self
            .client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        let Some(first) = resp.items.first() else {
            return Ok(false);
        };

        song.url = format!("https://www.youtube.com/watch?v={}", first.id.video_id);
        song.youtube_title = first.snippet.title.clone();
        song.hashed = song.generate_hash();
        Ok(true)
    }
    pub async fn update_metadata(
        &self,
        songs: &mut [Song],
    ) -> Result<usize, Box<dyn std::error::Error>> {
        let mut id_to_indices: HashMap<String, Vec<usize>> = HashMap::new();
        let mut ids: Vec<String> = Vec::new();
        for (idx, song) in songs.iter().enumerate() {
            if song.check_hash() {
                debug!("Skiping {} ", song.title);
                continue;
            }

            let Some(id) = song.get_yt_id() else {
                continue;
            };

            if let Some(v) = id_to_indices.get_mut(&id) {
                v.push(idx);
            } else {
                id_to_indices.insert(id.clone(), vec![idx]);
                ids.push(id);
            }
        }

        let mut updated = 0usize;

        for chunk in ids.chunks(50) {
            let ids_param = chunk.join(",");

            let url = reqwest::Url::parse_with_params(
                "https://www.googleapis.com/youtube/v3/videos",
                &[
                    ("part", "snippet"),
                    ("id", ids_param.as_str()),
                    ("key", self.api_key.as_str()),
                ],
            )?;

            let resp: VideoResponse = self
                .client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let returned_ids: std::collections::HashSet<String> =
                resp.items.iter().map(|item| item.id.clone()).collect();

            for id in chunk {
                if !returned_ids.contains(id) {
                    log::warn!("YouTube API did not return metadata for '{}'", id);
                }
            }
            for item in resp.items {
                let Some(indices) = id_to_indices.get(&item.id) else {
                    continue;
                };

                for &i in indices {
                    let song = &mut songs[i];

                    if let Some(snippet) = &item.snippet {
                        song.youtube_title = snippet.title.clone();
                    }

                    song.url = format!("https://www.youtube.com/watch?v={}", item.id);
                    song.refresh_hash();
                    updated += 1;
                }
            }
        }

        Ok(updated)
    }
}
