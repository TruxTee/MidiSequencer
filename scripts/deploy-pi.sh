#!/usr/bin/env bash
# Cross-builds the engine on this Windows workstation and deploys it to the Pi.
#   scripts/deploy-pi.sh             build, copy, keep the previous binary, restart
#   scripts/deploy-pi.sh --rollback  put the previous binary back and restart
# Also installs the config files and systemd units from pi/ and profiles/.
# Needs: rustup target arm-unknown-linux-gnueabihf, cargo-zigbuild, pip ziglang + pkgconf,
# and engine/.sysroot-armhf (the Pi's ALSA headers and libasound; see docs/SEQUENCER.md).
set -euo pipefail
PI="${PI:-flo@192.168.0.147}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SSH=(ssh -o BatchMode=yes "$PI")

if [[ "${1:-}" == "--rollback" ]]; then
  "${SSH[@]}" 'cd /data/seq/engine && test -f seq-engine.prev && mv seq-engine seq-engine.bad && mv seq-engine.prev seq-engine && mv seq-engine.bad seq-engine.prev && sync && sudo systemctl restart seq-engine && systemctl is-active seq-engine'
  exit
fi

export PATH="$HOME/.cargo/bin:$LOCALAPPDATA/Microsoft/WinGet/Packages/BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe/mingw64/bin:$PATH"
SR="$(cygpath -m "$ROOT/engine/.sysroot-armhf")"
export CARGO_ZIGBUILD_ZIG_PATH="$(python -c 'import ziglang,os;print(os.path.join(os.path.dirname(ziglang.__file__),"zig.exe"))')"
export PKG_CONFIG="$(python -c 'import pkgconf;print(pkgconf.get_executable())')"
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_LIBDIR="$SR/pc"
# Debian trixie armhf builds libasound with a 64-bit time_t; alsa-sys must see the same.
export CFLAGS_arm_unknown_linux_gnueabihf="-D_TIME_BITS=64 -D_FILE_OFFSET_BITS=64"

cd "$ROOT/engine"
# Gate: zero Clippy warnings and every test passing, or nothing is deployed.
cargo clippy -q --all-targets -- -D warnings
cargo test -q
cargo zigbuild -q --release --target arm-unknown-linux-gnueabihf.2.41
BIN=target/arm-unknown-linux-gnueabihf/release/seq-engine

# Everything deployable lives on the data partition (/data/seq); the root filesystem is
# read-only. Files are uploaded next to their targets and renamed into place, so a power cut
# mid-deploy leaves each file old or new, never half written.
D=/data/seq
"${SSH[@]}" "mkdir -p $D/engine $D/profiles $D/incoming"
scp -q "$BIN" "$ROOT/profiles/"*.json \
  "$ROOT/pi/rtpmidid.ini" "$ROOT/pi/rtpmidid.service" "$ROOT/pi/seq-engine.service" \
  "$ROOT/pi/console-setup" "$ROOT/pi/root-install.sh" "$PI:$D/incoming/"
"${SSH[@]}" "set -e
  cd $D/incoming
  chmod +x seq-engine
  sync
  if [ -f ../engine/seq-engine ]; then ln -f ../engine/seq-engine ../engine/seq-engine.prev; fi
  mv seq-engine ../engine/
  mv rtpmidid.ini ../
  for p in *.json; do mv \"\$p\" ../profiles/; done
  sync
  # Units, console font and the getty mask sit on the root filesystem: see root-install.sh.
  out=\$(sudo sh root-install.sh)
  rm root-install.sh rtpmidid.service seq-engine.service console-setup
  if [ \"\$out\" = changed ]; then
    sudo systemctl daemon-reload
    sudo systemctl enable -q rtpmidid seq-engine
    sudo systemctl stop getty@tty1
    # getty left tty1 private; the engine writes to it through the tty group.
    sudo chmod 620 /dev/tty1
    sudo systemctl restart console-setup
  fi
  sudo systemctl restart rtpmidid seq-engine
  sleep 2
  systemctl is-active rtpmidid seq-engine"
