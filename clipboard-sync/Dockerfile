FROM rust:1-bookworm AS build

WORKDIR /src
COPY . .
RUN cargo build --release -p palmforge-clipboard-broker

FROM debian:bookworm-slim

WORKDIR /data
COPY --from=build /src/target/release/palmforge-clipboard-broker /usr/local/bin/palmforge-clipboard-broker
VOLUME ["/data"]
EXPOSE 47810
ENTRYPOINT ["palmforge-clipboard-broker", "--port", "47810", "--data", "/data/broker.json"]
