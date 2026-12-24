# One turn in the queue of the laboratory: everything that is left
export TOP=$PWD; W=$PWD/x64work; cp review-x64/*.sh review-x64/*.py $W/; mkdir -p $W/src/review-x64; cp review-x64/*.py $W/src/review-x64/
docker rm -f tanda-x64-wine > /dev/null 2>&1
docker run -d --rm --name tanda-x64-wine --cpus 2 --memory 4g -v $W:/w rust:1-slim-trixie bash -c 'bash /w/wine.sh > /w/wine.txt 2>&1; chmod 666 /w/wine.txt'
rm -f $W/log.txt; cd $W; bash job.sh borders
deep() { for n in 500 4000 17000; do python3 big.py deep $n > d.tanda; for k in "" --native; do s=$(date +%s); timeout 400 ./tanda --seconds 600 $k d.tanda 2>&1 | tail -2 | cut -c1-200; echo "$n [$k] $(( $(date +%s) - s )) s"; done; done
  for n in 1000 2000 4000; do python3 big.py texts $n > t.tanda; ./look t.tanda; ./tanda t.tanda; ./tanda --native t.tanda; done; }
deep > deep.txt 2>&1
PROGRAMS="map_keys join_text word_freq" bash job.sh ideas
cat log.txt
