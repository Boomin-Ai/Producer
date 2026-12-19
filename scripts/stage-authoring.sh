#!/bin/bash
# Stage into a Dev bundle before signing. No dependency on the source checkout at runtime.
set -euo pipefail
app=${1:?Choose a staged Dev app}
root=$(cd "$(dirname "$0")/.." && pwd)
dest="$app/Contents/Resources/ProducerMotion/author"
test -x "$app/Contents/Resources/ProducerMotion/node"
test ! -e "$dest"
mkdir -p "$dest"/{authoring/profiles,producer-motion/v2,docs}
cd "$root"
cp scripts/producer{,-story}.mjs "$dest/"
for f in scripts/authoring/*.mjs scripts/producer-motion/v2/*.mjs; do
  [[ "$f" == *.test.mjs ]] || cp "$f" "$dest/${f#scripts/}"
done
cp scripts/authoring/profiles/*.json "$dest/authoring/profiles/"
if [ -d scripts/authoring/library ];then cp -R scripts/authoring/library "$dest/authoring/";fi
cp docs/{MOTION-*,LIVE-EDIT,PRODUCER-AUTHORING,PRODUCER-STORY,WEB-CONVERSION}.md "$dest/docs/"
cp scripts/producer-motion/v2/README.md "$dest/docs/WEB-PACKAGE.md"
cat > "$dest/producer" <<'WRAPPER'
#!/bin/bash
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mac=$(cd "$here/../../../MacOS" && pwd)
export PRODUCER_DEV_BINARY="$mac/producer" LIVE_TEST_FFMPEG="$mac/ffmpeg" PRODUCER_MOTION_HOST="$here/.."
exec "$here/../node" --jitless "$here/producer.mjs" "$@"
WRAPPER
chmod +x "$dest/producer"
"$dest/producer" contract >/dev/null
