# Stage 1: Build Probare CLI (`probare`) and standalone offline verifier (`probare-verify`)
FROM rust:1.85-slim AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    ca-certificates \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src/probare
COPY . .

RUN cargo build --workspace --release

# Stage 2: Hermetic Runtime with Pinned Upstream Z3 + cvc5 (SHA-256 verified) and Clang ASan/UBSan
FROM ubuntu:24.04 AS runtime

ARG DEBIAN_FRONTEND=noninteractive
ARG Z3_VERSION=4.13.4
ARG Z3_SHA256=93f91f9c6f4a00a041c19fc7a74adc1f441c8244ce70d486e19abcd89c6a014b
ARG CVC5_VERSION=1.4.2
ARG CVC5_SHA256=7eb18f8c814c36a46c5a7d003983e9cfbc4b0a9828d6dd596239291bd4cc61d8

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    clang \
    curl \
    gcc \
    libc6-dev \
    libclang-rt-18-dev \
    libstdc++6 \
    llvm \
    unzip \
    && curl -fsSL "https://github.com/Z3Prover/z3/releases/download/z3-${Z3_VERSION}/z3-${Z3_VERSION}-x64-glibc-2.35.zip" -o /tmp/z3.zip \
    && echo "${Z3_SHA256}  /tmp/z3.zip" | sha256sum -c - \
    && unzip -q /tmp/z3.zip -d /tmp/z3 \
    && install -m 0755 "/tmp/z3/z3-${Z3_VERSION}-x64-glibc-2.35/bin/z3" /usr/local/bin/z3 \
    && curl -fsSL "https://github.com/cvc5/cvc5/releases/download/cvc5-${CVC5_VERSION}/cvc5-Linux-x86_64-static.zip" -o /tmp/cvc5.zip \
    && echo "${CVC5_SHA256}  /tmp/cvc5.zip" | sha256sum -c - \
    && unzip -q /tmp/cvc5.zip -d /tmp/cvc5 \
    && install -m 0755 /tmp/cvc5/cvc5-Linux-x86_64-static/bin/cvc5 /usr/local/bin/cvc5 \
    && rm -rf /tmp/z3 /tmp/z3.zip /tmp/cvc5 /tmp/cvc5.zip /var/lib/apt/lists/* \
    && /usr/local/bin/z3 --version \
    && /usr/local/bin/cvc5 --version | head -n 1 \
    && printf 'int main(void) { return 0; }\n' | clang -x c -O0 -g -fsanitize=address,undefined -fno-sanitize-recover=all - -o /tmp/san_smoke \
    && rm -f /tmp/san_smoke

COPY --from=builder /usr/src/probare/target/release/probare /usr/local/bin/probare
COPY --from=builder /usr/src/probare/target/release/probare-verify /usr/local/bin/probare-verify

WORKDIR /opt/probare
COPY conformance-c /opt/probare/conformance-c
COPY test_key.pub /opt/probare/test_key.pub
COPY scripts/demo_v1.sh /opt/probare/scripts/demo_v1.sh
COPY scripts/run_conformance.sh /opt/probare/scripts/run_conformance.sh

RUN chmod 0755 /opt/probare/scripts/demo_v1.sh /opt/probare/scripts/run_conformance.sh \
    && printf '%s\n' \
        '#!/usr/bin/env bash' \
        'set -euo pipefail' \
        'if [ "$#" -eq 0 ]; then' \
        '  exec /opt/probare/scripts/demo_v1.sh' \
        'fi' \
        'if [ "$1" = "demo" ]; then' \
        '  shift' \
        '  exec /opt/probare/scripts/demo_v1.sh "$@"' \
        'fi' \
        'if [ "$1" = "probare-verify" ]; then' \
        '  shift' \
        '  exec /usr/local/bin/probare-verify "$@"' \
        'fi' \
        'exec /usr/local/bin/probare "$@"' \
        > /usr/local/bin/probare-entrypoint.sh \
    && chmod 0755 /usr/local/bin/probare-entrypoint.sh

ENTRYPOINT ["/usr/local/bin/probare-entrypoint.sh"]
