# Toolbox image for the benchmarks: Rust toolchain, oha (load generator), Bun, jq, taskset.
# The repository is mounted at /app at run time; nothing is copied in.
FROM oven/bun:1-debian AS bun

FROM rust:1-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl jq util-linux \
    && rm -rf /var/lib/apt/lists/*
# Prebuilt oha release binary (building it needs make and takes minutes).
ARG OHA_VERSION=1.17.0
RUN curl -fsSL -o /usr/local/bin/oha \
      "https://github.com/hatoo/oha/releases/download/v${OHA_VERSION}/oha-linux-$(dpkg --print-architecture)" \
    && chmod +x /usr/local/bin/oha
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun
WORKDIR /app/benchmarks
