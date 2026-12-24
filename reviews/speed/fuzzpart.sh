# bash review/winfuzz.sh SEED PARTS : 5000 programs each, main against vm (and the version with the assertion)
cd review/win; for q in $(seq 0 $(($2-1))); do python ../vmgen.py $1 $((q*5000)) $((q*5000+5000)) > p.txt
for v in main vm; do ./bin/vmrun-$v.exe r-$v 1 < p.txt 2>e-$v & done; ./bin/vmrun-proof.exe r-proof 1 < p.txt 2>e-proof & wait
cmp r-main r-vm && cmp r-main r-proof && echo SAME $q; grep -c panicked e-main e-vm e-proof; done; date +%T
