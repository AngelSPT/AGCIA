set -e
rm -rf /tmp/dev32w; mkdir -p /tmp/dev32w/src /tmp/dev32w/docs; cd /tmp/dev32w
git init -q -b main .; git config user.email d@d; git config user.name d
cp "$1/PROJECT-STATE.md" .
printf 'fn main() {}\n' > src/main.rs; printf 'pub fn a() {}\n' > src/lib.rs; printf '# doc\n' > docs/a.md; printf '[package]\n' > Cargo.toml
git add -A; git commit -q -m init
printf 'fn main() { 1; }\n' >> src/main.rs; printf 'x\n' > src/nuevo.rs; git add src/nuevo.rs; mkdir -p scratch; echo t > scratch/t.txt; echo n >> docs/a.md; echo u > sin-seguir.txt
git status --short
