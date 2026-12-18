# blitzkit-rust

An offline tank stats viewer for World of Tanks Blitz, written in Rust with egui.
Inspired by [BlitzKit](https://github.com/blitzkit/blitzkit), but it shares no code with it.
It reads the data straight from your local game install, so it needs no servers and no internet.

Built with Claude.

## What it does

- Finds your Blitz install (Steam libraries, or paste the folder path)
- Decodes the game's `.dvpl` files (LZ4 + CRC32 footer)
- Lists every tank with tier, class, nation and premium filters
- Shows full stats for any module setup: damage, pen, DPM, reload, aim time,
  dispersion, gun depression, HP, speed, power-to-weight, traverse, view range, camo
- Compares up to 6 tanks side by side, best value highlighted

## Download

Grab `blitzkit-rust.exe` from the latest release, or from the artifacts of the latest
`build` workflow run. Then run it and point it at the folder that has `wotblitz.exe`.

## Build it yourself

```
cargo build --release
```

## Notes

- Numbers are the raw base values from the game files (no crew skills, equipment or consumables).
- DPM for autoreloaders uses the average of their per-shell reloads.
- Game data belongs to Wargaming. Nothing from the game is in this repo; the app reads your own install.
