{ config, pkgs }:

config.dioxus.import ./. {
  pname = "typst-editor";
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./crates
      ./examples
      ./scripts/refresh-fonts.sh
      ./_headers
    ];
  };
  cargoLock = { lockFile = ./Cargo.lock; allowBuiltinFetchGit = true; };
  inherit (config.env) TYPST_EDITOR_FONT_INPUTS CC_wasm32_unknown_unknown;
  dxFlags = [ "--locked" "--package" "typst-editor" "--debug-symbols" "false" ];
  preBuild = ''
    bash scripts/refresh-fonts.sh --ensure
  '';
  postInstall = ''
    cp _headers "$out/public/"
  '';
}
