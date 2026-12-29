every wotb tank stat, offline. reads ur own game files. free, open source, no account.

| | |
|---|---|
| **file** | [blitzkit-rust.exe](https://github.com/arthiccc/blitzkit-rust/releases/download/0.2.10/blitzkit-rust.exe) |
| **runs on** | windows 10 or 11, 64-bit (x64). no arm, 32-bit, mac, linux or phone build |
| **size** | @SIZE@ |
| **type** | the app itself, not an installer or a zip |
| **signed** | no, so windows will warn u (see below) |
| **built by** | [github actions](https://github.com/arthiccc/blitzkit-rust/actions/workflows/build.yml), from [this code](https://github.com/arthiccc/blitzkit-rust/tree/0.2.10) |
| **sha256** | `@SHA256@` |

to check ur copy, run `Get-FileHash blitzkit-rust.exe` in powershell. it should give the same sha256.

**1.** download the exe, put it anywhere
**2.** open it. it finds ur steam blitz folder by itself
**3.** pick a tank

> **windows says "windows protected your pc"?** that's cuz the exe isn't signed (certificates cost money). click **more info**, then **run anyway**. rather not? the code is all here, build it urself w/ `cargo build --release`

**needs:** world of tanks blitz from **steam**, on the same pc. the microsoft store version doesn't work. if windows says `VCRUNTIME140.dll` is missing, install microsoft's [visual c++ x64 runtime](https://aka.ms/vs/17/release/vc_redist.x64.exe). it never writes to the game folder.

![the IS-7 rolling out from behind a wall to bait a shot, rear first and nose first, then a duel against the Leopard 1](https://raw.githubusercontent.com/arthiccc/blitzkit-rust/main/docs/bait.gif)

![picking animated camos and a snowman for the IS-7 from the list](https://raw.githubusercontent.com/arthiccc/blitzkit-rust/main/docs/camos.gif)

![the IS-7 swinging its hull with the turret staying on the enemy](https://raw.githubusercontent.com/arthiccc/blitzkit-rust/main/docs/wiggle.gif)

## new in 0.2.10

**[ armor ]**
- **Wiggle**: how far to swing the hull and turret in front of an enemy, played on the tank at the speed it really turns
- it checks if wiggling even helps, vs just standing at the best angle. vs its own AP the IS-7 goes from 0.44 to 0.33 m² open to an aimed shot, Object 263 from 0.72 to 0.29
- some tanks are better off standing still, and it says so. E 100: park at 30° and don't swing. light tanks: wiggling only shows more side
- swinging the turret rarely helps, mostly it's the hull
- worked out from the armor, for a level enemy in front who shoots at a random moment. the weakest spot stays weak, it's just smaller and harder to hold an aim on
- **Bait**: roll out from behind a wall and back, so he wastes his shot on armor that holds. says yes, risky or no for ur tank, rear first and nose first, w/ the hull angle and how far to roll out
- it plays from the enemy's view, w/ a small map from above. sliders to try ur own angle
- worked out from the armor, for a level enemy and a wall taller than u. he can still break ur track
- armor tab, **Textured**: every camo now, not just the legendary ones. standard, improved, special, clan, tournament, veteran, rating. search by name, or by what it is: `animated`, `special`, `attachment`, `animated moon`
- animated camos move. there's a switch if u want them still
- **attachments** too, on top of any camo
- only shows what that tank can actually wear in game. all from ur own game files
- not shown: the metal + bumpy finish some camos have, and moving parts on attachments
- a link to blitzkit's module view, next to the wotinspector one

**[ duel ]** new tab
- two tanks against each other: who sees who first, who wins + w/ how much HP left, and every number side by side
- **if every shot goes in**, and **front to front**, which counts how many frontal shots really pen
- clips and autoreloaders are counted right. pick the shell, setup, camo, bush, driving or just fired
- nobody misses and every shot does average damage, so it's a comparison, not a promise
- **Top 10**: the tanks that win the most duels, every tier, w/ a type filter. every tank of the tier fights every other one. click one to put it in ur duel
- it only tests dueling. speed, camo and how good players do in it don't count

**[ tankopedia ]**
- **how fast it picks up speed**, on hard, medium and soft ground. an estimate: how much rolling slows a tank isn't in the game files
- fixed: scrolling stuttered here too
- fixed: "leads to" showed the wrong XP when a tank can be researched from two others. Tiger I to Tiger II is 78,000, not 108,000
- every research route is listed now, w/ the one that costs the least XP marked

**[ scrolling ]**
- fixed: scrolling stuttered while an animated camo was playing. the tank is drawn on its own thread now
- camo and map pictures load in the background, so scrolling doesn't wait for ur disk
- the mouse wheel glides instead of jumping
- **hold the middle mouse button** and move to scroll any list or page. let go while moving and it slides on. two ways, pick in **Scrolling** at the top: like a scrollbar, or like a phone. speed is there too
- idea from the [Scroll Anywhere](https://addons.mozilla.org/firefox/addon/scroll_anywhere/) add-on

## from 0.2.9

**[ armor ]**
- face hug's **Pick a tank** has a search now. open it and type, enter picks the first one. `e100` finds E 100, typos are ok
- no more "the barrel is 0% of what they see" when the barrel points over them

## from 0.2.8

**[ armor ]**
- **Face hug** now lets u pick how high the enemy's gun is: low, middle, tall, or any real tank one tier up or down. it used to be always ur own height
- it matters a lot. the IS-7's upper plate holds its own AP against a low tank, but a tall one shoots down on it and the middle goes green
- gun heights come from the game files

## from 0.2.7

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
