## [download for windows (x64)](https://github.com/arthiccc/blitzkit-rust/releases/download/0.2.7/blitzkit-rust.exe)

every wotb tank stat, offline. reads ur own game files. free, open source, no account, works offline.

| file | [`blitzkit-rust.exe`](https://github.com/arthiccc/blitzkit-rust/releases/download/0.2.7/blitzkit-rust.exe), about 17 MB |
|---|---|
| **runs on** | windows 10 or 11, 64-bit (x64) |
| **needs** | world of tanks blitz from **steam** |
| **install** | none, it's one file. put it anywhere |
| **built by** | github, straight from [this code](https://github.com/arthiccc/blitzkit-rust). see the [build log](https://github.com/arthiccc/blitzkit-rust/actions/workflows/build.yml) |
| **checksum** | github shows the sha256 next to the exe, under assets at the bottom of this page |

**1.** download the exe
**2.** open it. it finds ur steam blitz folder by itself
**3.** pick a tank

> **windows says "windows protected your pc"?** that's cuz the exe isn't signed (certificates cost money). click **more info**, then **run anyway**. rather not? the code is all here, build it urself w/ `cargo build --release`

doesn't work w/ the microsoft store version, phones or mac.

![switching shells on the IS-7 and watching penetration at 50, 100, 200 and 300 m change](https://raw.githubusercontent.com/arthiccc/blitzkit-rust/main/docs/pen.gif)

## new in 0.2.7

**[ tankopedia ]**
- pen at **50, 100, 200 and 300 m**, for every shell. it was only at 500 m before, and nobody shoots that far on these maps
- the game files only have pen up close and at 500 m. the rest is worked out: full pen up to 100 m, then a straight line down

## from 0.2.6

**[ armor ]**
- see any tank w/ **3 Gun Marks** before u grind for them. armor tab, **Textured**, then **3 Gun Marks**
- the game's own art and spot on the barrel: stars, stripes, axes. legendary camos move them, just like in game
- low tier tanks don't have the button, the game has no marks for them

## from 0.2.5

**[ app ]**
- new logo: a tank commander, sketch style

## from 0.2.4

**[ tankopedia ]**
- the spotting map now counts **ur camouflage** (+2 to +4% concealment, by class) and the **Camouflage crew skill**, 0 to 7
- the skill starts maxed (7). it remembers both, so set them once

## from 0.2.3

**[ tankopedia ]**
- added **how far they spot u**: put ur tank on the map, ur mouse is the enemy. every map is there
- shows sitting still, driving, fired in the open and fired from an opaque bush
- the enemy is the average tank u meet at ur tier w/ optics on. change tier, class, gear or type a view range
- what a bush hides is an estimate (50%, u can drag it). the game files don't say

**[ app ]**
- the app has its own icon now, on the desktop and in the taskbar

## from 0.2.2

**[ armor ]**
- added tracks and wheels. a shell loses their armor once (20 mm on the IS-7) and flies on
- added a Tracks toggle, off = see the hull behind them
- "x% of hits go in", best angle and the tank guides now count tracks

**[ ping ]**
- added a Ping tab: the game's servers next to ur router and the internet, and where the lag comes from
- it knows when a VPN is on, and tells u if ur connection is better with or without it
- it only uses the internet after u press Start. everything else still works offline

**[ tankopedia ]**
- added track repair time, w/ and w/o the maxed Repairs skill
- Toolbox and Protective Kit now show the seconds they save
- fixed the guide picking Enhanced Tracks to get moving sooner. that's Toolbox, Enhanced Tracks only repair to full HP

**[ tank list ]**
- added sort by track repair
- fixed "test / removed" only adding tanks to the list. it now shows just those

## from 0.2.1

- **drag the turret and gun** w/ ur mouse, armor updates as u aim. double-click = straight
- guns stop at their real limits, also the tighter ones some have over the front (E 50: 5° down, not 8°)

## from 0.2.0

- **textured tanks + legendary camos** in 3d, w/ their extra parts
- **replays**: watch ur battles from above, w/ both teams' hp + damage
- **map heatmaps** from ur own replays
- **gun block**: what the barrel really stops, and the best position for every tank
- **armor heatmap**, hull down + face hug views, best angle button
- **best setup** for every tank, every pick says why
- **sort by any stat**, find tanks by mechanic, search that forgives typos
- **crew voices**: play every line in the game

## good to know

- no module or crew locations, the game files don't have them
- map heatmaps can be ~15 m off near the edges
- textured view has no moving parts or light effects

**something broken?** [open an issue](https://github.com/arthiccc/blitzkit-rust/issues/new) w/ the tank name + a screenshot.

**like it?** i'm **rly** in game (asia server), **weeplmns** on discord. just a ty is fine, makes my day.

built w/ Claude. inspired by [BlitzKit](https://github.com/blitzkit/blitzkit) and uses some of its code (AGPL-3.0). not made by or linked to wargaming.
