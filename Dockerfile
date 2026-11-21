FROM rust:1.85-slim AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    cmake \
    git \
    llvm \
    clang \
    libclang-dev \
    pkg-config \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src/probare
COPY . .

RUN cargo build --workspace --release \
    && gcc -shared -O2 -fPIC -Wall -Wextra -Werror \
       -o /usr/src/probare/target/release/libprobare_mutator.so \
       crates/probare-fuzz/mutator/probare_mutator.c -lpthread

FROM debian:bookworm-slim

ARG Z3_VERSION=4.13.3
ARG CVC5_VERSION=1.2.0
ARG CVC5_SHA256=d9ea9f1f58a57f9fb3f22b4d491e4f161b6c5a37b016dfcb497f85a6213d9228

RUN apt-get update && apt-get install -y --no-install-recommends \
    clang \
    llvm \
    gcc \
    libc6-dev \
    z3 \
    curl \
    unzip \
    ca-certificates \
    && curl -fsSL "https://github.com/cvc5/cvc5/releases/download/cvc5-${CVC5_VERSION}/cvc5-Linux-x86_64-static.zip" -o /tmp/cvc5.zip \
    && unzip -q /tmp/cvc5.zip -d /tmp/cvc5 \
    && install -m 0755 /tmp/cvc5/cvc5-Linux-x86_64-static/bin/cvc5 /usr/local/bin/cvc5 \
    && rm -rf /tmp/cvc5 /tmp/cvc5.zip /var/lib/apt/lists/*

COPY --from=builder /usr/src/probare/target/release/probare /usr/local/bin/probare
COPY --from=builder /usr/src/probare/target/release/probare-fuzz /usr/local/bin/probare-fuzz
COPY --from=builder /usr/src/probare/target/release/probare-verify /usr/local/bin/probare-verify
COPY --from=builder /usr/src/probare/target/release/libprobare_mutator.so /usr/local/lib/probare/libprobare_mutator.so

ENTRYPOINT ["/usr/local/bin/probare"]
