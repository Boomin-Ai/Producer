#!/usr/bin/env node
import { join, resolve } from "node:path";
import { readFile, writeFile, unlink, rename, mkdir, rmdir, lstat } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";
import { pathToFileURL } from "node:url";

export async function transact(room, request, timeout = 10000) {
  const session = await readFile(join(room, ".agent-session"), "utf8");
  if (!/^[a-f0-9-]{36}$/.test(session) || (request && request.expected?.session !== session))
    throw Error("Session changed. Inspect again.");
  const base = join(room, ".agent-" + session);
  if (!(await lstat(base)).isDirectory()) throw Error("Missing local session");
  const file = name => join(base, name);
  const body = request ? JSON.stringify(request) : "inspect";
  if (Buffer.byteLength(body) > 1048576) throw Error("Request too large");
  await mkdir(file("lock"));
  let pending = false;
  try {
    await writeFile(file("pending"), body, {flag:"wx", mode:0o600});
    await rename(file("pending"), file("request"));
    pending = true;
    const deadline = Date.now()+timeout;
    do {
      await sleep(60);
      let data;
      try { data = await readFile(file("reply"),"utf8"); }
      catch (err) { if (err.code === "ENOENT") continue; throw err; }
      await unlink(file("reply"));
      pending = false;
      const value = JSON.parse(data);
      if (value.error) throw Error(value.error);
      return value;
    } while (Date.now()<deadline);
    try { await unlink(file("request")); pending = false; }
    catch { throw Error("Outcome unknown. Reopen the test room and inspect before retrying."); }
    throw Error("No active listener. Request withdrawn.");
  } finally {
    if (!pending) await rmdir(file("lock"));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const [cmd,room,state,ops] = process.argv.slice(2);
    const json = async path => JSON.parse(await readFile(path,"utf8"));
    if (!room || !(cmd==="inspect" && !state || (cmd==="apply" || cmd==="preview") && state && ops))
      throw Error("Usage: live.mjs inspect ROOM | preview|apply ROOM state.json ops.json");
    const request = cmd==="inspect" ? null : {expected:(await json(state)).expected,operations:await json(ops),preview:cmd==="preview"};
    console.log(JSON.stringify(await transact(room,request)));
  } catch (e) { console.error(e.message); process.exitCode=1; }
}
