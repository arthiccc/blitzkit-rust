# blitzkit-rust

An offline tank stats viewer for World of Tanks Blitz, written in Rust with egui.
Inspired by [BlitzKit](https://github.com/blitzkit/blitzkit), but it shares no code with it.
It reads the data straight from your local game install, so it needs no servers and no internet.

Built with Claude.

Licensed under AGPL-3.0, the same license as BlitzKit. The `.sc2`/`.scg` model reader
in `src/dava.rs` is a Rust port of BlitzKit's reader (`packages/core/src/streams`).

## What it does

- Finds your Blitz install (Steam libraries, or paste the folder path)
- Decodes the game's `.dvpl` files (LZ4 + CRC32 footer)
- Lists every tank with tier, class, nation and tech tree / premium filters

### Tankopedia

- Overview: nation, class, tier, type, purchase and sale price, research XP, tank ID
- Tech tree line from tier I with total XP and credits, plus what the tank leads to
- Stock / top / any module setup, any shell
- Equipment (per-tank preset from the game files), provisions and consumables,
  with their effects applied to the numbers
- Firepower: DPM, damage, module damage, pen (and at 500 m), reload, clip and
  autoreloader info, caliber, normalization, ricochet, velocity, range, ammo,
  aim time, dispersion and all dispersion penalties, gun and rear depression/elevation
- Maneuverability: speed, engine power, weight, power to weight per terrain,
  terrain resistance, turret and hull traverse per terrain
- Survivability: health (hull + turret), fire chance, view range, camo still,
  moving and while shooting, crew
- Each stat ranked against tier + class, the whole tier, or all tanks
- Armor angle calculator for the chosen shell (normalization, ricochet)

### Armor inspector

- The tank's real collision model from the game, rotatable and zoomable
- Colored by whether your chosen shell gets through at that angle: green pens,
  red doesn't, magenta ricochets, orange is HE splash, spaced armor shown on top
- Or colored by raw thickness
- Hover any plate for thickness, impact angle, effective armor, the 2- and
  3-caliber rules and the chance to pen
- Penetration math ported from BlitzKit's armor shaders

### Compare

- Up to 6 tanks side by side, best value highlighted

## Download

Grab `blitzkit-rust.exe` from the latest release, or from the artifacts of the latest
`build` workflow run. Then run it and point it at the folder that has `wotblitz.exe`.

## Build it yourself

```
cargo build --release
```

## Notes

- Numbers start from the base values in the game files. Equipment, provisions and active
  consumables are applied when you pick them. Crew skills and crew level boosts
  (ventilation, rations) are not modeled yet.
- DPM for autoreloaders uses the average of their per-shell reloads.
- Game data belongs to Wargaming. Nothing from the game is in this repo; the app reads your own install.
