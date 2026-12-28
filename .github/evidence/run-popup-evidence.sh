#!/usr/bin/env bash
set -euo pipefail
# Run in a source checkout which already has both exact commits.
# Usage: ./run-popup-evidence.sh BEFORE_EVENT_SHA AFTER_POPUP_SHA OUTPUT_DIR
# Uses a temporary detached worktree, shared target path and the same runner.
before=${1:?baseline (events-only) SHA}
after=${2:?candidate (events+popup) SHA}
out=$(realpath -m "${3:?output directory}")
here=$(cd "$(dirname "$0")" && pwd)
repo=$(git rev-parse --show-toplevel)
sha_before=$(git rev-parse "$before^{commit}")
sha_after=$(git rev-parse "$after^{commit}")
test "$(git rev-parse "$sha_after^")" = "$sha_before"
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'git -C "$repo" worktree remove --force "$tmp/tree" 2>/dev/null || true; rm -rf "$tmp"' EXIT
git -C "$repo" worktree add --detach "$tmp/tree" "$sha_before"
cd "$tmp/tree"
RUNTIME=gpui-rs/crates/zn-wasm-runtime/src
SHOW=gpui-rs/crates/zn-ui-tests/tests/headless_visual_showcase.rs
# Both sides use exactly the same guest and harness. Copy only the test-only
# fixture from the candidate and expose its module in the older lib.rs.
git show "$sha_after:$RUNTIME/mock_reader_popup.rs" > "$RUNTIME/mock_reader_popup.rs"
if ! grep -q '^pub mod mock_reader_popup;' "$RUNTIME/lib.rs"; then
  printf '\n#[cfg(all(feature = "test-support", not(target_arch = "wasm32")))]\npub mod mock_reader_popup;\n' >> "$RUNTIME/lib.rs"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/../target}"
export CARGO_INCREMENTAL=0
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=clang
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=mold"
export ZN_SHOT_DIR="$out"
cat "$here/headless-popup-evidence.rs" >> "$SHOW"
{ printf 'baseline %s\nafter %s\n' "$sha_before" "$sha_after"; uname -a; rustc -V; cargo -V; grep -m1 'model name' /proc/cpuinfo; } | tee "$out/environment.txt"
# Fetch pinned test resources from the repository's standard vendor script, then
# the actual test uses a disposable demo fixture and never touches a real library.
bash scripts/zinc-vendor.sh fetch
run_case() {
    local label="$1"
    export ZN_POPUP_EVIDENCE_LABEL="$label"
    cargo test --locked --profile dist --manifest-path gpui-rs/Cargo.toml -p zn-ui-tests --test ui \
      headless_visual_showcase::capture_pdf_selection_popup_plugin_actions -- --ignored --exact --nocapture --test-threads=1 \
      2>&1 | tee "$out/$label.log"
}
run_case before
git restore -- "$RUNTIME/lib.rs" "$SHOW"
rm "$RUNTIME/mock_reader_popup.rs"
git switch --detach "$sha_after"
cat "$here/headless-popup-evidence.rs" >> "$SHOW"
run_case after
# The headless evidence already compiled the ui test binary. Run these exact
# integration regressions serially while it is warm; no redundant full suite.
for test in reader_tools_ui::plugin_selection_events_follow_completed_native_pdf_gestures reader_tools_ui::pdf_selection_popup_mounts_and_dispatches_plugin_action; do
    cargo test --locked --profile dist --manifest-path gpui-rs/Cargo.toml -p zn-ui-tests --test ui "$test" -- --exact --nocapture --test-threads=1 2>&1 | tee -a "$out/combined-regressions.log"
done
for label in before after; do
    for theme in light dark; do
        test -s "$out/$label-$theme-selection.png"
        test "$(find "$out/$label-$theme-frames" -name 'frame-*.png' | wc -l)" -eq 9
        ffmpeg -loglevel error -y -framerate 6 -i "$out/$label-$theme-frames/frame-%02d.png" \
          -vf "fps=6,scale=1000:-1:flags=lanczos" "$out/$label-$theme-selection.gif"
    done
done
python3 - "$out" <<'PY'
import ast, pathlib, re, statistics, sys
out=pathlib.Path(sys.argv[1])
lines=['case,theme,median_ms,min_ms,max_ms,raw_ms']
for label in ('before','after'):
    log=(out/f'{label}.log').read_text()
    for theme in ('light','dark'):
        p=rf'{label}/{theme} gesture dispatch\+draw milliseconds \(5 after warmup\): (\[.*?\])'
        m=re.search(p,log)
        assert m, (label,theme)
        x=ast.literal_eval(m.group(1)); assert len(x)==5
        lines.append(f'{label},{theme},{statistics.median(x):.4f},{min(x):.4f},{max(x):.4f},"{x}"')
(out/'timing-summary.csv').write_text('\n'.join(lines)+'\n')
PY
