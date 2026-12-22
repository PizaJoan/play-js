#!/bin/sh
# Builds dist/linux/rust-runjs with Docker.
set -e
cd "$(dirname "$0")/.."
docker build --file docker/linux.Dockerfile --output dist/linux .
