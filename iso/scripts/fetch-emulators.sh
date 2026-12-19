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
flycast|flyinghead/flycast|x86_64\.AppImage$|latest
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
    if [ -z "$url" ]; then echo "    !! no matching asset, skipping"; continue; fi
    echo "    $url"
    if ! curl -fsSL --retry 3 -o "$WORK/$name.AppImage" "$url"; then
        echo "    !! download failed, skipping"; continue
    fi
    chmod +x "$WORK/$name.AppImage"
    ( cd "$WORK" && rm -rf squashfs-root && "./$name.AppImage" --appimage-extract >/dev/null 2>&1 ) || {
        echo "    !! extract failed, skipping"; continue; }
    rm -rf "$STAGE/opt/$name"
    mv "$WORK/squashfs-root" "$STAGE/opt/$name"
    rm -f "$WORK/$name.AppImage"
    cat > "$STAGE/usr/local/bin/$name" <<WRAP
#!/bin/sh
exec /opt/$name/AppRun "\$@"
WRAP
    chmod 755 "$STAGE/usr/local/bin/$name"
    echo "    ok -> /opt/$name ($(du -sh "$STAGE/opt/$name" | cut -f1))"
done
