#!/bin/bash
# tries until the laboratory is free, at most about 3 hours
for i in $(seq 1 90); do bash ~/tanda-lang/lab.sh "$@" > /tmp/lab-$$ 2>&1; rc=$?; if [ $rc != 75 ]; then cat /tmp/lab-$$; echo "rc $rc after $i tries"; exit $rc; fi; sleep 110; done; echo never free; exit 75
