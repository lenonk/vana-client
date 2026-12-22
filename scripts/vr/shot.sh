#!/usr/bin/env bash
# Grabs the virtual headset's window (scripts/vr/sim.sh) into an image, both eyes side by side:
#   scripts/vr/shot.sh out.png
# Needs xprop and ImageMagick's import; the window is an X11 one (XWayland on a Wayland desktop).
set -u
OUT="$1"
for id in $(xprop -root _NET_CLIENT_LIST | sed 's/.*# //; s/,//g'); do
	case "$(xprop -id "$id" WM_NAME 2>/dev/null)" in
	*Monado*)
		import -window "$id" "$OUT" && exit 0
		;;
	esac
done
echo "no Monado window found"
exit 1
