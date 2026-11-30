docker run --rm --name velnor-regen-3309-tmp -v /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/fix-r2-34247/gen-in:/src:ro -v /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/fix-r2-34247/dl/velnor-gen:/usr/local/bin/velnor-gen-pinned:ro -v /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/fix-r2-34247/gen-out:/out rust:1.99.1 bash -c '
set -u
git clone -q https://github.com/tailrocks/velnor-new /work && cd /work && git fetch -q origin main && git checkout -q -f 2bb440ffd999dd1c85de4800c5cb174af769439f && cp -r /src/. /work/ && git status --short | head -3
export PATH=/usr/local/cargo/bin:$PATH
rustup toolchain install 1.100.0 --profile minimal >/dev/null 2>&1
velnor-gen-pinned --root . generate 2>&1 | tail -3; echo gen=$?
cp .velnor/rust-metadata.json /out/'
echo regen=$?
