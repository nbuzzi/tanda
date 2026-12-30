# What `--workers` gives a server

`run.py` starts one server for each row and asks it from clients that keep their connection and ask again as soon as they are answered. Build both
with `cargo build --release -p tanda-cli`, then:

```sh
python3 bench/serve/run.py --tanda after=target/release/tanda --tanda before=PATH_OF_AN_OLDER_BUILD
```

The clients run on the same computer and take processors too. In "a quick request beside others that wait" the times are those of the quick
request alone; the requests per second count both. "Processor µs" is what the server alone used of processors for each request, the middle round
of those. On a computer that others use, requests per second swing widely between rounds (`results.json` has each one), and this column much less.

<!-- table -->
12 processors, Linux x86_64. Each number is the middle one of 5 rounds of 3 s. The load of the computer was 6.6 before and 7.6 after.

| Case | Clients | Build | Workers | Requests per second | p50 ms | p99 ms | Processor µs per request |
|---|---:|---|---:|---:|---:|---:|---:|
| a handler that does nothing | 64 | after | 1 | 24473 | 1.25 | 22.58 | 29.3 |
| a handler that does nothing | 64 | after | 4 | 29743 | 1.5 | 11.5 | 39.7 |
| a handler that does nothing | 64 | after | 12 | 21423 | 1.83 | 17.56 | 48.6 |
| a handler that does nothing | 64 | before | 1 | 27332 | 1.13 | 23.28 | 31.5 |
| a handler that computes | 32 | after | 1 | 590 | 39.63 | 277.86 | 1445.5 |
| a handler that computes | 32 | after | 4 | 1568 | 13.36 | 142.88 | 1703.8 |
| a handler that computes | 32 | after | 12 | 1463 | 13.99 | 135.04 | 1835.7 |
| a handler that computes | 32 | before | 1 | 710 | 39.65 | 135.2 | 1321.3 |
| a handler that waits 10 ms | 32 | after | 1 | 70 | 462.24 | 936.52 | 1534.7 |
| a handler that waits 10 ms | 32 | after | 4 | 291 | 100.25 | 292.63 | 1315.5 |
| a handler that waits 10 ms | 32 | after | 12 | 684 | 33.12 | 345.11 | 667.3 |
| a handler that waits 10 ms | 32 | before | 1 | 82 | 395.67 | 815.67 | 844.4 |
| password_hash | 16 | after | 1 | 42 | 391.99 | 703.99 | 23840.0 |
| password_hash | 16 | after | 4 | 97 | 155.85 | 360.1 | 26689.7 |
| password_hash | 16 | after | 12 | 124 | 100.14 | 468.28 | 34150.9 |
| password_hash | 16 | before | 1 | 29 | 549.5 | 1288.92 | 34456.5 |
| waits, and 1 of 10 runs alone | 32 | after | 1 | 114 | 292.69 | 604.35 | 469.2 |
| waits, and 1 of 10 runs alone | 32 | after | 4 | 339 | 90.0 | 215.14 | 746.3 |
| waits, and 1 of 10 runs alone | 32 | after | 12 | 623 | 46.45 | 161.27 | 503.6 |
| waits, and 1 of 10 runs alone | 32 | before | 1 | 109 | 296.38 | 597.92 | 496.2 |
| a quick request beside others that wait | 32 | after | 1 | 166 | 176.99 | 408.05 | 319.1 |
| a quick request beside others that wait | 32 | after | 4 | 688 | 40.3 | 115.59 | 517.3 |
| a quick request beside others that wait | 32 | after | 12 | 1712 | 10.42 | 99.21 | 374.1 |
| a quick request beside others that wait | 32 | before | 1 | 176 | 164.88 | 412.34 | 502.8 |
<!-- end -->
