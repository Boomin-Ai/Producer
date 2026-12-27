#!/bin/bash
# Stage into an app bundle before signing. No dependency on the source checkout at runtime.
set -euo pipefail
app=${1:?Choose a staged app}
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
for f in scripts/authoring/*.py; do
  [[ "$f" == */test_* ]] || cp "$f" "$dest/authoring/"
done
mkdir -p "$dest/authoring/native-stage"
cp site/favicon.png "$dest/authoring/native-stage/demo-avatar.png"
cp scripts/authoring/native-stage/{build.mjs,graph.mjs,five.mjs,verify.mjs,die.m,plates.m,posters.m,*.wgsl} "$dest/authoring/native-stage/"
cp scripts/authoring/native-stage/{landscape,vegetation,valley,course,lights,backing,sprint,headlines,walkthrough,music-run}.mjs "$dest/authoring/native-stage/"
# Author, validate, and open local world packages with the bundled host.
# The optional standalone measurement player remains a Dev tool.
cp scripts/authoring/native-stage/{construction,world,world-motion,world-district,world-physics,world-library,world-gallery,world-open,world-desktop}.mjs "$dest/authoring/native-stage/"
cp scripts/authoring/native-stage/{WORLDS,CONSTRUCTION,SURFACES,PHYSICS,STREAMING}.md "$dest/authoring/native-stage/"
cp scripts/authoring/native-stage/{arena,arena-art,arena-art-kit,arena-art-players,arena-art-roof}.mjs "$dest/authoring/native-stage/"
cp scripts/authoring/native-stage/{ride-rider.mjs,ride-course.mjs,ride-course.inc} "$dest/authoring/native-stage/"
mkdir -p "$dest/authoring/native-stage/worlds"
cp scripts/authoring/native-stage/worlds/*.world.json.gz "$dest/authoring/native-stage/worlds/"
mkdir -p "$dest/authoring/edition"
cp scripts/authoring/edition/{build,flat,interior,loft,cook,museum,motion,props,response}.mjs \
   scripts/authoring/edition/*.wgsl "$dest/authoring/edition/"
mkdir -p "$dest/authoring/stage"
cp scripts/authoring/stage/*.{py,json,html} "$dest/authoring/stage/"
cp scripts/authoring/flag.rig.json "$dest/authoring/"
cp scripts/authoring/profiles/*.json "$dest/authoring/profiles/"
if [ -d scripts/authoring/library ];then cp -R scripts/authoring/library "$dest/authoring/";fi
cp docs/{MOTION-*,INSTRUMENTS,VOICE-TO-MUSIC,LIVE-EDIT,PRODUCER-AUTHORING,PRODUCER-STORY,WEB-CONVERSION}.md "$dest/docs/"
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
"$dest/producer" world contract >/dev/null
"$dest/producer" world example new-york-elevated >/dev/null
