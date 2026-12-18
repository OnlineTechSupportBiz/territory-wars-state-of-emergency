TERRITORY WARS - STATE OF EMERGENCY
Windows 11 quick start
======================

No installer and no runtime needed. This folder is portable.

RUN
---
Double-click demo.bat to launch the fake-crowd demo, territory-wars.bat to launch
the empty lobby, or live-bots.bat to go live with a small, slow fake crowd keeping
the map active while real viewers arrive. You can also run the exe from PowerShell:

  .\territory-wars.exe --demo

  --demo        fake viewers, likes and gifts so you can watch a full round alone
  --bots        small, slow fake crowd alongside live TikTok viewers (also --live-bots)
  --fast        short test round (about 85 seconds end to end)
  --size WxH    window size, default 1080x1920 (9:16); try --size 540x960 on a laptop
  --port N      local control API port, default 4131 (127.0.0.1 only)
  --headless    run the simulation without a window (for smoke tests)
  --seconds N   duration for --headless (default 30)
  --no-api      disable the local control API

Examples:

  .\territory-wars.exe --demo --fast
  .\territory-wars.exe --bots
  .\territory-wars.exe --demo --size 540x960
  .\territory-wars.exe --headless --demo --fast --seconds 100

For OBS: add a Window Capture or Game Capture source for "Comment your State to join", or use
Display Capture on a 1080x1920 vertical monitor. The stage is always 9:16 and
scales to any window size.

WITH TIKTOK LIVE (optional)
---------------------------
1. Install Node.js 20 or newer from https://nodejs.org (choose LTS, click Next
   through the installer).
2. Start the game with territory-wars.bat (leave it open).
3. Double-click go-live.bat, type your TikTok handle, press Enter.
   The first run installs the TikTok connector automatically.

For a livelier start, double-click live-bots.bat instead of steps 2 and 3. It opens the
game with --bots (a small, slow fake crowd) and launches go-live.bat after two seconds.
Real viewers join the same round and count normally alongside the bots.

Viewers can now join by commenting a state, and their hearts and gifts count. Repeated
comments naming their state count as 50 hearts worth of troops.

KEEPING A QUIET LIVE AWAKE
--------------------------
TikTok can end a live with no chat or like activity. The bridge can post your state
name to chat on a timer as your logged-in account.

1. In the bridge folder, copy host.env.example to host.env.
2. Fill in TW_HOST_STATE (for example Texas), TIKTOK_SESSION_ID,
   TIKTOK_TARGET_IDC and EULER_SIGN_API_KEY.
   The session values are the sessionid and tt-target-idc cookies from a logged-in
   tiktok.com browser session. The Euler key needs send-chat access.
3. Start go-live.bat or live-bots.bat as usual. Look for "host chat armed" in the bridge
   window. Each state comment also counts as 50 hearts worth of troops in the game.
   The connector sends chat; TikTok likes themselves are receive-only in the connector.

CONFIG
------
config.json in this folder is optional. Delete it to use the embedded
defaults. Every round, like, gift, strike, camera and demo value is tunable;
see the developer reference (docs/DEVELOPER.md) in the project folder.

Wins for the day are stored in data\wins.json next to the exe. Set
TW_WINS_FILE to keep them somewhere else.

NOTES
-----
- Windows 10 1809+ / Windows 11 with a DirectX 12 or Vulkan capable GPU.
- The release exe is a GUI app, so it has no console window. Startup logs are
  only visible in debug builds (cargo run) or through the API (/health).
- If SmartScreen warns about an unsigned exe, choose "More info" > "Run anyway".
