T0=$(sed -n '/^T=/,/^r()/p' /r/lang.sh); sed -n 1,2p /r/lang.sh > /tmp/h.sh; . /tmp/h.sh; echo "packages after $SECONDS s"; eval "$T0"; cd /tmp/t
Xvfb :5 -screen 0 1400x900x24 >/dev/null 2>&1 & export DISPLAY=:5; sleep 2; openbox >/dev/null 2>&1 & sleep 1
kb() { local a=$(ps -o rss= -p $1) b=$(pgrep -P $1 | xargs -r -n1 ps -o rss= -p); echo "$1's KB: $a / $b"; }
echo "##### close() in par_map, and the permissions again"; for T in /b/tanda-old /b/tanda; do for f in parclose parhid parimage; do r $T $W $f.tanda; done; done; r $T test parclose.tanda; r $T open.tanda; r $T test intest.tanda --seconds 3; r $T --plan $W open.tanda; r /b/embed
echo "##### values"; L=60 r $T $W values.tanda
$T $W --seconds 0 minutes.tanda >/tmp/minutes 2>&1 & M=$!; MS=$SECONDS; sleep 5; echo "minutes after 5 s: $(kb $M) $(head -c 300 /tmp/minutes)"
win() { for z in $(seq 1 100); do I=$(wmctrl -l | grep " $1\$" | head -1 | cut -d' ' -f1); [ -n "$I" ] && break; sleep .2; done; [ -z "$I" ] && echo "no window $1: $(head -c 300 /tmp/o)"; sleep .3; wmctrl -i -a "$I"; sleep .3; }
echo "##### one long operation"
r $T $W --seconds 2 longtext.tanda; ls out.txt
for s in INT TERM; do for d in 6 9; do $T $W --seconds 0 longtext.tanda >/tmp/o 2>&1 & P=$!; win Long; sleep $d; s0=$(date +%s%N); kill -$s $P; wait $P; echo "$s after $d s: [$?] $(( ($(date +%s%N)-s0)/1000000 )) ms: $(tail -n 3 /tmp/o | tr '\n' '|')"; ls out.txt 2>&1; done; done
echo "##### come and go"; r /usr/bin/time -f "%M KB %e s" $T $W closing.tanda
echo "##### the game"
key() { xdotool keydown $1; sleep $2; xdotool keyup $1; }
rm -rf /tmp/g; mkdir /tmp/g; cp stones.tanda notes.tanda /tmp/g; cd /tmp/g; echo 0 > best.txt
$T $W --seconds 0 stones.tanda >/tmp/o 2>&1 & P=$!; win Stones
import -window root /out/s1.png; xdotool keydown Left; sleep .4; import -window root /out/s2.png; xdotool keyup Left; key Right 2; import -window root /out/s3.png
for i in $(seq 1 12); do key Left .5; key Right .5; done; import -window root /out/s4.png; sleep 8; import -window root /out/s5.png; xdotool key space; sleep .7; import -window root /out/s6.png; wmctrl -c Stones; wait $P; echo "stones ends with $?: $(tail -n 3 /tmp/o); best.txt: $(cat best.txt)"
$T $W --seconds 0 notes.tanda >/tmp/o 2>&1 & P=$!; win Notes; eval $(timeout 5 xdotool getwindowgeometry --shell $I)
xdotool type --delay 60 'Hello World, 1+1=2!'; import -window root /out/n1.png; xdotool key Return; sleep .2; xdotool type --delay 60 'abcd'; xdotool key BackSpace BackSpace; sleep .2; xdotool mousemove $((X+340)) $((Y+34)); sleep .3; import -window root /out/n2.png; xdotool click 1; sleep .3; xdotool key Return; xdotool type --delay 60 'not added'; xdotool mousemove $((X+200)) $((Y+200)) click 1; sleep .3
wmctrl -c Notes; wait $P; echo "notes ends with $?: $(tail -n 3 /tmp/o)"; cat -A notes.txt; r $T undo; cd /tmp/t
echo "##### counted instructions of one frame"
c() { timeout 400 valgrind --tool=callgrind --callgrind-out-file=/tmp/c.$1.$2 $T $W --seconds 0 $1.tanda -- $2 2>&1 | grep Collected | grep -o '[0-9]*$'; }
for g in game game-notext game-noimages; do a=$(c $g 3); b=$(c $g 13); echo "$g: $(( (b-a)/10 )) a frame"; done; callgrind_annotate /tmp/c.game.13 | grep -v '^--\|^$' | sed -n 8,30p | cut -c1-170
while [ $((SECONDS-MS)) -lt 200 ]; do sleep 2; done; echo "##### minutes, after $((SECONDS-MS)) s: $(kb $M)"; wmctrl -c Minutes; wait $M; echo "[$?] $(tail -c 300 /tmp/minutes)"
chmod -R a+rwX /out
