#!/bin/sh
# Runs as root in the deploy's upload folder. Installs what lives on the root filesystem:
# the files below, and getty masked on tty1 (the engine draws its screen there). Under
# overlayroot the running system sees the root through a RAM overlay; the card's root is the
# read-only lower layer at /media/root-ro. A change goes into both, the lower one remounted
# writable just for it. Prints "changed" when anything changed.
set -eu
FILES="rtpmidid.service:/etc/systemd/system/rtpmidid.service
seq-engine.service:/etc/systemd/system/seq-engine.service
console-setup:/etc/default/console-setup"
MASK=/etc/systemd/system/getty@tty1.service

todo=""
for f in $FILES; do
  cmp -s "${f%%:*}" "${f#*:}" || todo="$todo $f"
done
mask=0
[ "$(readlink "$MASK" || true)" = /dev/null ] || mask=1
[ -z "$todo" ] && [ $mask = 0 ] && exit 0

roots="live"
[ "$(findmnt -no FSTYPE /)" = overlay ] && roots="/media/root-ro live"
for r in $roots; do
  root=""
  if [ "$r" != live ]; then
    root=$r
    mount -o remount,rw "$root"
  fi
  for f in $todo; do
    install -m644 "${f%%:*}" "$root${f#*:}"
  done
  [ $mask = 1 ] && ln -sf /dev/null "$root$MASK"
  if [ -n "$root" ]; then
    sync
    # The read-only remount can report busy for up to a minute or two after the write.
    for i in $(seq 1 30); do mount -o remount,ro "$root" && break; sleep 4; done
    if ! findmnt -no OPTIONS "$root" | grep -q '^ro'; then
      echo "card root left writable: run sudo mount -o remount,ro $root" >&2
      exit 1
    fi
  fi
done
echo changed
