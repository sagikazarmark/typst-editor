#!/usr/bin/env bash
# Offline. Without a .crate, measure only Cargo's listed physical files.
set -euo pipefail
export LC_ALL=C
limit=9000000
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
crate=crates/dioxus

if [[ -n ${1:-} ]]; then
    archive=$1
    label='actual archive'
else
    archive=$tmp/proxy.tar.gz
    label='source proxy (excludes generated Cargo files)'
    cargo package --locked --offline --allow-dirty --list -p typst-editor-dioxus |
        grep -vxE '(\.cargo_vcs_info\.json|Cargo\.lock|Cargo\.toml\.orig)' > "$tmp/files"
    tar -C "$crate" --mtime=@0 --owner=0 --group=0 --numeric-owner \
        --transform='s,^,typst-editor-dioxus-proxy/,' -cf - --verbatim-files-from -T "$tmp/files" |
        gzip -n -9 > "$archive"
fi

size=$(wc -c < "$archive")
echo "typst-editor-dioxus $label: $size bytes (limit $limit)"
if ((size > limit)); then
    echo "Compressed package exceeds font budget" >&2
    exit 1
fi

# Compare with the checkout's pins, never ones supplied by the archive.
tar -tzf "$archive" > "$tmp/members"
prefix=$(head -1 "$tmp/members" | cut -d/ -f1)
[[ $prefix == typst-editor-dioxus-* ]]
pins=$crate/assets/fonts.sha256
(cd "$crate/assets" && sha256sum --strict -c fonts.sha256)
{
    echo "$prefix/assets/fonts.sha256"
    awk -v p="$prefix/assets/" '{print p $2}' "$pins"
} | sort > "$tmp/expected"
grep -E '/assets/(fonts\.sha256|(ui-)?fonts/)' "$tmp/members" | sort > "$tmp/actual"
diff -u "$tmp/expected" "$tmp/actual"
while read -r member; do
    tar -xOzf "$archive" "$member" | cmp "$crate/${member#*/}" -
done < "$tmp/expected"
