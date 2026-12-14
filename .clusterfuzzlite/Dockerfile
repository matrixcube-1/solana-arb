FROM gcr.io/oss-fuzz-base/base-builder-rust
RUN apt-get update && apt-get install -y cmake pkg-config build-essential libclang-dev
# The base image pins an older nightly that lacks APIs used by the workspace (e.g. atomic `try_update`).
RUN rustup toolchain install nightly --profile minimal --component rust-src
ENV RUSTUP_TOOLCHAIN=nightly
COPY . $SRC/solana-arb
WORKDIR $SRC/solana-arb
COPY .clusterfuzzlite/build.sh $SRC/
