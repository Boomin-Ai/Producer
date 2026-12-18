# Live timeline editing in macOS Dev

This local mailbox is available only in debug builds. Use an isolated working
copy that you trust. Any process running as your user with access to the room
can submit edits while enabled. Start a single instance from a terminal.

```sh
ROOM="/absolute/path/to/Private room"
PRODUCER_NATIVE_ROOM_HOME="$ROOM" PRODUCER_AGENT_ROOM="$ROOM" \
PRODUCER_NO_AUTO_CAPTURE=1 PRODUCER_NO_AUTO_MICROPHONE=1 \
PRODUCER_DEV_OPEN_LOCAL_ROOM=1 "$APP/Contents/MacOS/producer"
```

Set APP to the Dev app bundle. Keep the studio visible and paused on
Timeline preview. From the checkout in another terminal with ROOM set,
inspect the active timeline, then send an operation array.

```sh
node scripts/authoring/live.mjs inspect "$ROOM" > state.json
echo '[{"op":"rename","name":"Director cut"}]' > ops.json
node scripts/authoring/live.mjs apply "$ROOM" state.json ops.json
```

An inspection returns the editable document as edit and an opaque expected
token bound to the session, project, timeline, revision and contents. A
successful apply returns applied true and the new revision. Inspect again
before the next transaction. Never refresh a stale token without checking
the intervening changes. One Undo reverts the entire batch. Autosave runs
asynchronously as for manual edits.

To change the words on a title while retaining its position and style,
inspect again and replace hook with the title ID from edit.titles.

```sh
node scripts/authoring/live.mjs inspect "$ROOM" > state.json
node -e 'const t=require("./state.json").edit.titles.find(t=>t.id==="hook");if(!t)throw Error("Unknown title");console.log(JSON.stringify([{op:"title",value:{...t,text:"Run it back."}}]))' > ops.json
node scripts/authoring/live.mjs apply "$ROOM" state.json ops.json
```

Use the [editorial operations](../crates/production-runtime/contract/src/editorial.rs)
tagged with op. Times are integer frames. Insert requires a registered asset.
The live endpoint cannot import paths, switch tabs, or start a broadcast.
Use detached authoring for generating a new project. Concurrent clients
should serialize requests. An interrupted client may leave a lock. If the
outcome is unknown, reopen the room and inspect before retrying. Reopening
starts a new session and clears session Undo. Omit PRODUCER_AGENT_ROOM at
launch to disable. The CLI never writes Editorial/current.json.
