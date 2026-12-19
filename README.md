# Territory Wars - State of Emergency

### Your chat just became a war room.

![A Territory Wars round in full swing](docs/gameplay.gif)

*15 seconds of a real demo round. Prefer video? [Watch the MP4](docs/gameplay.mp4).*

One comment picks a state. One heart fuels an army. One gift can flip the whole map.

Territory Wars turns your TikTok LIVE chat into a living, breathing map of the United States. Viewers comment their state to join, then cheer, spam hearts and send gifts while armies clash county by county. Borders move with every capture. Empires spill across state lines. And when the clock hits zero, only one state owns the map.

No browser. No lag. Just a big, bright, 9:16 screen built to keep a live chat watching.

## Why your chat will lose its mind

- **Every viewer gets a piece of the map.** Comment `Texas`, `California`, `New York`, or just `TX`, and that state lights up in its own color. Their avatar and name pop on screen. More joins mean more troops and a brighter glow.
- **The borders actually move.** The map is 3,140 county-sized pieces. Armies capture them one at a time, so you watch empires grow, break out of their home state and swallow their neighbors. Empty gray states are fair game too.
- **Something is always exploding.** Up to nine fights run at once. Tanks roll, jets scream overhead, nukes arc across the country, shields flash and counties change hands in real time. The camera cuts to the biggest fight and calls it: *Georgia attacking Florida*, with both troop counts on the banner.
- **Hearts are ammunition.** Every heart is a troop. Every 100 hearts drops a 100-troop bonus. Every 5,000 hearts launches a nuke. Chat spam is not just allowed, it is the strategy.
- **Gifts change the war.** A Rose can bring a dead state back from elimination. A Paper Crane sends a jet strike and raises a shield wall. A Galaxy nukes the land leader, or swats an incoming nuke out of the sky. Gifts sent early, or before a viewer picks a state, are saved and applied the moment they join.
- **Generosity gets a spotlight.** Every applied gift flashes a thank-you banner over the map: avatar, username, the gift they sent, and exactly what it did, like *"2,600 troops for Texas"*.

## The screen at a glance

| The opening bell | The battle for the map |
| --- | --- |
| ![Lobby](docs/screenshot-lobby.png) | ![Battle](docs/screenshot-battle.png) |
| **Gifts get a thank-you banner** | **Somebody takes the map** |
| ![Gift thank-you banner](docs/screenshot-gift.png) | ![Winner podium](docs/screenshot-winner.png) |

Around the map, viewers always know what is going on: the current matchup and troop counts, the countdown, a mini-map showing where the camera is, the top five states by land held, a live event feed, a scrolling ticker, the daily wins tally, and a plain-English hearts and gifts legend.

## How a round works

1. **The map waits in gray.** The top banner says it all: *Comment your State to join.* State names and borders are ready. Nobody owns anything yet.
2. **Chat builds the armies.** A state name or two-letter abbreviation joins the war. One state per viewer per round. Joining a state that is already claimed adds troops to that state instead. Joining now also scores a small foothold if an enemy already ate part of it.
3. **The horn sounds.** Five minutes on the clock. The strongest states attack the most, but any state can hit any neighbor, and size is no protection. Big armies capture land fast. Even fights turn into slow, grinding slugfests where both sides bleed troops. A state with no land left is eliminated.
4. **Land wins, not troops.** When the clock hits zero, the state holding the most counties takes the round. The winner gets a podium with its land total and top three contributors, the countdown rolls, the map resets, and the next war begins. Daily wins stack up under **Wins Today**.

## Hearts and gifts: every tap counts

| Send | What happens |
| --- | --- |
| ❤️ **1 heart** | **1 troop** for your state |
| ❤️ **100 hearts** | **100 more troops** for your state |
| ❤️ **5,000 hearts** | **Nuke** the land leader for your state |
| 🌹 **Rose** | **Revive a state.** Brings an eliminated state back into the fight |
| 🕊️ **Paper Crane** | **Jet strike** plus a shield wall for your state |
| 🌌 **Galaxy** | **Nuke or counter.** Nuke the land leader, or block an incoming nuke |

That is the whole key. It is built into the screen too, so new viewers learn the game in seconds. Any other gift is sorted by its coin value, so the fun works even when TikTok adds new gifts.

## Built to feel unreasonably smooth

