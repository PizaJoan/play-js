# Tests the project and builds the Linux program. See README.md.
FROM rust:1.100-bookworm AS base
RUN apt-get update && apt-get install -y --no-install-recommends \
    libfontconfig-dev libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
RUN rustup component add clippy rustfmt
WORKDIR /src
# The dependencies come before the code, so that a change to the code does not download them again.
COPY Cargo.toml Cargo.lock build.rs ./
RUN mkdir src && touch src/lib.rs && cargo fetch --locked
COPY . .

# Both stages touch lib.rs. Cargo compares times, so a file that was edited during an earlier build
# can look older than the result of that build, and would be left out.
FROM base AS test
RUN --mount=type=cache,target=/src/target,id=rust-runjs-test \
    touch src/lib.rs \
    && cargo fmt --check \
    && cargo clippy --locked --all-targets -- -D warnings \
    && cargo test --locked

FROM base AS build
RUN --mount=type=cache,target=/src/target,id=rust-runjs-linux \
    touch src/lib.rs && cargo build --locked --release && cp target/release/rust-runjs /rust-runjs

FROM scratch
COPY --from=build /rust-runjs /
