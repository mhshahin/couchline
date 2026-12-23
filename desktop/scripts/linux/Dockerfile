# Toolchain for building the Linux AppImage: WebKitGTK for Tauri, clang 21
# for LiveKit's webrtc-sys, Node and Rust. Used by scripts/build-linux.sh.
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
RUN echo 'Acquire::Retries "5";' > /etc/apt/apt.conf.d/80retries \
 && apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends ca-certificates curl wget gnupg lsb-release \
      software-properties-common rsync file desktop-file-utils \
      libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xdg-utils \
      libglib2.0-dev libpulse-dev pkg-config build-essential \
 && wget -qO /tmp/llvm.sh https://apt.llvm.org/llvm.sh && bash /tmp/llvm.sh 21 \
 && apt-get install -y -qq --no-install-recommends libclang-21-dev \
 && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
 && apt-get install -y -qq --no-install-recommends nodejs \
 && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH=/root/.cargo/bin:$PATH \
    CC=clang-21 CXX=clang++-21 LIBCLANG_PATH=/usr/lib/llvm-21/lib \
    APPIMAGE_EXTRACT_AND_RUN=1
