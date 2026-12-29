# The sample API in a container. `tanda` is the image of the Dockerfile at the root of the repository.
FROM tanda
COPY api.tanda health.tanda /app/
EXPOSE 8080
# On SIGTERM tanda answers the requests that it has, for up to 8 s, and ends. Docker waits for 10 s.
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["/usr/local/bin/tanda", "/app/health.tanda", "--read-only", "--allow-net=127.0.0.1:8080"]
# 0.0.0.0 is inside of the container. Who reaches it from outside is decided by `docker run -p`.
CMD ["/app/api.tanda", "--allow-listen=0.0.0.0:8080", "--allow-env=API_TOKEN", "--seconds", "0", "--", "0.0.0.0:8080"]
