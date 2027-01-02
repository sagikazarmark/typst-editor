{ config, pkgs, lib, inputs, ... }:

{
  cachix.pull = [ "sagikazarmark-ci" ];

  env = {
    PLAYWRIGHT_BASE_URL = "http://127.0.0.1:${toString config.processes."web:serve".ports.http.value}";
    # Required by arborium (the syntax highlighter behind dioxus-code) when it
    # compiles its tree-sitter grammars for wasm32.
    CC_wasm32_unknown_unknown = "${pkgs.llvmPackages.clang-unwrapped}/bin/clang";
    CF_SEND_TELEMETRY = "false";
    WRANGLER_SEND_METRICS = "false";
    # Stage the same inputs as the standalone CLI path, using fixed-output
    # downloads. The editor still verifies the final files against fonts.sha256.
    TYPST_EDITOR_FONT_INPUTS = import ./scripts/font-inputs.nix {
      inherit pkgs;
      inherit (inputs.fontsource.lib) fetchFonts;
    };
  };

  packages = with pkgs; [
    inputs.fontsource.packages.${stdenv.hostPlatform.system}.default
    just
    actionlint
    cargo-audit
    cargo-deny
    cargo-release
    jq
    python3
    lld
    curl
    gnutar
    unzip
    poppler-utils
  ]
  # The desktop builds render in WebKitGTK on Linux.
  ++ lib.optionals stdenv.isLinux [
    pkg-config
    webkitgtk_4_1
    gtk3
    libsoup_3
    glib
    xdotool
  ];

  browsers = {
    lightpanda = {
      enable = true;
      serve.enable = true;
      serve.protocols = [ "cdp" ];
    };

    playwright = {
      enable = true;
      packageLock = ./e2e/package-lock.json;
      browsers = [ "chromium-headless-shell" "firefox" "webkit" ];
    };
  };

  processes."web:serve" = {
    ports.http.allocate = 8080;
    exec = "just serve --port ${toString config.processes."web:serve".ports.http.value}";
  };

  processes."web:worker" = {
    ports.http.allocate = 8787;
    exec = "just worker --port ${toString config.processes."web:worker".ports.http.value}";
    start.enable = false;
  };

  enterShell = ''
    # CI runs setup explicitly in jobs that build the editor.
    if [ -z "''${CI:-}" ]; then
      bash "$DEVENV_ROOT/scripts/refresh-fonts.sh" --ensure >&2 || return 1
    fi
  '' + lib.optionalString pkgs.stdenv.isLinux ''
    # GTK and WebKitGTK read settings schemas and TLS modules at run time.
    export PLAYWRIGHT_MESA=${pkgs.mesa}
    export XDG_DATA_DIRS="${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
    export GIO_MODULE_DIR="${pkgs.glib-networking}/lib/gio/modules/"
  '';

  # `dx`, wasm-bindgen and wasm-opt at the versions Cargo.lock pins.
  dioxus = {
    enable = true;
    cargoLock = ./Cargo.lock;
  };

  languages = {
    rust = {
      enable = true;
      channel = "stable";
      version = "1.100.1";
      targets = [ "wasm32-unknown-unknown" ];
    };
    javascript = {
      enable = true;
      package = pkgs.nodejs_24;
      npm.enable = true;
    };
  };

  outputs.web = import ./web.nix { inherit config pkgs; };
}
