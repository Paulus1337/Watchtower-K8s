FROM rust:1.101.0-alpine3.25@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"
RUN --network=none cargo build --release --locked --offline

FROM scratch
COPY --from=build /src/target/release/watchtower-k8s /watchtower-k8s
USER 65532:65532
ENTRYPOINT ["/watchtower-k8s"]
