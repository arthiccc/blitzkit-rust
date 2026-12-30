<a href="https://github.com/arthiccc/blitzkit-rust/releases/latest/download/blitzkit-rust.exe"><img align="right" src="docs/download.png" width="310" alt="blitzkit-rust.exe, for windows 10 or 11, 64-bit (x64), 17 MB"></a>
<img src="assets/icon.png" width="96" alt="">

# blitzkit-rust

no installer, just the exe. needs the **steam** version of wotb on the same pc. sha256 and what's new are on the [latest release](https://github.com/arthiccc/blitzkit-rust/releases/latest), and it's built by github actions from the code here.

[![build](https://github.com/arthiccc/blitzkit-rust/actions/workflows/build.yml/badge.svg)](https://github.com/arthiccc/blitzkit-rust/actions/workflows/build.yml)

**every wotb tank stat. offline. one exe.**

ur pc already has all the data. it's sitting in ur blitz folder, so this just reads it. no server, no account, works w/o internet. new patch drops? reopen the app, done.

think [BlitzKit](https://github.com/blitzkit/blitzkit) but as a rust desktop app that lives on ur pc. built w/ Claude.

![Legendary camos in full 3D. Armor heatmap for any shell and angle. Grab the turret and gun. Hull down and face hug views. Pen or bounce. The best angle. Gun block. Best setup. One file, no account, works offline. A guide for every tank. Sort by anything. Every stat ranked. Search that gets you, typos and all. 14 tank mechanics to filter by. Any module, any shell. 0 bytes uploaded. Relive every battle from above. HP and damage of both teams. Map heatmaps from your own replays. 6 tanks side by side. 36 crew voice moments.](docs/features.webp)

![dragging a tank on the map to see how far away it gets spotted](docs/camo.gif)

![turning the IS-7's armor, tracks on and off](docs/tracks.webp)

![dragging the turret and gun of a Sheridan in its legendary camo](docs/drag.webp)

![watching a replay from above](docs/replay.webp)

full 49s demo: [docs/demo.mp4](docs/demo.mp4) (recorded on a test copy w/ 17 us tanks, ur install shows all of them, older ui)

<details>
<summary><b>the full list</b> (click)</summary>

![armor heatmap](docs/heatmap.png)

![tankopedia](docs/tankopedia.png)

**filters**
- icon tiles like the game's own tank filter: tier, class, tech tree/premium/collector, nation, single shot/autoloader/autoreloader
- find tanks by mechanic: concealment in movement, phantom crew, combat stabilization, tracer shells, reserve shell...
- find tanks by their mad games + uprising skills
- search that gets u: `e100` finds E 100, `skoda` finds Škoda, typos are ok. best match first, enter opens it
- sort by any stat (dpm, pen, reload, speed, camo, credits...), std, premium or HE shell, best or worst first. number shows next to each tank
- one button clears everything, ur open tank stays open

**tankopedia**
- mode skills + tank mechanics on every tank page, hover for the game's own text
- **credit coefficient** of tech tree tanks, before + after enrichment (how: below)
- price, sell price, research xp, tank id, full tech tree line w/ total xp + credits
- any module combo, any shell, stock/top in one click
- garage style loadout w/ the game's own icons (read from ur install). click to fit, hover to see what changes, for every shell not just the picked one
- **best setup** for every tank: full equipment/provisions/consumables, 3 goals (all-round, damage, survival), one click or auto. every pick says why
- short guide per tank: how to trade, hull-down or not, best hull angle, which shell when
- setup + all stats fit on a 1080p screen, no scrolling
- dpm, alpha, pen (+ @50/100/200/300m), reload, clip/autoreloader (time per shell), aim, disp + every penalty, gun dep/elev + rear
- speed, p/w per terrain, traverse, hp, view range, camo (still/moving/shooting), crew
- **how far they spot u**: put ur tank on the map, ur mouse is the enemy. still, driving, fired in the open, fired from an opaque bush, against the average IX-X or VIII-IX tank w/ optics. counts ur camouflage, Camouflage Net and Camouflage crew skill. 36 maps to pick from
- track repair time, w/ + w/o the maxed Repairs skill, same as the garage
- every stat ranked vs same tier + class, same tier, or all tanks

**armor inspector**
- heatmap: armor the shell has to beat at that angle vs its pen. rotate and it updates
- shoot it w/ its own gun or a typical light/medium/heavy/td of the tier, standard or premium ammo
- "x% of hits go in from here" + a best angle button that turns the hull for u
- hull down + face hug views: gun at its real max angle, camera where the enemy's gun is. face hug: pick a low, tall or real enemy tank, gun heights are from the game files
- **grab the turret or gun and drag it**, stops at the gun's real limits. double-click = straight
- **gun block**: the barrel's real hitbox, sliders for gun + turret, and the best block position for every tank. shows what the barrel stops from the enemy's view
- **wiggle**: how far to swing the hull + turret, played at the tank's real turn speed. only tells u to swing if it beats standing at the best angle
- **bait**: can ur tank bait shots at a corner? rear first or nose first, the hull angle, how far to roll out before it opens up. played from the enemy's view
- **every camo + attachment** on the textured tank: standard to legendary, tournament, veteran, rating, animated ones move. searchable, only what that tank can wear
- **tracks + wheels** count too: the shell loses their armor once and flies on
- toggle primary armor, spaced armor, mantlet, barrel, tracks
- the tank's real collision model from the game files. drag to rotate, scroll to zoom
- pen or bounce view: green pens, red doesn't, magenta bounces, orange HE splash
- hover any plate: thickness, angle, effective armor, 2/3 caliber rule, % to pen

**compare**
- up to 6 tanks side by side, best stat goes green

**duel**
- two tanks: who sees who first, who wins and w/ how much HP left, how many frontal shots really pen, how fast they pick up speed
- modules, equipment, provisions, consumables, cover and crew skills for each side
- top 10 duelists of every tier, w/ a type filter

**crew voices**
- every crew line in the game, playable: 36 situations, ~150 clips per language
- grouped by nation + country (polish crew for polish tanks, girls und panzer etc). ▶ Crew button on every tank page
- read + decoded from ur own install, no sound files in this repo

**replays**
- finds ur replays by itself (or drop a `.wotbreplay` on the window). the game's own 32 demo replays are in there too
- watch the battle from above: every tank, turret, shot, hit, kill + hp, 1x to 8x. timeline marks who died when
- both teams w/ hp, damage, kills at any second. click a tank for its whole path
- battle report: damage, assist, blocked, hits, pens, bounces, xp, credits

**maps**
- every map w/ starting spots
- heatmaps from ur own replays: damage dealt from, damage taken, shots, where tanks go, deaths. for u, allies, enemies, by class
- all local, nothing gets uploaded

**textured view + camos** (armor tab, **Textured**)
- the tank w/ its real paint, turn it, zoom it, hull down etc
- list on the right = everything it can wear. legendary camos come w/ their extra parts and the name it gets in battle
- **3 Gun Marks**: what the barrel looks like once u get there. game's own art, right spot for every gun and camo
- no moving parts or light effects, and number plates are left off

**ping**
- the game's own server list (asia, eu, na, every cluster), next to ur router + the internet
- tells u where lag comes from: ur wifi, ur internet line, ur vpn, one server or all of them
- vpn on? turn it on or off while it runs and it says if that made it better or worse
- ping, loss, jitter + a graph, last minute or last 10. leave it on while u play, look after
- the only part that uses the internet, and only after u press Start. 1 byte pings, ~20 KB a minute

</details>

## how

```
blitz folder -> .dvpl -> crc check + lz4 -> xml/yaml -> rust -> egui
```

every `.dvpl` ends w/ a 20 byte footer (orig size, packed size, crc32, type, "DVPL"). cut it, decompress, it's plain xml. 3d models are DAVA `.sc2`/`.scg`, reader ported from blitzkit. one thread per nation.

## the credit coefficient thing

wg never shows it and it's not in the game files. but there's a number called `enrichmentBoost`, only on tanks u can enrich. turns out it's

```
enriched % / base %   (rounded to 4 decimals, both whole numbers)
```

IS-7 says 1.6625. in the usual tier X range the only whole percent that gives that is **80% -> 133%**. Maus 1.4719 = 89 -> 131. IS-4 1.6265 = 83 -> 135.

checked on 77 tier VIII-X tanks vs a [player measured list](https://steamcommunity.com/sharedfiles/filedetails/?id=3632935990): 76 fit, luck would give ~7. on 56 of them only one number is possible, and it was the measured one 56/56.

what it can't do:
- premium, collector + reward tanks can't be enriched = no number in the files, app says so
- round ratios like 1.6 fit a few bases. measured list picks one, if it's not on there the app shows all options on hover
- tier VII and below: only 9 of 21 fit the list, so the app shows the base only when both agree
- this is the coefficient, not the full credits per battle formula. that one is still unknown

## how gun blocking works

the barrel is its own piece w/ its own armor. from the game's rules file:

- it takes a flat amount off the shell, angle doesn't matter: IS-7 60 mm, Vz. 55 100 mm, Sheridan 20 mm
- the shell **doesn't stop there**, it flies on w/ less pen. so it only blocks if what's behind it can hold the rest
- HE goes off on it. HEAT also loses half its pen per meter after it
- 33% chance it damages ur gun

that's why it feels random: same barrel, but over a thick plate it saves u and over a thin one it doesn't.

the barrel shape comes from the tank's model, the one named piece w/o mantlet + decorations. the game keeps its own box around each gun, and on all 10 tanks checked it ends where that piece ends (3 cm off at worst). the server has the final say on hits, and the files also let shells bounce off barrels, which the app doesn't count.

## run it

**1.** [download blitzkit-rust.exe](https://github.com/arthiccc/blitzkit-rust/releases/latest/download/blitzkit-rust.exe) and put it anywhere

**2.** open it. windows may say it "protected your pc" cuz the exe isn't signed: click **more info**, then **run anyway**

**3.** pick a tank

what changed in each version is on the [releases page](https://github.com/arthiccc/blitzkit-rust/releases). want the newest build before it's released? sign in to github, open the latest green run in [actions](https://github.com/arthiccc/blitzkit-rust/actions/workflows/build.yml), and grab `blitzkit-rust-windows` at the bottom.

if it doesn't find the game by itself, paste the folder's path. it's the one w/ `wotblitz.exe` inside.

only tested w/ the **steam** version of the game. the microsoft store version isn't supported and won't be.

build urself: `cargo build --release` (linux needs `libasound2-dev`). or don't, github actions builds the exe on every push.

## notes

- best setup is math from the tank's own numbers + its armor model shot w/ the tier's middle gun. not winrate data, not what pros run. where the numbers can't decide it's a rule of thumb
- numbers = base game values + whatever equipment/provisions/consumables u pick
- numbers assume a 100% crew, food + vents count. crew skills not in yet (only Repairs, for track repair time), so garage numbers can be ~1% off
- module + crew positions aren't in the client files, so armor tab lists their hp + damage chance instead, w/ links to wotinspector + blitzkit's module view
- autoreloader dpm = long fight, always firing the shell that comes back fastest
- mechanics aren't listed per tank in the files, so each one is found by the data behind it. track regenerator + werewolf defense have no data, those 2 are set by name. low tier autocannons that fire 2 per press count as double shot
- replays: format worked out from the game's own demo replays (11.22), 32/32 read. older versions may not play back
- a replay only knows what ur team saw, so unspotted enemies sit still, faded. xp, credits, assist + blocked come from the result file inside the replay
- result files are read after published notes, tested on a made-up one, not a real one yet
- how much ground a minimap covers isn't in the files. measured on 2 maps by laying tank tracks over the roads, the rest use the average, so spots can be off by ~15 m near the edges
- game data belongs to wargaming. none of it is in this repo, the app only reads ur own install

## nerd stats

| | |
|---|---|
| rust | ~9,400 lines (no blanks/comments), 25 files |
| `unsafe` | 2 blocks, windows calls for the ping tab |
| direct deps | 10: eframe, lz4_flex, miniz_oxide, roxmltree, serde_json, crc32fast, image-webp, ww2ogg, lewton, rodio |
| crates in Cargo.lock | 451 (mostly egui + wgpu) |
| windows build | ~6.3 MB zipped, CI builds it every push |
| formats decoded | dvpl, xml, yaml, sc2, scg, packed webp atlases, wwise bnk + wem, wotbreplay |
| 3d renderer | cpu rasterizer, z-buffer + per-pixel plate id for hover. no shaders, no gpu needed |
| loading | one thread per nation |
| collision models tested | 18/18 tanks, all 9 nations, 0 parse errors |
| tests | 48 (most run against a real game install) |
| game data in repo | 0 bytes |

## say hi

i'm **rly** in game (asia server), **weeplmns** on discord. just a ty is fine, makes my day.

## license

AGPL-3.0, same as blitzkit. the model reader (`src/dava.rs`), camo loading (`src/skins.rs`, `src/decal.rs`) and pen math (`src/armor.rs`) are ported from blitzkit, credit to them.
