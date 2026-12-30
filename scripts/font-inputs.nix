{ pkgs, fetchFonts }:
let
  inherit (pkgs) lib;
  stock =
    lib.findSingle (p: p.name == "typst-assets") (throw "Missing typst-assets in Cargo.lock")
      (throw "Ambiguous typst-assets version in Cargo.lock")
      (lib.importTOML ../Cargo.lock).package;
  pins = lib.splitString "\n" (builtins.readFile ../crates/fonts/assets/fonts.sha256);
  emoji =
    lib.findFirst (lib.hasSuffix "  fonts/NotoEmoji.ttf") (throw "Missing Noto Emoji checksum")
      pins;
  digest = builtins.substring 0 64 emoji;
in
pkgs.linkFarm "typst-editor-font-inputs" {
  geist = (fetchFonts {
    inherit pkgs;
    manifest = ../fontsource.toml;
  }).overrideAttrs {
    # Fontsource 0.2 initializes its TLS client even during offline sync.
    SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
  };
  "stock.crate" = pkgs.fetchurl {
    url = "https://static.crates.io/crates/typst-assets/typst-assets-${stock.version}.crate";
    sha256 = stock.checksum;
  };
  "NotoEmoji.ttf" = pkgs.fetchurl {
    name = "NotoEmoji.ttf";
    urls = [
      "https://api.fontsource.org/v1/registry/sources/${digest}"
      "https://raw.githubusercontent.com/google/fonts/8b0a1d0f5983c89bc2b93f1b5fb55f9e252744b5/ofl/notoemoji/NotoEmoji%5Bwght%5D.ttf"
    ];
    sha256 = digest;
  };
}
