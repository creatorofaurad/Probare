# Probare & Probare-Fuzz

**One command, two outcomes:** an unforgeable dual-solver proof (`PROVED`) or a replay-confirmed C crash reproducer (`REFUTED`), sealed in a 256-byte Ed25519-signed `.pch` v2 certificate.

- **Demo Video:** [Probare-Fuzz v1.0 Walkthrough](https://github.com/probare/probare/releases/tag/v1.0.0)
- **Guarantees & Specs:** [SOUNDNESS.md](SOUNDNESS.md) · [SLA.md](SLA.md) · [FINDINGS.md](FINDINGS.md) · [ARCHITECTURE.md](ARCHITECTURE.md) · [CONTRIBUTING.md](CONTRIBUTING.md)

## Install

```bash
cargo build --workspace --release
gcc -shared -O2 -fPIC -Wall -Wextra -Werror \
  -o crates/probare-fuzz/mutator/libprobare_mutator.so \
  crates/probare-fuzz/mutator/probare_mutator.c -lpthread
```

Or build the self-contained container (`z3` + `cvc5` + `clang` included):

```bash
docker build -t probare .
```

## Usage

```bash
# Formal dual-solver audit + directed fuzzing + exploit synthesis + .pch v2
./target/release/probare-fuzz audit \
  --target targets/zephyr-v4.4.2/drivers/virtio/virtio_common.c \
  --func virtio_isr --k 16 --time 60 --out ./fuzz_results

# Standalone <2MB, <10ms offline .pch v2 certificate verification
./target/release/probare-verify ./fuzz_results/triage/pch_*.pch --key test_key.pub
```

## Exit Codes

`0` (`PROVED`) · `10` (`REFUTED`) · `11` (`UNKNOWN`) · `20` (`ERROR`) · `64` (`USAGE`).
