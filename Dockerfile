FROM rust:1-bookworm AS builder
WORKDIR /usr/src/bedrust-core
COPY . .
RUN cargo build --workspace --release

FROM debian:bookworm-slim
RUN useradd -m -u 1000 bedrust-core
WORKDIR /app
COPY --from=builder /usr/src/bedrust-core/target/release/bedrust-core /usr/local/bin/bedrust-core
USER bedrust-core
EXPOSE 19132/udp
EXPOSE 19132/tcp
ENTRYPOINT ["bedrust-core"]
