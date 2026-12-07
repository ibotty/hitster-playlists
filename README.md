# songseeker-hitster-playlists

CSV files containing YouTube links for Hitster playing cards. This allows you to access the music for your game nights directly via YouTube.

## Credits & Background
This project is based on the original work by **Andreas Gruber**.

### Why this version?
The original data had become outdated and contained many dead links. This repository provides an updated version of the data to ensure your game nights run smoothly. 

I replaced the original Python code with **Rust**. Since I'm not a Python programmer and the original script was quite slow (as it didn't utilize the official API), this version is built for speed and reliability.

## Prerequisites
To run the scripts or update the data yourself, you need your own **YouTube API Key**.

1. Create a project in the [Google Cloud Console](https://console.cloud.google.com/).
2. Enable the **YouTube Data API v3**.
3. Create a file named `.env` in the root directory.
4. Add your key to the file:
   ```env
   API_KEY=YOUR_YOUTUBE_API_KEY_HERE
   ```

## Usage
`cargo run --release -- <command>`; global options: `-i/--input-folder`, `-o/--output-folder`, `-f/--file` (repeatable), `-l/--log-level`.

* `validate`: local checks of every card (exit 1 on failure)
* `check [--api]`: completeness report, optionally with YouTube availability
* `availability [-c DE]`: check availability (exit 1 if a video is blocked)
* `update-urls [-c DE]`: replace blocked videos
* `metadata`: update titles and durations
* `hashes`: recompute hashes

### Dataset pipeline
`dataset [--database hitster-datasets/current.json] <command>` builds the playlists from Hitster's set database, in four stages (plus `fetch`):

* `tracks`: Spotify IDs of the database -> title, artist, ISRC, year in `all_songs.csv` (via sp-api.dominikstahl.dev; if that refuses a track, via Spotify's embed page and Deezer)
* `videos`: rows of `all_songs.csv` -> YouTube video by ISRC, else by artist and title (yt-dlp), in `songs.jsonl`; `maybe` names what differs from the song (title, artist, length), failures in `errors.jsonl`
* `playlists`: database + `all_songs.csv` + `songs.jsonl` -> one playlist per set in `output/`
* `sets`: database -> set list `playlists.csv`

`fetch [--file <path>]` replaces `hitster-datasets/current.json` with a new database (downloaded from hitster.jumboplay.com, or read from `--file`), unless it has the same `updated_on`; older or invalid data is refused. Sets that are gone from the new database are saved to `dropped-<old updated_on>.json` next to it (same schema; sets already in it are not added twice).

`tracks` and `videos` only look up what is missing in their output file and append to it. `--all` redoes everything and rewrites the file; `--limit <n>` stops after n lookups.

The steps of an update are in [docs/update-dataset.md](docs/update-dataset.md).

## Content
The data includes all German Hitster cards from the original game, the [official Hitster website](https://hitstergame.com/de-de/), and the public playlist on [Spotify: Hitster - Deutsch](https://open.spotify.com/playlist/26zIHVncgI9HmHlgYWwnDi).

* **`playlists.csv`**: A list of playlist files and the names of the corresponding game editions.
* **CSV Files**: These contain the direct mapping of Hitster cards to functioning YouTube links.
