cd review/win; python ../vmgen.py 3 0 1500 > pc.txt; ./bin/vmrun-main.exe c-main 1 < pc.txt 2>/dev/null
for f in 0 1 2 3 4 5 6; do FAULT=$f ./bin/vmrun-bad.exe c-$f 1 < pc.txt >/dev/null 2>e-$f; echo "fault $f: $(diff c-main c-$f | grep -c '^<') lines differ, $(grep -c panicked e-$f) panics"; done
cd ../..; bash review/winhole.sh; bash review/fuzzpart.sh 11 1
