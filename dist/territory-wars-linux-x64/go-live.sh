#!/bin/sh
# Copyright 2026 Online Tech Support LLC
cd "$(dirname "$0")/bridge"
if [ ! -d node_modules ]; then npm install; fi
printf "Enter your TikTok username (without @): "
read HANDLE
exec node tiktok-bridge.mjs --user "$HANDLE"
