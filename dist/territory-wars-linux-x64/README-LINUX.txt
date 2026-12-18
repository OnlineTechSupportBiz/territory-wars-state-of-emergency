TERRITORY WARS - STATE OF EMERGENCY
Linux quick start
=================

1. Extract this folder anywhere and open a terminal in it.
2. Run ./demo.sh to watch a fake-crowd demo round.
   Run ./territory-wars.sh for the empty lobby.
3. To play with real TikTok viewers, install Node.js 20+ and run ./go-live.sh,
   then type your TikTok username (without the @). The first run sets itself up.

Keeping a quiet LIVE awake:
  Copy bridge/host.env.example to bridge/host.env and set TW_HOST_STATE,
  TIKTOK_SESSION_ID, TIKTOK_TARGET_IDC and EULER_SIGN_API_KEY. The bridge posts
  your state name to chat every TW_HOST_EVERY seconds (default 45) from your
  logged-in account, which also earns the 50-heart rally in the game. Chat sending
  is supported; TikTok likes are receive-only in the connector.

Tips:
  Add --size 540x960 on a smaller screen (for example ./demo.sh --size 540x960).
  The game opens at 1080 x 1920 (9:16). Add it to OBS as a Window Capture.
  Your daily wins are stored in data/wins.json next to the app.
