TERRITORY WARS - STATE OF EMERGENCY
Linux quick start
=================

1. Extract this folder anywhere and open a terminal in it.
2. Run ./demo.sh to watch a fake-crowd demo round.
   Run ./territory-wars.sh for the empty lobby.
3. To play with real TikTok viewers, install Node.js 20+ and run ./go-live.sh,
   then type your TikTok username (without the @). The first run sets itself up.

Keeping a quiet LIVE awake:
  Get Meuler Stream Server from https://github.com/OnlineTechSupportBiz/meuler-stream-server
  and run it from its own folder:
    ./meuler serve --user YOUR_TIKTOK_HANDLE
  Sign in to TikTok in the Chromium window once; the login is saved and Meuler
  then performs throttled, human-like browser likes and chat. In bridge/host.env
  set TW_HOST_STATE, TW_HOST_EVERY (default 45) and MEULER_URL=http://127.0.0.1:4195.
  Keep Meuler running while you stream. Each state comment also earns the
  50-heart rally in the game.

Tips:
  Add --size 540x960 on a smaller screen (for example ./demo.sh --size 540x960).
  The game opens at 1080 x 1920 (9:16). Add it to OBS as a Window Capture.
  Your daily wins are stored in data/wins.json next to the app.
