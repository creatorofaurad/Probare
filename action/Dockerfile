# Stage 1: Build Probare CLI, Probare-Fuzz, Probare-Verify, and AFL++ Custom Mutator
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

RUN cargo build --release -p probare-cli -p probare-fuzz -p probare-verify \
    && gcc -shared -O2 -fPIC -Wall -Wextra -Werror \
       -o /usr/src/probare/target/release/libprobare_mutator.so \
       crates/probare-fuzz/mutator/probare_mutator.c -lpthread

# Stage 2: Minimal Runtime with Z3, cvc5, AFL++, afl-clang-fast, and Clang
FROM debian:bookworm-slim AS runtime

ARG CVC5_VERSION=1.2.0

RUN apt-get update && apt-get install -y --no-install-recommends \
    afl++ \
    ca-certificates \
    clang \
    curl \
    gcc \
    libc6-dev \
    llvm \
    unzip \
    z3 \
    && curl -fsSL "https://github.com/cvc5/cvc5/releases/download/cvc5-${CVC5_VERSION}/cvc5-Linux-x86_64-static.zip" -o /tmp/cvc5.zip \
    && unzip -q /tmp/cvc5.zip -d /tmp/cvc5 \
    && install -m 0755 /tmp/cvc5/cvc5-Linux-x86_64-static/bin/cvc5 /usr/local/bin/cvc5 \
    && rm -rf /tmp/cvc5 /tmp/cvc5.zip /var/lib/apt/lists/*

COPY --from=builder /usr/src/probare/target/release/probare /usr/local/bin/probare
COPY --from=builder /usr/src/probare/target/release/probare-fuzz /usr/local/bin/probare-fuzz
COPY --from=builder /usr/src/probare/target/release/probare-verify /usr/local/bin/probare-verify
COPY --from=builder /usr/src/probare/target/release/libprobare_mutator.so /usr/local/lib/probare/libprobare_mutator.so
COPY action/entrypoint.sh /usr/local/bin/entrypoint.sh

RUN chmod 0755 /usr/local/bin/entrypoint.sh \
    /usr/local/bin/probare \
    /usr/local/bin/probare-fuzz \
    /usr/local/bin/probare-verify

ENV PROBARE_MUTATOR_SO=/usr/local/lib/probare/libprobare_mutator.so

ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
