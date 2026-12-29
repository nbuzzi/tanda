# 051: Tanda in a container and on a server

**Status: accepted.** Builds on [023](023-imports-annotations-and-services.md) and [050](050-tanda-as-wasi.md).

**Question.** Somebody has an API in one file. What do we give them so that it runs on a server, and what do we promise about it?

## Decided

- **`Dockerfile` at the root is the image of the command**, so `docker build https://github.com/nbuzzi/tanda.git` works without a clone. It compiles in Debian 12 and runs in `distroless/cc`: `tanda`, the libraries of C and certificates, without a shell, as the user
  65532. The file needs glibc 2.35, which Ubuntu 22.04 and Debian 12 have, and Amazon Linux 2023 does not. `--target binary` gives only the file, so nobody compiles on a small server.
- **No static file.** With musl it would be smaller still, but `extern` could not load libraries, and two kinds of `tanda` would have to be tested.
- **The health check is a program in Tanda.** The image has no `curl`, and does not get one for this.
- **`deploy/` has everything that the guides show**, and a test compares the pages with it. The programs of the pages run in `check-examples`.
- **An update starts the new version beside the old one**, on a second port, and tells the proxy when it answers. `web_serve` ends at once on SIGTERM: a request that was read and not answered yet is lost. A restart under load gave 12 answers with 502 in 2018 requests,
  and the change of ports none in 1973.
- **Caddy first, nginx as an alternative.** Caddy gets certificates by itself, and `web_serve` has no TLS. Its connections to the server are kept for 3 s, because `web_serve` closes a quiet one after 5 s, and a request sent in that moment would fail.

## Open

- `web_serve` could answer what it has read before it ends. Then a plain restart loses nothing either, also in Docker and at the clouds, which send SIGTERM too.
- Images in a registry, and for arm64. Publishing them is a decision of the maintainer.
