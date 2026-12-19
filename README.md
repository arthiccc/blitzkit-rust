# blitzkit-rust

**every wotb tank stat. offline. one exe.**

ur pc already has all the data. it's sitting in ur blitz folder. so why open a website that needs servers + donations to stay alive? this just reads the game files directly and shows u everything. no server, no internet, no account. new patch drops? reopen the app, done.

think [BlitzKit](https://github.com/blitzkit/blitzkit) but as a rust desktop app that lives on ur pc. built w/ Claude.

![armor inspector](docs/armor.gif)

![tankopedia](docs/tankopedia.gif)

full 49s demo: [docs/demo.mp4](docs/demo.mp4) (recorded on a test copy w/ 17 us tanks, ur install shows all of them)

## what u get

**tankopedia**
- price, sell price, research xp, tank id, full tech tree line w/ total xp + credits
- any module combo, any shell, stock/top in one click
- equipment, provisions, consumables. pick them and the numbers actually change
- dpm, alpha, pen (+ @500m), reload, clip/autoreloader, aim, disp + every penalty, gun dep/elev + rear
- speed, p/w per terrain, traverse, hp, view range, camo (still/moving/shooting), crew
- every stat ranked vs same tier + class, same tier, or all tanks
- armor angle calc for ur shell

**armor inspector** (new)
- the tank's real collision model from the game files. drag to rotate, scroll to zoom
- colored for ur shell: green pens, red doesn't, magenta bounces, orange HE splash
- hover any plate: thickness, angle, effective armor, 2/3 caliber rule, % to pen

**compare**
- up to 6 tanks side by side, best stat goes green

## how

```
blitz folder -> .dvpl -> crc check + lz4 -> xml/yaml -> rust -> egui
```

every `.dvpl` ends w/ a 20 byte footer (orig size, packed size, crc32, type, "DVPL"). cut it, decompress, it's plain xml. 3d models are DAVA `.sc2`/`.scg`, reader ported from blitzkit. one thread per nation.

## get it

grab `blitzkit-rust.exe` from releases (or the latest `build` run in actions). point it at the folder w/ `wotblitz.exe`. steam installs get found automatically.

build urself: `cargo build --release`. or don't, github actions builds the exe on every push.

## notes

- numbers = base game values + whatever equipment/provisions/consumables u pick
- crew skills not in yet, so blitzkit shows better reload etc (it assumes maxed crew)
- autoreloader dpm = avg of its per-shell reloads
- game data belongs to wargaming. none of it is in this repo, the app only reads ur own install

## license

AGPL-3.0, same as blitzkit. the model reader (`src/dava.rs`) and pen math (`src/armor.rs`) are ported from blitzkit, credit to them.
