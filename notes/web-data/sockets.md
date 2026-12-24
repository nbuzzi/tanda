# Sockets, commit 37c0f6a (not in main yet: do not publish before the merge, and measure again on the merged commit)
Windows 11, 16 processors, release, load tool on the same computer, one HTTP answer per request, 2026-12-24. Requests per second, Tanda / Rust server with threads:
1 connection 15,480 / 18,463; 16 connections 121,986 / 108,389; 64 connections missing / 132,646; a new connection each, 8 clients 4,417 / 2,472.
TCP echo 64 bytes: middle 48 us, 99 % 121 us (Rust 44, 113). UDP echo: 45 and 112 us.
Linux was too busy (load 15 to 65): no numbers for the site.
