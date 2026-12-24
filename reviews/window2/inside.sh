c() { echo "--- $1"; shift; rm -f /tmp/.X11-unix/X78; env "$@" 2>&1 | tail -n 12; }
c "10 s, comes to life while nobody waits" N=72 timeout 120 /bin-x/hostile life
c "10 s, comes to life in the middle of a try" N=73 MID=1 timeout 120 /bin-x/hostile life
c "100 at once" N=74 timeout 120 /bin-x/hostile threads
