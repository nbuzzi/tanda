# Tanda in a container: the command, without a shell, and not as root. docs: https://tandalang.dev/docker/
#
#   docker build -t tanda https://github.com/nbuzzi/tanda.git
#   docker run --rm tanda -e '(1..=10).sum()'
#
# Only the file `tanda`, for a Linux with glibc 2.35 or newer (Ubuntu 22.04, Debian 12):
#
#   docker build --target binary --output . https://github.com/nbuzzi/tanda.git

FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p tanda-cli \
 && install -D target/release/tanda /out/tanda \
 && install -d -o 65532 -g 65532 /data

FROM scratch AS binary
COPY --from=build /out/tanda /tanda

# glibc, libgcc and certificates, and nothing else. The user 65532 is its `nonroot`.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/tanda /usr/local/bin/tanda
# The project folder: what a program writes goes here, so put a volume on it.
COPY --from=build --chown=65532:65532 /data /data
WORKDIR /data
ENTRYPOINT ["/usr/local/bin/tanda"]
CMD ["--help"]
