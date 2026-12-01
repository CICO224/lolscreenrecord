<img src="assets/icon.svg" width="64" height="64" alt="">

# lolscreenrecord

Created in [T3 Code](https://t3.codes).

## Usage

Needs Python 3.10+ and, for steps 2 and 3, [FFmpeg](https://ffmpeg.org) on PATH (`winget install Gyan.FFmpeg`).
Run League in **Borderless** or **Windowed** mode. Exclusive fullscreen records as a black screen.

```powershell
# Step 1: print live kill events (start it before or during a match)
python -m lolrec events

# Step 2: record each full game to recordings\game_<timestamp>.mkv
python -m lolrec record

# Step 3: keep a 60s replay buffer and save a clip of each of your kills
python -m lolrec replay --pre 15 --post 5 --assists
```

Useful options: `--encoder h264_nvenc` (NVIDIA GPU encoding), `--fps 60`,
`--audio-device "Stereo Mix (Realtek(R) Audio)"` (list devices with
`ffmpeg -list_devices true -f dshow -i dummy`), `--source "title=League of Legends (TM) Client"`.
