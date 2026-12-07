# Updating the dataset

Needs `yt-dlp`, a YouTube API key in `.env` and a clean work tree. Commands: see the [README](../README.md#dataset-pipeline).

```
cargo run --release -- dataset fetch         # new database; "Already current": stop
cargo run --release -- dataset tracks        # all_songs.csv; rerun until nothing fails
cargo run --release -- dataset videos        # songs.jsonl; failures in errors.jsonl
cargo run --release -- dataset playlists     # rewrites output/
cargo run --release -- -i output hashes
git status --short output                    # untracked: new sets, modified: changed sets
cp output/hitster-<country>-<sku>.csv playlists/
cargo run --release -- validate
cargo run --release -- availability
cargo run --release -- dataset sets          # optional: playlists.csv
```

Commit `hitster-datasets/`, `all_songs.csv`, `songs.jsonl`, `errors.jsonl`, `output/`, `playlists/`.

## Check by hand

- Before copying a changed set: a playlist in `playlists/` that already differed from `output/` was maintained by hand.
- Card count against `current.json`: cards without track or video are missing without notice.
- Years are those of the Spotify release (late for reissues). `6666` or `0`: none found.
- Rows with ISRC `null` in `all_songs.csv`: the video comes from Odesli.

## Known problems

- Every "Hitster Original" set is written to `hitster-<country>.csv`: a second one per country overwrites the first.
- A country missing in `guess_country_code` (`src/dataset.rs`) ends up in the file name as it is.
- Odesli's free tier allows few requests per minute: rerun `dataset videos`.
