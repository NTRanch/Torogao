#!/bin/bash
# Q1 (D-634) primo gates: wait for a load window, then run the
# full gate sequence on the exact synced tree. File-mediated:
# status + logs land in ~/.local/share/pax/hypno-q1-gates/.
set -u
OUT="$HOME/.local/share/pax/hypno-q1-gates"
TREE="$HOME/.local/share/pax/hypno-q1-20261103/torogao"
mkdir -p "$OUT"
echo "queued $(date -Is) load: $(cat /proc/loadavg)" > "$OUT/status.txt"
for i in $(seq 1 180); do
  L=$(awk '{print $1}' /proc/loadavg)
  if awk "BEGIN{exit !($L < 12)}"; then break; fi
  sleep 60
done
echo "starting $(date -Is) load: $(cat /proc/loadavg)" >> "$OUT/status.txt"
cd "$TREE" || { echo "tree missing" >> "$OUT/status.txt"; echo 1 > "$OUT/gates.done"; exit 1; }
bash -lc '
set -u
cd "$HOME/.local/share/pax/hypno-q1-20261103/torogao"
OUT="$HOME/.local/share/pax/hypno-q1-gates"
{
  echo "== toolchain =="
  rustc --version; cargo --version; cargo clippy --version
  echo "== tip =="
  git log --oneline -1
} > "$OUT/toolchain.txt" 2>&1
cargo test --workspace > "$OUT/test.log" 2>&1; echo "test rc=$? $(date -Is)" >> "$OUT/status.txt"
cargo clippy --workspace --all-targets -- -D warnings > "$OUT/clippy.log" 2>&1; echo "clippy rc=$? $(date -Is)" >> "$OUT/status.txt"
cargo fmt --all -- --check > "$OUT/fmt.log" 2>&1; echo "fmt rc=$? $(date -Is)" >> "$OUT/status.txt"
git diff --name-only 95908e92bf6f6bb862843e72107f0e8740089535..HEAD -- "*.rs" > "$OUT/touched.txt"
' >> "$OUT/status.txt" 2>&1
# Diver diagnostics on touched files (headless nvim, live config).
DIAG_LUA="$OUT/diag.lua"
cat > "$DIAG_LUA" <<'LUA'
local listfile = os.getenv("DIAG_LIST")
local files = {}
for line in io.lines(listfile) do files[#files + 1] = line end
local total_e, total_w = 0, 0
for _, rel in ipairs(files) do
  local path = os.getenv("DIAG_TREE") .. "/" .. rel
  vim.cmd("edit " .. vim.fn.fnameescape(path))
  local buf = vim.api.nvim_get_current_buf()
  -- Wait for an LSP client, then for diagnostics to settle.
  vim.wait(60000, function() return #vim.lsp.get_clients({ bufnr = buf }) > 0 end, 500)
  local last, stable = -1, 0
  for _ = 1, 30 do
    local n = #vim.diagnostic.get(buf)
    if n == last then stable = stable + 1 else stable = 0 end
    last = n
    if stable >= 3 then break end
    vim.wait(1000, function() return false end, 1000)
  end
  local e, w = 0, 0
  for _, d in ipairs(vim.diagnostic.get(buf)) do
    if d.severity == vim.diagnostic.severity.ERROR then e = e + 1 end
    if d.severity == vim.diagnostic.severity.WARN then w = w + 1 end
  end
  total_e, total_w = total_e + e, total_w + w
  print(string.format("FILE %s E=%d W=%d", rel, e, w))
  vim.cmd("bwipeout! " .. buf)
end
print(string.format("TOTAL E=%d W=%d FILES=%d", total_e, total_w, #files))
LUA
DIAG_LIST="$OUT/touched.txt" DIAG_TREE="$TREE" timeout 1800 nvim --headless -c "luafile $DIAG_LUA" -c "qa" > "$OUT/diver.log" 2>&1
echo "diver rc=$? $(date -Is)" >> "$OUT/status.txt"
echo "finished $(date -Is)" >> "$OUT/status.txt"
echo 0 > "$OUT/gates.done"
