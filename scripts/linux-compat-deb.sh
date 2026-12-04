#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "usage: $(basename "$0") --input <deb> --output <deb> [--drop-depends <package>]... [--add-depends <package>]..." >&2
}

die() {
  echo "linux-compat-deb: $*" >&2
  exit 1
}

input=""
output=""
drop_depends=()
add_depends=()

while [ "$#" -gt 0 ]; do
  case "$1" in
    --input)
      [ "$#" -ge 2 ] || { usage; exit 2; }
      input="$2"
      shift 2
      ;;
    --output)
      [ "$#" -ge 2 ] || { usage; exit 2; }
      output="$2"
      shift 2
      ;;
    --drop-depends)
      [ "$#" -ge 2 ] || { usage; exit 2; }
      drop_depends+=("$2")
      shift 2
      ;;
    --add-depends)
      [ "$#" -ge 2 ] || { usage; exit 2; }
      add_depends+=("$2")
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      usage
      exit 2
      ;;
  esac
done

[ -n "$input" ] && [ -n "$output" ] || { usage; exit 2; }
[ -f "$input" ] || die "no such input package: $input"
case "$input" in
  *.deb) ;;
  *) die "input is not a .deb: $input" ;;
esac
case "$output" in
  *.deb) ;;
  *) die "output must end with .deb: $output" ;;
esac
command -v dpkg-deb >/dev/null 2>&1 || die "required tool not found: dpkg-deb (install dpkg)"

input="$(cd "$(dirname "$input")" && pwd)/$(basename "$input")"
mkdir -p "$(dirname "$output")"
output="$(cd "$(dirname "$output")" && pwd)/$(basename "$output")"
[ "$input" != "$output" ] || die "output must differ from input"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

dpkg-deb --raw-extract "$input" "$work/root" >/dev/null || die "dpkg-deb failed to extract $input"
control="$work/root/DEBIAN/control"
[ -f "$control" ] || die "package has no DEBIAN/control: $input"

# control 里的 Depends 是产物对宿主的全部承诺。Tauri CLI 在 Linux 上无条件追加
# libwebkit2gtk-4.1-0（tauri-cli 2.12.4 crates/tauri-cli/src/interface/rust.rs:1422），
# 即便本应用的壳改用 Electron、ELF NEEDED 里根本没有 webkit；Debian 10 源里也只有 4.0。
# 这里按调用方给出的实际契约重写这一行，其余字段（含 md5sums 与维护脚本）原样保留。
depends="$(dpkg-deb --field "$input" Depends 2>/dev/null || true)"
packages=()
if [ -n "$depends" ]; then
  IFS=',' read -r -a raw_packages <<< "$depends"
  for package in "${raw_packages[@]}"; do
    package="${package#"${package%%[![:space:]]*}"}"
    package="${package%"${package##*[![:space:]]}"}"
    [ -n "$package" ] || continue
    packages+=("$package")
  done
fi

kept=()
for package in "${packages[@]}"; do
  dropped=0
  for candidate in "${drop_depends[@]}"; do
    if [ "$package" = "$candidate" ]; then
      dropped=1
      break
    fi
  done
  if [ "$dropped" -eq 0 ]; then
    kept+=("$package")
  fi
done
for package in "${add_depends[@]}"; do
  present=0
  for candidate in "${kept[@]}"; do
    if [ "$candidate" = "$package" ]; then
      present=1
      break
    fi
  done
  [ "$present" -eq 1 ] || kept+=("$package")
done

new_depends=""
if [ "${#kept[@]}" -gt 0 ]; then
  new_depends="$(printf '%s, ' "${kept[@]}")"
  new_depends="${new_depends%, }"
fi

DEPENDS="$new_depends" awk '
  BEGIN { written = 0 }
  /^Depends:/ {
    if (!written && ENVIRON["DEPENDS"] != "") {
      print "Depends: " ENVIRON["DEPENDS"]
      written = 1
    }
    next
  }
  { print }
  END {
    if (!written && ENVIRON["DEPENDS"] != "")
      print "Depends: " ENVIRON["DEPENDS"]
  }
' "$control" > "$work/control"
mv "$work/control" "$control"

if ! dpkg-deb --build --root-owner-group "$work/root" "$output" >/dev/null 2>"$work/build.err"; then
  if grep -q -- '--root-owner-group' "$work/build.err"; then
    dpkg-deb --build "$work/root" "$output" >/dev/null
  else
    cat "$work/build.err" >&2
    die "dpkg-deb failed to build $output"
  fi
fi
[ -s "$output" ] || die "dpkg-deb produced an empty package: $output"

echo "linux-compat-deb: Depends: ${depends:-<none>} -> ${new_depends:-<none>}"
echo "linux-compat-deb: wrote $output ($(wc -c < "$output") bytes)"
