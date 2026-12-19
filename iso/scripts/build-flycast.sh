#!/bin/bash
# Dreamcast: Flycast publishes no Linux AppImage on GitHub, so build it from
# source when fetch-emulators.sh couldn't get one. Never fatal.
# usage: build-flycast.sh <stage-dir>
set -u
STAGE=${1:?stage dir}
[ -x "$STAGE/usr/local/bin/flycast" ] && { echo "flycast already present"; exit 0; }
TAG=${FLYCAST_TAG:-v2.7}
W=$(mktemp -d)
echo "==> building Flycast $TAG from source"
git clone -q --depth 1 --recursive --shallow-submodules -b "$TAG" \
    https://github.com/flyinghead/flycast "$W/flycast" || { echo "    !! clone failed"; exit 0; }
cmake -S "$W/flycast" -B "$W/build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX=/usr/local >"$W/cmake.log" 2>&1 \
  && ninja -C "$W/build" >"$W/ninja.log" 2>&1 \
  || { echo "    !! build failed:"; tail -25 "$W/cmake.log" "$W/ninja.log" 2>/dev/null; exit 0; }
install -Dm755 "$W/build/flycast" "$STAGE/usr/local/bin/flycast"
echo "    ok -> /usr/local/bin/flycast ($(du -sh "$STAGE/usr/local/bin/flycast" | cut -f1))"
rm -rf "$W"
