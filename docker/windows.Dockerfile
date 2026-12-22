# Builds the Windows program on Linux. See README.md.
FROM rust:1.100-bookworm AS base
RUN apt-get update && apt-get install -y --no-install-recommends \
    gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64
RUN rustup target add x86_64-pc-windows-gnu
WORKDIR /src
# The dependencies come before the code, so that a change to the code does not download them again.
COPY Cargo.toml Cargo.lock build.rs ./
RUN mkdir src && touch src/lib.rs && cargo fetch --locked --target x86_64-pc-windows-gnu

# The interface needs its shaders compiled for Direct3D. Microsoft's compiler only runs on Windows,
# so this uses the one of the Wine project. The versions of it in Debian are too old.
FROM archlinux:base-20261220.0.641360 AS shaders
RUN echo 'Server=https://archive.archlinux.org/repos/2026/12/20/$repo/os/$arch' \
        > /etc/pacman.d/mirrorlist \
    && pacman -Sy --noconfirm vkd3d
COPY --from=base /usr/local/cargo/registry/src/*/gpui_renderer_d3d11-*/src/shaders.hlsl /
RUN mkdir /shaders \
    && for module in quad opaque_quad shadow path_tile underline \
        monochrome_sprite subpixel_sprite polychrome_sprite; do \
        for stage in vertex:vs fragment:ps; do \
            kind=${stage#*:} \
            && vkd3d-compiler -x hlsl -b dxbc-tpf -p ${kind}_4_1 -e ${module}_${stage%:*} \
                -o /shaders/${module}_$kind.cso /shaders.hlsl || exit 1; \
        done; \
    done

FROM base AS build
COPY --from=shaders /shaders /shaders
ENV GPUI_SHADERS_DIR=/shaders
COPY . .
# Cargo compares times, so a file that was edited during an earlier build can look older than the
# result of that build, and would be left out. Touching lib.rs prevents that.
RUN --mount=type=cache,target=/src/target,id=rust-runjs-windows \
    touch src/lib.rs \
    && cargo build --locked --release --target x86_64-pc-windows-gnu \
    && cp target/x86_64-pc-windows-gnu/release/rust-runjs.exe /rust-runjs.exe

FROM scratch
COPY --from=build /rust-runjs.exe /
