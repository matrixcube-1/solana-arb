FROM gcr.io/oss-fuzz-base/base-builder-rust
RUN apt-get update && apt-get install -y cmake pkg-config build-essential libclang-dev
COPY . $SRC/solana-arb
WORKDIR $SRC/solana-arb
COPY .clusterfuzzlite/build.sh $SRC/
