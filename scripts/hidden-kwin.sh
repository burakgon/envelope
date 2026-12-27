#!/bin/bash
# hidden-kwin.sh OUT COMMAND...: runs COMMAND in a session that nobody sees
# (KWin, drawn by the real graphics card), with folders of its own, and ends
# with it. In there `hidden-picture FILE` takes a picture of the screen. OUT is
# a folder for what the session has to say.
#
#   SIZE=3840x2160 SCALE=1.5   the screen (1400x900 and 1)
#   CARD=0000:02:00.0          only this graphics card is there, of several
#
# The runtime directory is its own as well. With the real one, the hidden
# session's accessibility service takes over the socket of the real one's and
# deletes it at its end.
set -u
if [ -z "${HIDDEN_KWIN:-}" ]; then
  out=$(realpath -m "$1"); shift
  home=$(mktemp -d "${TMPDIR:-/tmp}/hidden-kwin.XXXX")
  trap 'rm -rf --one-file-system "$home"' EXIT
  mkdir -p "$home"/{config,data,cache,state,bin} "$out"
  mkdir -m 700 "$home/run"
  printf '#!/bin/sh\nQT_QPA_PLATFORM=wayland exec timeout 15 spectacle -b -n -f -o "$1" >/dev/null 2>&1\n' >"$home/bin/hidden-picture"
  chmod 755 "$home/bin/hidden-picture"
  # Whatever is started in there ends with it, and an AppImage may be mounted.
  room=(bwrap --die-with-parent --unshare-pid --cap-add CAP_SYS_ADMIN --dev-bind / / --proc /proc)
  if [ -n "${CARD:-}" ]; then
    room+=(--tmpfs /dev/dri)
    for node in /dev/dri/by-path/pci-"$CARD"-*; do
      node=$(readlink -f "$node"); room+=(--dev-bind "$node" "$node")
    done
  fi
  env -u DISPLAY -u WAYLAND_DISPLAY -u APPDIR -u APPIMAGE -u LD_LIBRARY_PATH HIDDEN_KWIN="$out" PATH="$home/bin:$PATH" \
    XDG_RUNTIME_DIR="$home/run" XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" \
    XDG_CACHE_HOME="$home/cache" XDG_STATE_HOME="$home/state" \
    XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=KDE KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1 \
    "${room[@]}" -- dbus-run-session -- bash "$0" "$@" 2>"$out/session.txt"
  exit
fi
size=${SIZE:-1400x900}
kwin_wayland --virtual --no-lockscreen --width "${size%x*}" --height "${size#*x}" --socket wayland-hidden >"$HIDDEN_KWIN/kwin.txt" 2>&1 &
kwin=$!
for _ in $(seq 80); do [ -S "$XDG_RUNTIME_DIR/wayland-hidden" ] && break; sleep 0.1; done
export WAYLAND_DISPLAY=wayland-hidden
[ "${SCALE:-1}" = 1 ] || { kscreen-doctor "output.1.scale.$SCALE" >/dev/null 2>&1; sleep 1; }
"$@"
end=$?
kill $kwin 2>/dev/null
exit $end
