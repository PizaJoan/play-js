# Tests the project and builds the Linux and Windows binaries. See README.md.
FROM rust:1.100-bookworm AS base
RUN apt-get update && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64
RUN rustup target add x86_64-pc-windows-gnu && rustup component add clippy rustfmt
WORKDIR /src
# The stages below run in parallel, so they get the dependencies from here.
COPY Cargo.toml Cargo.lock build.rs ./
RUN mkdir src && touch src/lib.rs && cargo fetch --locked
COPY . .

FROM base AS test
RUN --mount=type=cache,target=/src/target,id=rust-runjs-test \
    cargo fmt --check \
    && cargo clippy --locked --all-targets -- -D warnings \
    && cargo test --locked

FROM base AS linux
RUN --mount=type=cache,target=/src/target,id=rust-runjs-linux \
    cargo build --locked --release && cp target/release/rust-runjs /rust-runjs

FROM base AS windows
RUN --mount=type=cache,target=/src/target,id=rust-runjs-windows \
    cargo build --locked --release --target x86_64-pc-windows-gnu \
    && cp target/x86_64-pc-windows-gnu/release/rust-runjs.exe /rust-runjs.exe

# Only for `--target icon`, after a change to icon.svg.
FROM debian:bookworm-slim AS icon-images
RUN apt-get update && apt-get install -y --no-install-recommends imagemagick librsvg2-bin
COPY assets/icon.svg /
RUN mkdir /icons && cd /icons \
    && for size in 16 20 24 32 40 48 64 256; do \
        rsvg-convert --width $size --height $size /icon.svg --output /tmp/$size.png || exit 1; \
    done \
    && cp /tmp/256.png icon.png \
    && convert $(ls -v /tmp/*.png) icon.ico

FROM scratch AS icon
COPY --from=icon-images /icons /

FROM scratch
COPY --from=linux /rust-runjs /linux/
COPY --from=windows /rust-runjs.exe /windows/
