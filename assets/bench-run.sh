#!/bin/sh
# Inkdown benchmark: startup, full render, typing, scrolling, RAM, CPU and GPU, for a small
# and a big file in both rich-view layouts. Everything runs in a hidden headless GNOME
# session (mutter --headless), so nothing opens on screen. Usage: assets/bench-run.sh
set -eu
# Absolute, so the "$self" --inner calls below still work after the cd.
self=$(realpath "$0")
cd "$(dirname "$self")/.."

if [ "${1:-}" = --inner ]; then
    # Inside a private D-Bus session. $2: command, $3: config dir, $4: log, $5: file.
    mutter --headless --no-x11 --wayland-display=inkdown-bench --virtual-monitor 1400x1000 >/dev/null 2>&1 &
    mutter=$!
    sleep 2
    echo "bench launch-epoch-ns $(date +%s%N)" >"$4"
    WAYLAND_DISPLAY=inkdown-bench XDG_CONFIG_HOME=$3 $2 "$5" 2>>"$4" &
    app=$!
    (sleep 120; kill $app 2>/dev/null) &
    # The reference editor doesn't quit by itself: measure it once it has settled.
    [ "$2" = "$BIN" ] || (sleep 6; awk '/^(Rss|Pss):/ {print "bench loaded-" tolower(substr($1,1,length($1)-1)) "-mib", $2/1024}' \
        /proc/$app/smaps_rollup >>"$4"; kill $app) &
    while kill -0 $app 2>/dev/null; do
        if command -v nvidia-smi >/dev/null; then
            nvidia-smi --query-compute-apps=pid,used_memory --format=csv,noheader,nounits |
                awk -F', ' -v p=$app '$1 == p {print "bench gpu-mem-mib", $2}' >>"$4"
            nvidia-smi pmon -c 1 -s u | awk -v p=$app '$2 == p && $4 ~ /^[0-9]+$/ {print "bench gpu-sm-percent", $4}' >>"$4"
        else
            sleep 1
        fi
    done
    kill $mutter
    exit
fi

cargo build --release -q
size=$(stat -c %s target/release/inkdown)
cargo build --release -q --features bench --target-dir target/bench
export BIN=target/bench/release/inkdown
work=$(mktemp -d)
# BENCH_KEEP=1 keeps the raw logs.
[ -n "${BENCH_KEEP:-}" ] && echo "logs: $work" >&2 || trap 'rm -rf "$work"' EXIT
cp assets/samples/demo.md "$work/small.md"
for _ in $(seq 35); do cat assets/samples/demo.md; done >"$work/big.md"
for layout in continuous blocks; do
    mkdir -p "$work/$layout/inkdown"
    # restore-tabs off: a run must never reopen the user's own tabs from last time.
    printf '[View]\nlayout=%s\nrestore-tabs=false\n' $layout >"$work/$layout/inkdown/settings.ini"
done

runs=""
for file in small big; do
    for layout in continuous blocks; do
        echo "running $file / $layout…" >&2
        cp "$work/$file.md" "$work/run.md"
        dbus-run-session -- "$self" --inner "$BIN" "$work/$layout" "$work/$file-$layout.log" "$work/run.md" 2>/dev/null
        runs="$runs $file-$layout"
    done
    if command -v gnome-text-editor >/dev/null; then
        echo "running $file / GNOME Text Editor…" >&2
        cp "$work/$file.md" "$work/run.md"
        dbus-run-session -- "$self" --inner "gnome-text-editor --standalone" "$work/continuous" "$work/$file-gte.log" "$work/run.md" 2>/dev/null
    fi
done

# Last value of a key in a log ("-" when missing); max for sampled keys.
val() { awk -v k="$2" '$1 == "bench" && $2 == k {v = $3} END {print (v == "" ? "-" : v)}' "$1"; }
max() { awk -v k="$2" '$1 == "bench" && $2 == k && $3 > m {m = $3} END {print (m == "" ? "-" : m)}' "$1"; }
startup() {
    awk '$2 == "launch-epoch-ns" {a = $3} $2 == "first-frame-epoch-ns" {b = $3}
         END {if (b) printf "%.0f", (b - a) / 1e6; else print "-"}' "$1"
}

lines=$(wc -l <"$work/big.md")
printf '\nInkdown benchmark — %s, %s\n' "$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | sed 's/^ //')" \
    "$(command -v nvidia-smi >/dev/null && nvidia-smi --query-gpu=name --format=csv,noheader || echo 'GPU n/a')"
printf 'small = assets/samples/demo.md (%s lines), big = 35 copies (%s lines). Release binary: %s MiB.\n\n' \
    "$(wc -l <assets/samples/demo.md)" "$lines" "$(awk -v s=$size 'BEGIN {printf "%.1f", s / 1048576}')"
row() { # label, key or function, then logs
    label=$1 kind=$2 key=$3
    printf '| %s |' "$label"
    for r in $runs; do printf ' %s |' "$($kind "$work/$r.log" "$key")"; done
    printf '\n'
}
printf '| |'; for r in $runs; do printf ' %s |' "$r"; done; printf '\n|---|'
for _ in $runs; do printf -- '---:|'; done; printf '\n'
row "Startup to first frame (ms)" startup -
row "  of which main() to first frame (ms)" val main-to-first-frame-ms
row "Full render (ms)" val full-render-ms
row "Paint after full render (ms)" val full-render-paint-ms
row "RAM after open, PSS (MiB)" val loaded-pss-mib
row "RAM after open, RSS (MiB)" val loaded-rss-mib
row "RAM after open, private (MiB)" val loaded-private-mib
row "RAM at the end, PSS (MiB)" val end-pss-mib
row "Idle CPU (%)" val idle-cpu-percent
row "Frames drawn while idle (5 s)" val idle-frames
row "Keystroke: render, median (ms)" val edit-render-median-ms
row "Keystroke: render, p95 (ms)" val edit-render-p95-ms
row "Keystroke: paint, median (ms)" val edit-paint-median-ms
row "Keystroke: CPU per edit (ms)" val edit-cpu-ms-per-edit
row "Scroll: CPU per frame (ms)" val scroll-cpu-ms-per-frame
row "Scroll: pages" val scroll-pages
row "GPU memory (MiB)" max gpu-mem-mib
row "GPU busy, max (%)" max gpu-sm-percent
if [ -f "$work/small-gte.log" ]; then
    printf '\nGNOME Text Editor on the same files, for reference (RAM once settled, GPU memory):\n'
    for f in small big; do
        printf '  %s: PSS %s MiB, RSS %s MiB, GPU %s MiB\n' $f "$(val "$work/$f-gte.log" loaded-pss-mib)" \
            "$(val "$work/$f-gte.log" loaded-rss-mib)" "$(max "$work/$f-gte.log" gpu-mem-mib)"
    done
fi
