#!/bin/bash
# Downloads emulators that aren't in the Void repo (AppImages from their
# official GitHub releases), unpacks them (no FUSE needed at runtime) into
# <stage>/opt/<name> and adds a /usr/local/bin/<name> launcher.
# Any emulator that fails to download is skipped, never fatal.
#
# usage: fetch-emulators.sh <stage-dir>      (GITHUB_TOKEN optional, avoids rate limits)
set -u
STAGE=${1:?stage dir}
mkdir -p "$STAGE/opt" "$STAGE/usr/local/bin"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

AUTH=()
[ -n "${GITHUB_TOKEN:-}" ] && AUTH=(-H "Authorization: Bearer $GITHUB_TOKEN")

# name | repo | asset regex | release (latest|any)
LIST='duckstation|stenzek/duckstation|DuckStation-x64\.AppImage$|any
pcsx2|PCSX2/pcsx2|linux-appimage-x64-Qt\.AppImage$|any
rpcs3|RPCS3/rpcs3-binaries-linux|_linux64\.AppImage$|latest
flycast|flyinghead/flycast|(x86_64|linux).*\.(AppImage|zip)$|any
azahar|azahar-emu/azahar|\.AppImage$|latest
cemu|cemu-project/Cemu|x86_64\.AppImage$|any'

asset_url() { # repo regex mode
    local api="https://api.github.com/repos/$1/releases"
    [ "$3" = latest ] && api="$api/latest" || api="$api?per_page=10"
    curl -fsSL "${AUTH[@]}" "$api" \
      | jq -r --arg re "$2" '(if type=="array" then . else [.] end)
            | map(.assets[]?.browser_download_url) | map(select(test($re))) | .[0] // empty'
}

echo "$LIST" | while IFS='|' read -r name repo re mode; do
    [ -n "${ONLY:-}" ] && ! [[ " $ONLY " == *" $name "* ]] && continue
    echo "==> $name ($repo)"
    url=$(asset_url "$repo" "$re" "$mode")
    if [ -z "$url" ]; then
        echo "    !! no matching asset, skipping. Assets seen:"
        curl -fsSL "${AUTH[@]}" "https://api.github.com/repos/$repo/releases?per_page=3" \
            | jq -r '.[].assets[]?.name' 2>/dev/null | head -15 | sed 's/^/       /'
        continue
    fi
    echo "    $url"
    rm -rf "$WORK/dl" && mkdir -p "$WORK/dl"
    if ! curl -fsSL --retry 3 -o "$WORK/dl/file" "$url"; then
        echo "    !! download failed, skipping"; continue
    fi
    img="$WORK/$name.AppImage"
    if [[ "$url" == *.zip ]]; then
        unzip -q "$WORK/dl/file" -d "$WORK/dl/z" || { echo "    !! bad zip, skipping"; continue; }
        found=$(find "$WORK/dl/z" -iname '*.AppImage' | head -1)
        [ -n "$found" ] || { echo "    !! no AppImage in zip, skipping"; continue; }
        mv "$found" "$img"
    else
        mv "$WORK/dl/file" "$img"
    fi
    chmod +x "$img"
    rm -rf "$WORK/squashfs-root"
    rm -rf "$WORK/AppDir"
    ( cd "$WORK" && "$img" --appimage-extract >/dev/null 2>&1 ) || true
    # Newer "anylinux"/uruntime AppImages (RPCS3) extract to AppDir and leave
    # squashfs-root as a symlink to it: use the real directory.
    if [ -L "$WORK/squashfs-root" ] || { [ ! -e "$WORK/squashfs-root" ] && [ -d "$WORK/AppDir" ]; }; then
        real=$(cd "$WORK" && readlink -f squashfs-root 2>/dev/null)
        [ -d "$real" ] || real="$WORK/AppDir"
        rm -f "$WORK/squashfs-root"
        [ "$real" != "$WORK/squashfs-root" ] && mv "$real" "$WORK/squashfs-root"
    fi
    if [ ! -e "$WORK/squashfs-root/AppRun" ]; then
        # Fallback: find the embedded squashfs and unpack it directly
        rm -rf "$WORK/squashfs-root"
        for off in $(grep -aobP 'hsqs' "$img" | cut -d: -f1 | head -20); do
            unsquashfs -q -n -d "$WORK/squashfs-root" -o "$off" "$img" >/dev/null 2>&1 \
                && [ -e "$WORK/squashfs-root/AppRun" ] && break
            rm -rf "$WORK/squashfs-root"
        done
    fi
    if [ -e "$WORK/squashfs-root/AppRun" ] && [ "$(du -sm "$WORK/squashfs-root" | cut -f1)" -lt 5 ]; then
        echo "    !! unpacked folder is nearly empty, skipping"; rm -rf "$WORK/squashfs-root" "$img"; continue
    fi
    if [ ! -e "$WORK/squashfs-root/AppRun" ]; then
        echo "    !! could not unpack, skipping"; rm -f "$img"; continue
    fi
    rm -f "$img"
    rm -rf "$STAGE/opt/$name"
    mv "$WORK/squashfs-root" "$STAGE/opt/$name"
    cat > "$STAGE/usr/local/bin/$name" <<WRAP
#!/bin/sh
exec /opt/$name/AppRun "\$@"
WRAP
    chmod 755 "$STAGE/usr/local/bin/$name"
    echo "    ok -> /opt/$name ($(du -sh "$STAGE/opt/$name" | cut -f1))"
done
