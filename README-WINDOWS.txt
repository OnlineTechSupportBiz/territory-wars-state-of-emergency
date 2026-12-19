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
TikTok can end a live with no chat or like activity. The preferred setup is Meuler Stream
Server, the local browser helper from https://github.com/OnlineTechSupportBiz/meuler-stream-server
(follow its README to set it up in its own folder).

1. Start Meuler on the streaming PC:
   .venv\Scripts\python meuler.py serve --user YOUR_TIKTOK_HANDLE
   A Chromium window opens. Sign in to TikTok by hand the first time; the session is
   saved automatically (data/session.json and data/profile/). Keep Meuler running.
2. In the bridge folder, copy host.env.example to host.env and set TW_HOST_STATE
   (for example Texas), TW_HOST_EVERY and MEULER_URL=http://127.0.0.1:4195.
3. Start go-live.bat or live-bots.bat as usual. Look for "host chat armed ... via Meuler"
   and "meuler activity sent" in the bridge window. Meuler performs real browser likes and
   types your state name with human pacing and throttling.

If you leave MEULER_URL blank, the bridge falls back to tiktok-live-connector sendMessage,
which needs TIKTOK_SESSION_ID, TIKTOK_TARGET_IDC and EULER_SIGN_API_KEY.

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
