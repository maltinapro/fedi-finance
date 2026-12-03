# Multi-stage build of the FediFinance API: build in the full Rust image, run in a minimal distroless
# image (glibc + CA certificates, no shell or package manager) as an unprivileged user.
# Build from the backend/ directory: docker build -t fedifinance-api backend

FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p fedifinance-api \
    && cp target/release/fedifinance-api /fedifinance-api

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /fedifinance-api /usr/local/bin/fedifinance-api
USER nonroot:nonroot
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/fedifinance-api"]
CMD ["serve"]
