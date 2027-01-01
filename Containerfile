# Development image: toolchain, lint/audit tools, a software Vulkan driver and a
# headless Wayland/X11 stack so every check and GUI smoke test runs in podman.
# The Rust version tracks the one in the pinned nixpkgs used by flake.nix.
FROM docker.io/library/rust:1.99-slim-trixie

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates git pkg-config procps \
      mesa-vulkan-drivers libvulkan1 vulkan-tools \
      libwayland-client0 libwayland-cursor0 libwayland-egl1 libxkbcommon0 libxkbcommon-x11-0 \
      libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2 \
      sway grim wtype wl-clipboard xvfb xauth xdotool imagemagick \
      fonts-dejavu-core fonts-noto-cjk \
      vim-tiny tmux htop less ncurses-bin ncurses-term \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy
RUN cargo install --locked cargo-audit cargo-machete cargo-mutants \
    && rm -rf /usr/local/cargo/registry

ENV CARGO_TARGET_DIR=/target
WORKDIR /work
