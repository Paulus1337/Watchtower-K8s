FROM rust:1.100.1-alpine3.25@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"
RUN --network=none cargo build --release --locked --offline

FROM scratch
COPY --from=build /src/target/release/watchtower-k8s /watchtower-k8s
USER 65532:65532
ENTRYPOINT ["/watchtower-k8s"]
