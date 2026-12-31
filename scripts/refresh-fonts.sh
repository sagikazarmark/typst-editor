#!/usr/bin/env bash
# --ensure installs only the font binaries. No arguments also regenerates notices and source.
set -euo pipefail
export LC_ALL=C
root="$(cd "$(dirname "$0")/.." && pwd)"
assets="$root/crates/fonts/assets"
if [[ ${1:-} == --ensure ]]; then
    if (cd "$assets" && sha256sum --strict --status -c fonts.sha256) 2>/dev/null; then
        exit 0
    fi
elif (( $# )); then
    echo "Usage: $0 [--ensure]" >&2
    exit 2
fi
if [[ ${OFFLINE:-0} == 1 ]]; then
    echo 'Missing or invalid editor assets; run just fetch-fonts with network access.' >&2
    exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
mkdir fonts ui-fonts

fetch() {
    curl --fail --silent --show-error --location --retry 2 "$1" -o "$2"
    sha256sum -c <<< "$3  $2"
}

stock=typst-assets-0.15.1
noto=https://raw.githubusercontent.com/google/fonts/8b0a1d0f5983c89bc2b93f1b5fb55f9e252744b5/ofl/notoemoji
inputs=${TYPST_EDITOR_FONT_INPUTS:-}
if [[ -z $inputs ]]; then
    inputs=$tmp
    if ! command -v fontsource >/dev/null; then
        echo 'Use devenv shell or install the CLI: cargo install --locked fontsource-cli --version 0.2.0' >&2
        exit 1
    fi
    fontsource sync --locked --manifest "$root/fontsource.toml" --output "$inputs/geist"
    fetch "https://static.crates.io/crates/typst-assets/$stock.crate" stock.crate \
        bcee505dac6702dd1c5e65aa2e94a6179d19ee09e2e5637d7313db91765dc4e0

    # The CLI's variable fonts are WOFF2 subsets. Typst needs the original TTF.
    digest=$(awk '$2 == "fonts/NotoEmoji.ttf" {print $1}' "$assets/fonts.sha256")
    curl -fsSL --retry 2 "https://api.fontsource.org/v1/registry/sources/$digest" -o NotoEmoji.ttf ||
        curl -fsSL --retry 2 "$noto/NotoEmoji%5Bwght%5D.ttf" -o NotoEmoji.ttf
fi

tar -xzf "$inputs/stock.crate" "$stock/NOTICE" "$stock/files/fonts"
cp "$stock"/files/fonts/*.{otf,ttf} fonts/
cp "$inputs/NotoEmoji.ttf" fonts/
for subset in latin latin-ext; do
    cp "$inputs/geist/geist-$subset-wght-normal.woff2" "ui-fonts/geist-$subset.woff2"
done

if [[ ${1:-} == --ensure ]]; then
    # These are reviewed source files in Git. Never regenerate them during setup.
    cp "$assets"/fonts/{Font-Licenses.txt,NotoEmoji-OFL.txt,NewCM10-Regular.sfd.xz} fonts/
    sha256sum --strict -c "$assets/fonts.sha256" >&2
    mkdir -p "$assets/fonts" "$assets/ui-fonts"
    while read -r _ path; do
        case "$path" in
            *.otf|*.ttf|*.woff2) install -m 644 "$path" "$assets/$path" ;;
        esac
    done < "$assets/fonts.sha256"
    exit 0
fi

curl -fsSL "$noto/OFL.txt" -o fonts/NotoEmoji-OFL.txt
geist_license=$(fontsource metadata --locked --manifest "$root/fontsource.toml" |
    jq -er '.families[] | select(.id == "geist") | .packages[].license.path')
fetch https://www.latex-project.org/lppl/lppl-1-3c.txt lppl.txt \
    c1ae6e179a6d28bbd5c483fbacc744acc75e922d598281dc3390aab26126e163

# CTAN is rolling. Fail closed if it no longer serves the reviewed 8.1.1 release.
fetch https://mirrors.ctan.org/fonts/newcomputermodern/sfd.txz sfd.txz \
    73f140c8fa850b1dc460518227332c71bb69ed0a60ede072860d60d85be49b68
tar -xOJf sfd.txz sfd/NewCM10-Regular.sfd | xz -T1 -6 > fonts/NewCM10-Regular.sfd.xz

{
    cat <<'END'
Editor fonts — distributed separately from the Rust code

These are unmodified files. Below, files/fonts refers to the stock files
from typst-assets 0.15.1. The web Noto Emoji 3.002 fallback has its own
NotoEmoji-OFL.txt. Geist 1.800 is supplied as Fontsource's Latin and
Latin Extended variable WOFF2 files.

New Computer Modern 8.1.1, Antonis Tsolomitis, 2019-2026
Complete upstream package: https://mirrors.ctan.org/fonts/newcomputermodern.zip
Selection of compiled GUST faces (no changes): NewCM10 Bold, Italic and
BoldItalic and NewCMMath Book, Regular and Bold. To install, copy the OTFs
under their original names into your font directory. No upstream support
for this selection is implied.

NewCM10-Regular.otf: GPL version 3 or later with Font and Distribution
Exceptions (section 7 below). The Distribution Exception requires the font
as-is and a GPLv3-compatible program. Keep these terms and source available
when redistributing, including for embedded copies.

Corresponding Source: NewCM10-Regular.sfd.xz alongside these assets
(link titled "NewCM10-Regular source (FontForge, XZ)" in the editor;
bundlers may insert a hash). Run xz -dc FILE > NewCM10-Regular.sfd
and run the following upstream script with NewCM10-Regular.sfd as $1:

#!/usr/bin/fontforge
Open($1)
Generate($1:r + ".otf")

Geist:
END
    sed 's/[[:blank:]]*$//' "$geist_license"
    # Libertinus, GUST, DejaVu (Bitstream + Arev), NewCM GPL including FE/DE.
    sed -n '3,237p;897,$p' "$stock/NOTICE"
    cat lppl.txt
    echo ================================================================================
} > fonts/Font-Licenses.txt

# Only install the reviewed set, after checking every output including notices.
sha256sum --strict -c "$assets/fonts.sha256"
mkdir -p "$assets/fonts" "$assets/ui-fonts"
while read -r _ path; do
    install -m 644 "$path" "$assets/$path"
done < "$assets/fonts.sha256"
