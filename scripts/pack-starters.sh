#!/usr/bin/env bash
# Build the browser fixtures from the checked-out corpus, using the editor's packer.
set -euo pipefail
export LC_ALL=C
manifest=corpus/starters.json
packages=corpus/data/packages
out=target/starters
mkdir -p "$out"
packer=$(cargo build --locked -p typst-editor-engine --example pack-starter --message-format=json-render-diagnostics |
    jq -r 'select(.target.name == "pack-starter" and .executable != null) | .executable')

jq -ec '.templates[]' "$manifest" | while read -r item; do
    name=$(jq -er .name <<< "$item")
    version=$(jq -er .version <<< "$item")
    path=$(jq -er '.path // "template"' <<< "$item")
    entrypoint=$(jq -er '.entrypoint // "main.typ"' <<< "$item")
    root="$packages/$name/$version"
    args=()
    while read -r spec; do
        args+=(--package "@preview/$spec" "$packages/${spec/:/\/}")
    done < <(jq -r '.dependencies // [] | sort | .[]' <<< "$item")
    while read -r family; do
        args+=(corpus/data/fonts/"$family"/*.ttf)
    done < <(jq -r '.fonts[]?' <<< "$item")
    echo "Packing $name:$version"
    "$packer" "@preview/$name:$version" "$root" "$path" "$entrypoint" "$out/$name.typk" "${args[@]}"
    cp "$root/$path/$entrypoint" "$out/$name.typ"
done
