(apt-get update && apt-get install -y valgrind xvfb) >/dev/null 2>&1
/speed/cost list
ins() { valgrind --tool=callgrind --callgrind-out-file=/dev/null /speed/cost $1 $2 2>&1 | grep Collected | grep -o '[0-9]*$'; }
for w in clear-720 clear-1080 clear-alpha-720 clear-alpha-1080 picture-whole-720 picture-whole-1080 sprites-opaque-720 sprites-holes-720 sprites-alpha-720 text-page-720 text-accents-720 show-same-720 show-same-1080 show-fit-from-320x180-1080 show-fit-from-1280x720-1080; do a=$(ins $w 1); b=$(ins $w 3); echo "$w: $(( (b-a)/2 )) instructions each time"; done
Xvfb :5 -screen 0 1920x1080x24 >/dev/null 2>&1 & sleep 2; export DISPLAY=:5
uptime; for s in 1280x720 1920x1080; do /speed/play pace 8 $s; done
fr() { valgrind --tool=callgrind --callgrind-out-file=/tmp/c$2 /speed/play frames 99 $2 $1 2>&1 | grep Collected | grep -o '[0-9]*$'; }
for s in 1280x720 1920x1080; do a=$(fr $s 3); b=$(fr $s 9); echo "a frame of show through X11, $s: $(( (b-a)/6 )) instructions"; done
callgrind_annotate /tmp/c9 | grep -v '^--\|^$' | sed -n 8,30p | cut -c1-150
