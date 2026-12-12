# Contributing to BEDRUST CORE

Thank you for your interest in contributing to BEDRUST CORE (`bedrust-core`).

## Workflow

1. Fork the repository and create a feature branch from `main` (for example, `feat/inventory-sync` or `fix/chunk-radius`).
2. Keep pull requests focused on a single change.
3. Run the full test suite and release build before opening a pull request:

```bash
cargo test --workspace
cargo build --workspace --release
```

## Engineering guidelines

- Primary language: stable Rust (Edition 2021). Prefer safe Rust; any `unsafe` block must document its safety invariants.
- Architecture boundaries: keep networking (`crates/net`) independent from gameplay, keep protocol codecs (`crates/protocol`) independent from world logic, and avoid circular crate dependencies.
- Bounded resources: cap all packet queues, decompression outputs, NBT nesting depths, and network buffers explicitly.
- Tests required: every bug fix or new feature must include automated unit or integration tests and compile with 0 warnings.
- Reference boundary: third-party Bedrock servers and protocol libraries may be studied as behavioral references only, never copied or bundled as runtime dependencies.
