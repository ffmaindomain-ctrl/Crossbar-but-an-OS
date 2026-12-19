#!/bin/sh
# Run by mklive.sh (-x) inside the build, with the rootfs path as $1,
# after the include directory has been copied in.
set -e
R=${1:?rootfs}

# GitHub web uploads drop exec bits and can't hold symlinks/dotfiles: fix here.
chmod 755 "$R"/usr/local/bin/* "$R/etc/rc.local" \
          "$R/etc/sv/padlinkd/run" "$R/etc/sv/padlinkd/log/run" "$R/etc/sv/seatd/run"
chmod 440 "$R/etc/sudoers.d/crossbar"
chown root:root "$R/etc" "$R/etc/sudoers.d" "$R"/etc/sudoers.d/* "$R/usr/local" "$R/usr/local/bin" "$R"/usr/local/bin/*
chmod 750 "$R/etc/sudoers.d"

# Skeleton dotfiles for the live user (created at boot by dracut)
install -m 644 /tmp/crossbar-skel/bash_profile "$R/etc/skel/.bash_profile"
install -m 644 /tmp/crossbar-skel/bashrc "$R/etc/skel/.bashrc"

# Enable PadLink receiver (mklive -S runs before includedir is copied)
ln -sf /etc/sv/padlinkd "$R/etc/runit/runsvdir/default/padlinkd"

# PipeWire: start wireplumber + pulse shim from `pipewire` (Void way)
mkdir -p "$R/etc/pipewire/pipewire.conf.d" "$R/etc/alsa/conf.d"
for f in "$R"/usr/share/examples/wireplumber/10-wireplumber.conf \
         "$R"/usr/share/examples/pipewire/20-pipewire-pulse.conf; do
    [ -e "$f" ] && ln -sf "${f#$R}" "$R/etc/pipewire/pipewire.conf.d/"
done
for f in 50-pipewire.conf 99-pipewire-default.conf; do
    [ -e "$R/usr/share/alsa/alsa.conf.d/$f" ] && ln -sf "/usr/share/alsa/alsa.conf.d/$f" "$R/etc/alsa/conf.d/"
done

# NetworkManager owns networking; it starts wpa_supplicant itself
rm -f "$R/etc/runit/runsvdir/default/dhcpcd" "$R/etc/runit/runsvdir/default/wpa_supplicant"

# Branding
printf 'Crossbar OS (Void Linux, runit) \\n \\l\n\n' > "$R/etc/issue"

# Font cache so first boot is fast
chroot "$R" fc-cache -f >/dev/null 2>&1 || true
