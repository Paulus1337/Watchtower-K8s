FROM rust:1.100.1-alpine3.25@sha256:68c96a48cf7f805dc474b7f73379b03b79753d9894bf35d2fbdfa5c59b06e8b0 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"
RUN --network=none cargo build --release --locked --offline

FROM scratch
COPY --from=build /src/target/release/watchtower-k8s /watchtower-k8s
USER 65532:65532
ENTRYPOINT ["/watchtower-k8s"]
