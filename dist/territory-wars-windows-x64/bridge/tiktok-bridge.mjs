#!/usr/bin/env node
// Copyright 2026 Online Tech Support LLC
// TikTok LIVE -> Territory Wars - State of Emergency bridge.
// The only process that knows about tiktok-live-connector. It normalizes every event to a
// plain action and POSTs it to the native app's local API:
//   chat: {type:'chat', user:{id,name,avatar}, text}
//   like: {type:'like', user, count}
//   gift: {type:'gift', user, coins, giftName, count}
// Usage: node tiktok-bridge.mjs --user your_live_username [--api http://127.0.0.1:4131]
//        node tiktok-bridge.mjs --self-test
// Host activity: --host-state Texas (or TW_HOST_STATE) posts that state name to chat on a timer
// using TIKTOK_SESSION_ID, TIKTOK_TARGET_IDC and an Euler Stream sign key with send-chat access.

import { fileURLToPath, pathToFileURL } from 'node:url';
import { existsSync, readFileSync } from 'node:fs';

function pickImage(img) {
  if (!img) return null;
  if (Array.isArray(img.urlList) && img.urlList.length) return img.urlList[0];
  if (typeof img.url === 'string') return img.url;
  return null;
}

/** Accepts both the typed v2 event payload (data.user) and the flattened legacy payload. */
export function normalizeUser(data) {
  const nested = data?.user;
  const u = nested && typeof nested === 'object' ? nested : (data || {});
  const rawId = u.id ?? u.userId ?? u.idStr ?? u.uniqueId ?? data?.userId ?? data?.uniqueId;
  if (rawId === undefined || rawId === null || rawId === '') return null;
  const id = String(rawId);
  const name = u.nickname || u.displayId || u.uniqueId || data?.nickname || data?.uniqueId || `viewer${id.slice(-4)}`;
  const avatar = pickImage(u.avatarLarge) || pickImage(u.avatarMedium) || pickImage(u.avatarThumb)
    || u.profilePictureUrl || data?.profilePictureUrl || data?.avatar || null;
  return { id, name, avatar };
}

/** Normalizes a raw WebcastEvent payload to an action, or null when it should be ignored. */
export function parseHostEnv(text) {
  const env = {};
  for (const raw of String(text || '').split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith('#')) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim();
    let value = line.slice(eq + 1).trim();
    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) {
      value = value.slice(1, -1);
    }
    env[key] = value;
  }
  return env;
}

function loadHostEnv() {
  const path = fileURLToPath(new URL('./host.env', import.meta.url));
  if (!existsSync(path)) return;
  const parsed = parseHostEnv(readFileSync(path, 'utf8'));
  for (const [key, value] of Object.entries(parsed)) {
    if (process.env[key] === undefined || process.env[key] === '') process.env[key] = value;
  }
}

export function toAction(kind, data) {
  const user = normalizeUser(data);
  if (!user) return null;
  if (kind === 'chat') {
    const text = data?.comment ?? data?.content ?? '';
    return text ? { type: 'chat', user, text: String(text) } : null;
  }
  if (kind === 'like') {
    const count = Math.max(1, Number(data?.likeCount ?? data?.count ?? 1) || 1);
    return { type: 'like', user, count };
  }
  if (kind === 'gift') {
    const repeat = Math.max(1, Number(data?.repeatCount ?? data?.comboCount ?? 1) || 1);
    // Combo gifts send an event per tick. Only settle the completed combo.
    const repeatEnd = Number(data?.repeatEnd ?? 1);
    if (repeatEnd === 0 && repeat > 1) return null;
    const gift = data?.gift && typeof data.gift === 'object' ? data.gift : {};
    const ext = data?.extendedGiftInfo && typeof data.extendedGiftInfo === 'object' ? data.extendedGiftInfo : {};
    const perGift = Number(gift.diamondCount ?? data?.diamondCount ?? ext.diamondCount ?? ext.cost ?? 0) || 0;
    const giftName = gift.name || data?.giftName || ext.name || 'Gift';
    return { type: 'gift', user, coins: perGift * repeat, giftName, count: repeat };
  }
  return null;
}

