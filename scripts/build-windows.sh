#!/bin/sh
# Builds dist/windows/rust-runjs.exe with Docker.
set -e
cd "$(dirname "$0")/.."
docker build --file docker/windows.Dockerfile --output dist/windows .
