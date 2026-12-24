# tanda build after save-and-stay
build-program (a893d13) stands on an old save-and-stay (5a4d1ca, a8a2e8e), so a merge of main collides in 18 files. Do not merge. When save-and-stay is in main (or its number with main 843dff5 is known):
new branch from it, cherry-pick 5c3fd88 38b6a54 b9a026e aa734c5 a893d13 and what the review adds, rename docs/decisions/012-one-file-to-give-away.md to 013, then user-folder.md, check.py on Linux, check.ps1 on Windows, PR, merge, tell Caudal Studio.
