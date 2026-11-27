#!/usr/bin/env bash
#
# Build a self-contained Linux AppImage from an already-built release binary.
#
# Usage:
#   packaging/build-appimage.sh [path-to-binary] [output.AppImage]
#
# Set APPIMAGETOOL to the appimagetool binary/AppImage if it is not in PATH.
# On CI runs from the repository root; the script also works from elsewhere as
# long as APPIMAGETOOL is set.

set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd "$script_dir/.." && pwd)"

binary="${1:-target/release/monitor-source}"
output="${2:-monitor-source-linux-x64.AppImage}"
appimagetool="${APPIMAGETOOL:-appimagetool}"

if [[ "$binary" != /* ]]; then
	binary="$repo_dir/$binary"
fi
if [[ "$output" != /* ]]; then
	output="$repo_dir/$output"
fi

if [[ ! -x "$binary" ]]; then
	echo "error: release binary not found or not executable: $binary" >&2
	exit 1
fi

if [[ ! -x "$appimagetool" ]] && ! command -v "$appimagetool" >/dev/null 2>&1; then
	echo "error: appimagetool not found." >&2
	echo "Download it from https://github.com/AppImage/appimagetool/releases" >&2
	echo "and set APPIMAGETOOL=/path/to/appimagetool." >&2
	exit 1
fi

if [[ "$appimagetool" == */* ]]; then
	appimagetool="$(cd "$(dirname "$appimagetool")" && pwd)/$(basename "$appimagetool")"
fi

workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT

appdir="$workdir/MonitorSource.AppDir"
mkdir -p \
	"$appdir/usr/bin" \
	"$appdir/usr/share/applications" \
	"$appdir/usr/share/icons/hicolor/scalable/apps" \
	"$appdir/usr/share/metainfo" \
	"$appdir/usr/share/doc/monitor-source"

install -Dm755 "$binary" "$appdir/usr/bin/monitor-source"
install -Dm644 "$script_dir/io.github.e544a064.MonitorSource.desktop" \
	"$appdir/io.github.e544a064.MonitorSource.desktop"
install -Dm644 "$repo_dir/assets/monitor-source.png" "$appdir/monitor-source.png"
install -Dm644 "$repo_dir/assets/monitor-source.svg" "$appdir/monitor-source.svg"
install -Dm644 "$script_dir/io.github.e544a064.MonitorSource.desktop" \
	"$appdir/usr/share/applications/io.github.e544a064.MonitorSource.desktop"
install -Dm644 "$repo_dir/assets/monitor-source.png" \
	"$appdir/usr/share/icons/hicolor/256x256/apps/monitor-source.png"
install -Dm644 "$repo_dir/assets/monitor-source.svg" \
	"$appdir/usr/share/icons/hicolor/scalable/apps/monitor-source.svg"
install -Dm644 "$script_dir/io.github.e544a064.MonitorSource.appdata.xml" \
	"$appdir/usr/share/metainfo/io.github.e544a064.MonitorSource.appdata.xml"
ln -s monitor-source.png "$appdir/.DirIcon"
install -Dm644 "$repo_dir/README.md" "$appdir/usr/share/doc/monitor-source/README.md"
install -Dm644 "$repo_dir/LICENSE" "$appdir/usr/share/doc/monitor-source/LICENSE"

cat >"$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/monitor-source" "$@"
EOF
chmod 0755 "$appdir/AppRun"

export ARCH="${ARCH:-x86_64}"

if [[ "$appimagetool" == *.AppImage ]]; then
	# AppImage tooling is itself an AppImage. Extract it instead of relying on
	# FUSE, which is often unavailable on CI runners and inside containers.
	extract_dir="$workdir/appimagetool"
	mkdir -p "$extract_dir"
	(
		cd "$extract_dir"
		"$appimagetool" --appimage-extract >/dev/null
	)
	PATH="$extract_dir/squashfs-root/usr/bin:$PATH" \
		"$extract_dir/squashfs-root/AppRun" "$appdir" "$output"
else
	"$appimagetool" "$appdir" "$output"
fi

echo "created: $output"
