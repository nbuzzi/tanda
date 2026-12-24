cd ~/tanda-lang; for s in 12 13 14; do until python win.py tanda-review-speed "bash review/winfuzz.sh $s \${PARTS:-8}"; do [ $? = 75 ] || break; sleep 75; done; done