- **Native desktop app, not a browser tab.** The map and every animation are drawn by the graphics card. It opens fast, stays smooth and captures cleanly.
- **Tested on real Windows 11.** The downloadable Windows build was run on a physical Windows 11 machine and worked out of the box. Linux builds are included too.
- **Made for 9:16.** It opens as a 1080 x 1920 vertical stage. Drop it into OBS as a Window Capture, or put it on a vertical monitor, and you are ready to stream.
- **Demo mode is one click.** Fake viewers join, spam hearts and send gifts, so you can watch a full round, test your overlays and practise your commentary before you go live. A fast demo round takes about 85 seconds.
- **Chat is a rally, not just a signup.** The first comment with a state name claims it. Every later comment naming that same state counts as 50 hearts worth of troops for the viewer's state, so viewers who do not send gifts or tap likes can still push their state forward.
- **Every moment has a sound.** Joins, hearts, gifts, captures, shields, jet strikes, nukes, revives, eliminations and the final countdown all have their own layered stereo sound effects built in. A dramatic human narrator also calls the action with varied lines, generically part of the build and generated with KIE Seed Audio, and ducks the effects whenever a line plays. Nothing extra to install or line up in OBS.
- **Never an empty screen.** Start with `--bots` (or `live-bots.bat` / `live-bots.sh`) and a small, slower fake crowd joins, hearts, chats and sends the odd gift alongside real TikTok viewers, so people arriving in a quiet room see action already happening.
- **TikTok stays at arm's length.** The app runs on its own. A small helper connects your TikTok LIVE chat when you are ready, so a hiccup on one side never takes down the other.

## How to run this game

No technical experience needed. Pick your computer and follow the steps.

### Windows 11 (easiest)

1. **Get the game.** Download [territory-wars-windows-x64.zip](dist/territory-wars-windows-x64.zip) and unzip it anywhere, for example on your Desktop. Open the folder you just unzipped.
2. **Double-click `demo.bat`.** The game opens and a fake crowd starts joining states, sending hearts and dropping gifts. Sit back and watch a full round, or watch it a few times and show your chat what is coming.
3. **When you are ready for real viewers**, install [Node.js LTS](https://nodejs.org) (click Next through the installer), double-click `territory-wars.bat` to open the empty lobby, then double-click `go-live.bat`, type your TikTok username without the @, and press Enter. The first run sets itself up. Keep the window open while you stream. To go live with a small, slow fake crowd already on the map, double-click `live-bots.bat` instead; it starts the `--bots` game and the TikTok connector together, and real viewers join the action alongside the bots.

That is it. If Windows shows a blue *"Windows protected your PC"* warning, click **More info**, then **Run anyway**.

### Linux

1. Download [territory-wars-linux-x64.tar.gz](dist/territory-wars-linux-x64.tar.gz) and extract it.
2. Double-click `demo.sh`, or run `./demo.sh` in a terminal, for the fake-crowd demo. Use `./territory-wars.sh` for the empty lobby and `./go-live.sh` for real TikTok viewers. To go live with a small, slow fake crowd already on the map, run `./live-bots.sh`; real viewers play alongside the bots.

### Keeping a quiet LIVE awake

TikTok can end a LIVE that has no chat or like activity for a while. The preferred way is [Meuler Stream Server](https://github.com/OnlineTechSupportBiz/meuler-stream-server), a standalone local Scrapling Chromium server in its own repo. It launches a real Chromium window, lets you sign in once, saves the login, then likes and types your state name on a throttled human-like schedule.

Get Meuler from [github.com/OnlineTechSupportBiz/meuler-stream-server](https://github.com/OnlineTechSupportBiz/meuler-stream-server) and run its setup (`setup.bat` on Windows) as described in its README. Then run Meuler from its folder once to sign in and keep it serving:

```sh
./meuler serve --user YOUR_TIKTOK_HANDLE
```

On Windows use `.\meuler.bat serve --user YOUR_TIKTOK_HANDLE`.

Then copy `bridge/host.env.example` to `bridge/host.env` and set:

- `TW_HOST_STATE` (for example `Texas`)
- `TW_HOST_EVERY` (seconds between activity posts, default `45`)
- `MEULER_URL=http://127.0.0.1:4195`

Start `go-live.bat` (or `live-bots.bat`) as usual. The bridge logs `host chat armed ... via Meuler` and `meuler activity sent`. Meuler performs real browser likes and chat, and each state comment also counts as 50 hearts in the game. Without `MEULER_URL`, the bridge falls back to `tiktok-live-connector` `sendMessage`, which needs `TIKTOK_SESSION_ID`, `TIKTOK_TARGET_IDC` and a send-chat Euler key.

### Tips for a better stream

- The game opens at 1080 x 1920. On a smaller laptop screen, add `--size 540x960` to the shortcut or launch command, and it will fit neatly while staying 9:16.
- In OBS, add a **Window Capture** source for the game window. No browser source, no extra plugins.
- Run the demo once before every live. It is the fastest way to check your capture, your overlays and your sound.
- The game keeps its own daily wins, so you can close it and come back later without losing today's bragging rights.

### Prefer to build it yourself?

For developers: `cargo run --release -- --demo --fast` starts a short demo round from source, `cargo run --release -- --bots` starts the slow live-bots crowd, and `cargo build --release` produces the executable. Everything else, including configuration, the local control API, the TikTok bridge and Windows build notes, lives in the [developer reference](docs/DEVELOPER.md).

---

*Made for vertical streams. Built to feel fast. Ready for your chat.*

## License

MIT License. Copyright (c) 2026 Online Tech Support LLC. See [LICENSE](LICENSE).
