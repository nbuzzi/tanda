bash review-lower-rt/again.sh build random:0:300:100
for f in chars_500 chars_2000 chars_wide_500 chars_wide_2000; do bash review-lower-rt/count.sh @$f; done
bash review-lower-rt/all.sh random:1000:4000:500
