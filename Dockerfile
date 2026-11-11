FROM rust:1.80-slim as builder

# Install build dependencies for LLVM, SMT solvers, and compilers
RUN apt-get update && apt-get install -y \
    build-essential \
    cmake \
    git \
    llvm \
    clang \
    libclang-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src/probare
COPY . .

# Build release artifacts
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y \
    llvm \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /usr/src/probare/target/release/probare /usr/local/bin/probare

ENTRYPOINT ["/usr/local/bin/probare"]
