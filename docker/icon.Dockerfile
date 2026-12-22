# Makes icon.png and icon.ico from icon.svg. See README.md.
FROM debian:bookworm-slim AS build
RUN apt-get update && apt-get install -y --no-install-recommends imagemagick librsvg2-bin
COPY assets/icon.svg /
RUN mkdir /icons && cd /icons \
    && for size in 16 20 24 32 40 48 64 256; do \
        rsvg-convert --width $size --height $size /icon.svg --output /tmp/$size.png || exit 1; \
    done \
    && cp /tmp/256.png icon.png \
    && convert $(ls -v /tmp/*.png) icon.ico

FROM scratch
COPY --from=build /icons /
