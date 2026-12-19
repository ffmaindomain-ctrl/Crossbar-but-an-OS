# Crossbar OS

A Batocera-style console distro: boots straight into **Crossbar** (PS3 XMB-style frontend) on **Void Linux with runit — no systemd**. All custom parts are written in **Rust**.

| Part | What it is | Language |
|---|---|---|
| `crossbar` | Fullscreen XMB frontend, gamepad + keyboard, scans ROMs, launches emulators | Rust (egui + gilrs) |
| `padlinkd` | PadLink receiver: phone → virtual Xbox-layout gamepad via uinput, auto-discovery | Rust |
| `xbrowse` | Browser with only a search bar, dark theme (DuckDuckGo dark) | Rust (gtk4 + WebKitGTK) |
| Terminal | Alacritty drop-down (also Rust) | — |
| Init / session | runit + seatd + sway (kiosk config) | — |

## Build the ISO (GitHub Actions)

1. Make a new GitHub repo and upload everything in this folder **except** `.github/` (upload the folders as they are).
2. In the repo: **Add file → Create new file**, name it `.github/workflows/build-iso.yml`, and paste the workflow text (it's also in `.github/workflows/build-iso.yml` here).
3. **Actions → Build Crossbar OS ISO → Run workflow**. Takes roughly 40–70 min.
4. Download the `crossbar-os-iso` artifact (zip) → inside is `crossbar-os-YYYYMMDD-x86_64.iso`.
5. Flash it with Ventoy, Rufus (DD mode) or `dd`, then boot it (UEFI or legacy BIOS).

Exec bits, symlinks and dotfiles lost by web upload are fixed up during the build (`iso/scripts/postsetup.sh`), so manual upload is fine.

## Using it

- Boots → autologin as `crossbar` → sway → Crossbar. (Password for `crossbar` and `root`: `voidlinux`.)
- **Games:** put ROMs in `/userdata/roms/<system>/` (`ps1 ps2 ps3 psp nes snes n64 gc wii wiiu gb gbc gba nds 3ds vb sms md gg saturn dc dos`). BIOS files go in `/userdata/bios`.
- **Keep games between boots:** label a partition (USB stick / SSD; ext4, exFAT, NTFS or FAT32) **CROSSBAR**. It is mounted as `/userdata` at boot. Without it `/userdata` lives in RAM.
- Then **Settings ▸ Rescan Games**. Consoles with no games are hidden, like Batocera.

| Control | Action |
|---|---|
| D-pad / left stick | move |
| Cross (A) / Enter | open / play |
| Circle (B) / Esc | back |
| hold SELECT + START | quit the running game |
| SELECT + R1, F12, Super+Enter | show/hide the terminal (works over games too) |
| Super + B | browser |

**PadLink:** connect the phone to the same Wi-Fi, open PadLink: it auto-discovers the console (or use the IP shown in **Settings ▸ PadLink**, port 47800/UDP). Up to 4 phones = 4 pads. Protocol and a Kotlin sender: `PROTOCOL.md`.

**Wi-Fi:** Settings ▸ Wi-Fi & Network (nmtui).

## Emulators

| Systems | Emulator | Source |
|---|---|---|
| PS1 | DuckStation | AppImage |
| PS2 | PCSX2 | AppImage |
| PS3 | RPCS3 | AppImage |
| PSP | PPSSPP | Void repo |
| GC, Wii | Dolphin | Void repo |
| Wii U | Cemu | AppImage |
| 3DS | Azahar | AppImage |
| N64 | Mupen64Plus | Void repo |
| NDS | melonDS | Void repo |
| GB, GBC, GBA | mGBA | Void repo |
| NES, SNES, VB, SMS, MD, GG, Saturn | Mednafen | Void repo |
| Dreamcast | Flycast | AppImage |
| DOS | DOSBox Staging | Void repo |

You can change any of them in `/etc/crossbar/crossbar.toml`, or per user in `~/.config/crossbar/crossbar.toml`.

## Layout

```
crates/crossbar   frontend         crates/padlinkd  PadLink receiver   crates/xbrowse  browser
iso/build-iso.sh  full build       iso/packages.txt runtime packages   iso/includedir  files copied into the OS
iso/scripts/      emulator fetch + post-setup        iso/skel         live user dotfiles
```

Local build on any Linux with Docker:
`docker run --rm --privileged -v "$PWD:/src" -w /src ghcr.io/void-linux/void-glibc-full bash iso/build-iso.sh`
(`SKIP_EMULATORS=1` for a quick test build.)

## Limits

- x86_64 only. NVIDIA proprietary drivers aren't included (nouveau/Mesa only). AMD and Intel GPUs work best.
- PS1, PS2, PS3, Saturn and DS need BIOS/firmware you supply yourself.
- Sega CD / 32X aren't covered yet.
