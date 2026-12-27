# The oldest Ubuntu that has WebKitGTK 4.1. What is built here runs with glibc 2.35 or newer.
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl desktop-file-utils file git libgtk-3-dev librsvg2-dev libwebkit2gtk-4.1-dev \
      patchelf pkg-config python3 shared-mime-info wget xdg-utils xz-utils \
      dbus-x11 fonts-dejavu-core imagemagick webkit2gtk-driver x11-utils xdotool xvfb \
    && rm -rf /var/lib/apt/lists/*
# For the test: something has to close a window as a person does.
RUN apt-get update && apt-get install -y --no-install-recommends openbox wmctrl && rm -rf /var/lib/apt/lists/*
ARG NODE=22.23.4
ARG RUST=stable
RUN curl -fsSL "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz" | tar -xJ -C /usr/local --strip-components=1
ENV RUSTUP_HOME=/opt/rustup
RUN curl -fsSL https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --profile minimal --component clippy,rustfmt --default-toolchain "$RUST" && chmod -R a+rX /opt
ENV PATH=/opt/cargo/bin:$PATH
# linuxdeploy is an AppImage itself, and a container has no FUSE.
ENV APPIMAGE_EXTRACT_AND_RUN=1
