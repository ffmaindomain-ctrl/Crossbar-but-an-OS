#!/bin/bash
# Builds the Crossbar OS live ISO. Run as root inside a Void Linux (glibc)
# container or machine:
#   docker run --rm --privileged -v "$PWD:/src" -w /src \
#       ghcr.io/void-linux/void-glibc-full:latest bash iso/build-iso.sh
# Output: out/crossbar-os-<date>-x86_64.iso
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
OUT=$ROOT/out
STAGE=$ROOT/build/stage
REPO=${VOID_REPO:-https://repo-default.voidlinux.org/current}
DATE=$(date +%Y%m%d)
mkdir -p "$OUT" build

say() { printf '\n\033[1;31m==> %s\033[0m\n' "$*"; }

say "Updating xbps and installing build tools"
xbps-install -Syu -R "$REPO" xbps || true
xbps-install -Syu -R "$REPO"
in_repo() { xbps-query -R --repository="$REPO" -p pkgver "$1" >/dev/null 2>&1; }
DEPS=()
for p in bash git curl jq rust cargo pkg-config gcc make gtk4-devel \
         libwebkitgtk60-devel eudev-libudev-devel squashfs-tools xorriso \
         dosfstools mtools liblz4 kmod file e2fsprogs \
         cmake ninja SDL2-devel libcurl-devel alsa-lib-devel pulseaudio-devel \
         libglvnd-devel MesaLib-devel libzip-devel libao-devel; do
    in_repo "$p" && DEPS+=("$p") || echo "   build dep not in repo: $p"
done
xbps-install -y -R "$REPO" "${DEPS[@]}"

say "Building Rust components (crossbar, padlinkd, xbrowse)"
cargo build --release
for b in crossbar padlinkd xbrowse; do test -x "target/release/$b"; done

say "Staging root filesystem overlay"
rm -rf "$STAGE"; mkdir -p "$STAGE"
cp -a iso/includedir/. "$STAGE/"
install -Dm755 target/release/crossbar "$STAGE/usr/local/bin/crossbar"
install -Dm755 target/release/padlinkd "$STAGE/usr/local/bin/padlinkd"
install -Dm755 target/release/xbrowse  "$STAGE/usr/local/bin/xbrowse"
rm -rf /tmp/crossbar-skel; cp -a iso/skel /tmp/crossbar-skel
# The checkout belongs to the CI user (uid 1001): everything in the OS must be
# owned by root, or sudo ignores /etc/sudoers.d entirely.
chown -R root:root "$STAGE" /tmp/crossbar-skel

if [ "${SKIP_EMULATORS:-0}" != 1 ]; then
    say "Fetching AppImage emulators (DuckStation, PCSX2, RPCS3, Flycast, Azahar, Cemu)"
    bash iso/scripts/fetch-emulators.sh "$STAGE"
    bash iso/scripts/build-flycast.sh "$STAGE"
fi

say "Resolving package list"
PKGS=()
while read -r line; do
    line=${line%%#*}
    for p in $line; do
        if in_repo "$p"; then
            PKGS+=("$p")
        else
            echo "   skip (not in repo): $p"
        fi
    done
done < iso/packages.txt
echo "   ${#PKGS[@]} packages"

say "Getting void-mklive"
[ -d build/void-mklive ] || git clone --depth 1 https://github.com/void-linux/void-mklive build/void-mklive
chmod +x iso/scripts/postsetup.sh

say "Building ISO (this takes a while)"
cd build/void-mklive
./mklive.sh \
    -a x86_64 \
    -r "$REPO" \
    -T "Crossbar OS" \
    -k us -l en_US.UTF-8 \
    -p "${PKGS[*]}" \
    -I "$STAGE" \
    -S "dbus NetworkManager seatd" \
    -C "live.autologin live.user=crossbar quiet loglevel=3 nowatchdog" \
    -x "$ROOT/iso/scripts/postsetup.sh" \
    -o "$OUT/crossbar-os-$DATE-x86_64.iso"

cd "$OUT"
ISO="crossbar-os-$DATE-x86_64.iso"
size=$(stat -c %s "$ISO")
if [ "$size" -lt 1000000000 ]; then
    echo "!! ISO is only $((size/1048576)) MB: the system image inside is empty. Failing the build."
    rm -f "$ISO"
    exit 1
fi
sha256sum "crossbar-os-$DATE-x86_64.iso" > "crossbar-os-$DATE-x86_64.iso.sha256"
ls -lh "$OUT"
