#!/usr/bin/env bash
# Runs a command against a virtual headset, for VR work without wearing one: a Monado build's "remote" driver (no
# hardware is opened) with its compositor drawing both eyes into a desktop window. Only this command sees Monado
# (XR_RUNTIME_JSON); the system's own OpenXR runtime (SteamVR or another) is left alone.
#
#   MONADO_BUILD=/path/to/monado/build scripts/vr/sim.sh target/release/vana-client vr-check
#
# The service's log goes to $VR_SIM_LOG (default: monado-sim.log in the current directory). scripts/vr/shot.sh grabs
# the window while the command runs.
set -u
if [ -z "${MONADO_BUILD:-}" ]; then
	echo "set MONADO_BUILD to a Monado build directory (the one holding openxr_monado-dev.json)"
	exit 2
fi
SERVICE="$MONADO_BUILD/src/xrt/targets/service/monado-service"
MANIFEST="$MONADO_BUILD/openxr_monado-dev.json"
SOCKET="${XDG_RUNTIME_DIR:-/tmp}/monado_comp_ipc"
LOG="${VR_SIM_LOG:-monado-sim.log}"
for f in "$SERVICE" "$MANIFEST"; do
	[ -e "$f" ] || { echo "missing $f"; exit 2; }
done
if pgrep -x monado-service >/dev/null; then
	echo "a monado-service is already running: not starting a second one"
	exit 1
fi
rm -f "$SOCKET"
# The service polls stdin for a quit key: give it a pipe, held open by a sleeper.
FIFO="$PWD/.monado-sim.stdin.$$"
mkfifo "$FIFO"
sleep 100000 >"$FIFO" &
HOLD=$!
cleanup() {
	kill "$SVC" 2>/dev/null
	wait "$SVC" 2>/dev/null
	kill "$HOLD" 2>/dev/null
	rm -f "$FIFO"
}
P_OVERRIDE_ACTIVE_CONFIG=remote XRT_COMPOSITOR_FORCE_XCB=1 XRT_COMPOSITOR_XCB_FULLSCREEN=0 \
	"$SERVICE" <"$FIFO" >"$LOG" 2>&1 &
SVC=$!
trap cleanup EXIT
for _ in $(seq 1 100); do
	[ -S "$SOCKET" ] && break
	sleep 0.1
done
if [ ! -S "$SOCKET" ]; then
	echo "monado-service did not start (log: $LOG)"
	exit 1
fi
XR_RUNTIME_JSON="$MANIFEST" "$@"
