# All languages of this benchmark from the packages of one Ubuntu, so that nothing has to be installed on the machine itself.
# README.md has the commands. It is not needed: run.py works with whatever is installed.
FROM ubuntu:26.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates python3 nodejs cargo gcc libc6-dev libcjson-dev pkg-config golang-go dotnet-sdk-10.0 default-jdk-headless \
    lua5.4 luajit lua-cjson lua-filesystem \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /tanda