function selfTest() {
  const chat = toAction('chat', { user: { id: '1', nickname: 'Maya R.', avatarThumb: { urlList: ['https://example.com/a.jpg'] } }, comment: 'Texas' });
  const like = toAction('like', { userId: '2', nickname: 'Big Tex', likeCount: 7 });
  const giftTick = toAction('gift', { user: { id: '3', nickname: 'Gifter' }, gift: { diamondCount: 5, name: 'Rose' }, repeatCount: 3, repeatEnd: 0 });
  const giftDone = toAction('gift', { user: { id: '3', nickname: 'Gifter' }, gift: { diamondCount: 5, name: 'Rose' }, repeatCount: 3, repeatEnd: 1 });
  const checks = [
    [chat?.type === 'chat' && chat.text === 'Texas' && chat.user.name === 'Maya R.' && chat.user.avatar === 'https://example.com/a.jpg', 'chat'],
    [like?.type === 'like' && like.count === 7 && like.user.id === '2', 'like'],
    [giftTick === null, 'gift combo tick ignored'],
    [giftDone?.type === 'gift' && giftDone.coins === 15 && giftDone.giftName === 'Rose' && giftDone.count === 3, 'gift settled'],
    [toAction('chat', { user: { id: '4' }, comment: '' }) === null, 'empty chat ignored'],
    [parseHostEnv('# note\nTW_HOST_STATE=Texas\nTIKTOK_SESSION_ID="abc123"\n').TIKTOK_SESSION_ID === 'abc123', 'host.env parser'],
  ];
  let failed = 0;
  for (const [ok, label] of checks) { console.log(`${ok ? 'ok  ' : 'FAIL'} ${label}`); if (!ok) failed += 1; }
  if (failed) process.exit(1);
  console.log('bridge self-test passed');
}

