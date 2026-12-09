FROM mcr.microsoft.com/devcontainers/base:2-bookworm

# Tauri v2 build dependencies, also needed to load the NAPI test addon,
# and the X11/Wayland/Vulkan libraries GPUI links (same as CI's test-rust job).
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    file \
    libayatana-appindicator3-dev \
    libegl-dev \
    libfontconfig-dev \
    libfreetype-dev \
    libgbm-dev \
    librsvg2-dev \
    libssl-dev \
    libvulkan-dev \
    libwayland-dev \
    libwebkit2gtk-4.1-dev \
    libx11-xcb-dev \
    libxkbcommon-dev \
    libxkbcommon-x11-dev \
    libxdo-dev \
    patchelf \
    pkg-config \
    unzip \
    && rm -rf /var/lib/apt/lists/*

# Deno for the Supabase Edge Function checks and tests; same version as CI.
ARG DENO_VERSION=v2.5.6
RUN curl -fsSL https://deno.land/install.sh \
    | DENO_INSTALL=/usr/local sh -s -- --yes --no-modify-path "$DENO_VERSION"
