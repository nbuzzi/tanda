Windows 10 build 19045, Ryzen 5 5600G, 6 cores, 8 GB. Python 3.12.10, Node.js 22.24.0, rustc 1.100.1. Commit 8cd14c3 (branch native-first, not in main; the interpreter column is the same commit without --native). 2026-12-23. Whole process, milliseconds, median / smallest of 10 runs in alternating order after one that does not count. Other programs used 1.4 % of the processor before and 2.1 % after. Not made with run.py.
| | tanda | tanda --native | python | node | rust |
|---|---|---|---|---|---|
| start | 5.8 / 5.5 | 5.9 / 5.7 | 26.2 / 25.6 | 43.9 / 43.2 | 5.3 / 5.0 |
| fib | 49.9 / 48.7 | 10.5 / 10.1 | 125.7 / 121.9 | 52.7 / 51.2 | 7.0 / 6.7 |
| int_loop | 92.1 / 90.2 | 23.4 / 23.1 | 678.0 / 667.4 | 229.0 / 227.4 | 20.4 / 19.8 |
| mandelbrot | 129.7 / 127.8 | 13.7 / 13.1 | 297.6 / 287.4 | 53.2 / 52.0 | 11.5 / 11.2 |
| nbody | 160.9 / 158.6 | 9.9 / 9.4 | 113.1 / 111.3 | 53.0 / 52.2 | 6.0 / 5.9 |
| sort_ints | 67.5 / 66.8 | 92.8 / 91.0 | 380.1 / 363.1 | 572.9 / 546.1 | 31.8 / 30.3 |
| map_keys | 629.7 / 586.3 | 1297.8 / 1262.5 | 624.3 / 581.7 | 765.6 / 750.5 | 818.4 / 794.1 |
| join_text | 186.6 / 180.3 | 579.7 / 569.2 | 245.3 / 241.4 | 446.5 / 399.5 | 52.2 / 50.9 |