async function main() {
  loadHostEnv();
  const args = process.argv.slice(2);
  if (args.includes('--self-test')) return selfTest();
  let user = process.env.TIKTOK_USERNAME || '';
  let api = process.env.TW_API || 'http://127.0.0.1:4131';
  let dry = false;
  let hostState = process.env.TW_HOST_STATE || '';
  let hostEvery = Number(process.env.TW_HOST_EVERY || 45) || 45;
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--user') user = args[++i] || user;
    else if (args[i].startsWith('--user=')) user = args[i].slice(7);
    else if (args[i] === '--api') api = args[++i] || api;
    else if (args[i].startsWith('--api=')) api = args[i].slice(6);
    else if (args[i] === '--host-state') hostState = args[++i] || hostState;
    else if (args[i].startsWith('--host-state=')) hostState = args[i].slice(13);
    else if (args[i] === '--host-every') hostEvery = Number(args[++i]) || hostEvery;
    else if (args[i].startsWith('--host-every=')) hostEvery = Number(args[i].slice(13)) || hostEvery;
    else if (args[i] === '--dry') dry = true;
    else if (args[i] === '--help' || args[i] === '-h') {
      console.log('Usage: node tiktok-bridge.mjs --user <tiktok_handle> [--api http://127.0.0.1:4131] [--dry]');
      console.log('       [--host-state Texas] [--host-every 45]');
      return;
    }
  }
  user = String(user).trim().replace(/^@/, '');
  if (!user) { console.error('Missing TikTok username. Pass --user <handle> or set TIKTOK_USERNAME.'); process.exit(2); }
  api = api.replace(/\/+$/, '');

  let mod;
  try { mod = await import('tiktok-live-connector'); }
  catch { console.error('tiktok-live-connector is not installed. Run: cd bridge && npm install'); process.exit(2); }
  const { TikTokLiveConnection, WebcastEvent } = mod;

  // Confirm the native app is alive before connecting to TikTok.
  try {
    const res = await fetch(`${api}/health`, { signal: AbortSignal.timeout(3000) });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
  } catch (err) {
    console.error(`Territory Wars API not reachable at ${api} (${err.message}). Start territory-wars first.`);
    process.exit(2);
  }

  const log = (msg) => console.log(`[${new Date().toLocaleTimeString()}] ${msg}`);
  const send = async (action) => {
    if (!action) return;
    if (dry) { log(`dry ${JSON.stringify(action)}`); return; }
    try {
      const res = await fetch(`${api}/api/action`, {
        method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(action),
        signal: AbortSignal.timeout(4000),
      });
      if (!res.ok) log(`API rejected ${action.type}: HTTP ${res.status}`);
    } catch (err) { log(`API send failed (${action.type}): ${err.message}`); }
  };

  const signApiKey = process.env.EULER_SIGN_API_KEY || process.env.SIGN_API_KEY || process.env.TIKTOK_SIGN_API_KEY || '';
  const sessionId = process.env.TIKTOK_SESSION_ID || '';
  const ttTargetIdc = process.env.TIKTOK_TARGET_IDC || '';
  const connectionOptions = { processInitialData: false, enableExtendedGiftInfo: true };
  if (signApiKey) connectionOptions.signApiKey = signApiKey;
  if (sessionId && ttTargetIdc) {
    connectionOptions.session = { cookie: { type: 'cookie', value: { sessionId, ttTargetIdc } } };
  }
  const connection = new TikTokLiveConnection(user, connectionOptions);
  connection.on(WebcastEvent.CHAT, (data) => {
    const act = toAction('chat', data);
    if (act) log(`chat ${act.user.name}: ${act.text}`);
    send(act);
  });
  connection.on(WebcastEvent.LIKE, (data) => {
    const act = toAction('like', data);
    if (act) log(`like ${act.user.name} x${act.count}`);
    send(act);
  });
  connection.on(WebcastEvent.GIFT, (data) => {
    const act = toAction('gift', data);
    if (act) log(`gift ${act.user.name}: ${act.giftName} (${act.coins} coins)`);
    send(act);
  });
  connection.on('error', (err) => log(`error: ${err?.message || err}`));
  connection.on('disconnected', () => log('disconnected'));
  connection.on('streamEnd', () => log('stream ended'));

  const state = await connection.connect();
  log(`connected to @${user} (room ${state?.roomId ?? '?'}) -> ${api}`);

  // Host activity: post the state name as host chat so TikTok sees interaction on a quiet LIVE.
  let hostTimer = null;
  const meulerUrl = String(process.env.MEULER_URL || '').replace(/\/+$/, '');
  if (hostState) {
    const everyMs = Math.max(10, hostEvery) * 1000;
    if (meulerUrl) {
      const sayState = async () => {
        const likes = 1 + Math.floor(Math.random() * 4);
        try {
          const res = await fetch(`${meulerUrl}/activity`, {
            method: 'POST', headers: { 'content-type': 'application/json' },
            body: JSON.stringify({ text: hostState, likes }),
            signal: AbortSignal.timeout(120000),
          });
          const body = await res.json().catch(() => ({}));
          if (!res.ok || !body.ok) log(`meuler activity failed: ${body.error || `HTTP ${res.status}`}`);
          else log(`meuler activity sent: chat ${hostState}, likes ${body.likes ?? likes}`);
        } catch (err) { log(`meuler activity failed: ${err.message}`); }
      };
      hostTimer = setTimeout(() => { sayState(); hostTimer = setInterval(sayState, everyMs); }, Math.min(5000, everyMs));
      log(`host chat armed: ${hostState} every ${Math.round(everyMs / 1000)}s via Meuler (${meulerUrl})`);
    } else if (!sessionId || !ttTargetIdc) {
      log('host chat needs MEULER_URL, or TIKTOK_SESSION_ID and TIKTOK_TARGET_IDC in bridge/host.env');
    } else {
      const sayState = async () => {
        try {
          await connection.sendMessage(hostState);
          log(`host chat sent: ${hostState}`);
        } catch (err) {
          log(`host chat failed: ${err?.message || err}`);
        }
      };
      hostTimer = setTimeout(() => { sayState(); hostTimer = setInterval(sayState, everyMs); }, Math.min(5000, everyMs));
      log(`host chat armed: ${hostState} every ${Math.round(everyMs / 1000)}s (needs send-chat access on the Euler key)`);
    }
  }
  const stop = () => { if (hostTimer) { clearTimeout(hostTimer); clearInterval(hostTimer); } try { const r = connection.disconnect(); if (r?.catch) r.catch(() => {}); } catch { /* ignore */ } process.exit(0); };
  process.on('SIGINT', stop); process.on('SIGTERM', stop);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => { console.error(`bridge failed: ${err?.stack || err}`); process.exit(1); });
}
