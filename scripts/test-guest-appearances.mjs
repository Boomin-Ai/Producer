import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import worker from "../site/_worker.js";

test("guest submission, delivery retry and private host decision", async (t) => {
  const origin = "https://producer.dev";
  const handle = "/attniscurrency";
  const path = "/api/guest-appearances" + handle;
  const sql = new DatabaseSync(":memory:");
  t.after(() => sql.close());
  sql.exec(
    await readFile(
      new URL("./site/guest-appearances.sql", import.meta.url),
      "utf8",
    ),
  );
  const env = {
    RESEND_API_KEY: "test",
    ATTN_GUEST_INBOX: "host@example.test",
    INQUIRIES: {
      prepare(query) {
        const stmt = sql.prepare(query);
        return {
          bind(...args) {
            return {
              first: () => stmt.get(...args),
              run: () => ({ meta: stmt.run(...args) }),
            };
          },
        };
      },
    },
  };
  let deliver = false,
    available = false;
  const outbound = [];
  t.mock.method(globalThis, "fetch", async (url, init) => {
    if (url === "https://api.boomin.ai/v1/connect/producer/attniscurrency") {
      return available
        ? Response.json({
            handle: "attniscurrency",
            name: "Claimed profile",
            sets: [],
          })
        : new Response(null, { status: 404 });
    }
    assert.equal(url, "https://api.resend.com/emails");
    outbound.push(JSON.parse(init.body));
    return new Response(null, { status: deliver ? 200 : 503 });
  });
  const get = (p) => worker.fetch(new Request(origin + p), env, {});
  const post = (p, form, headers = {}) => {
    const body = new URLSearchParams(form).toString();
    return worker.fetch(
      new Request(origin + p, {
        method: "POST",
        body,
        headers: {
          "Content-Type": "application/x-www-form-urlencoded",
          "Content-Length": String(body.length),
          Origin: origin,
          ...headers,
        },
      }),
      env,
      {},
    );
  };
  const landing = await get(handle);
  const html = await landing.text();
  assert.match(
    html,
    /og:title" content="Attention Is Currency with Kleveland Bishop"/,
  );
  assert.doesNotMatch(html, /host@example.test/);
  assert.match(html, /<audio controls/);
  const id = html.match(/name="id" value="([^"]+)"/)[1];
  const data = {
    id,
    name: "Alex",
    email: "alex@example.test",
    topic: "<New media>",
  };
  assert.equal(
    (await post(path, data, { Origin: "https://another.example" })).status,
    403,
  );
  assert.equal((await post(path, { ...data, email: "bad" })).status, 422);
  assert.equal((await post(path, data)).status, 503);
  deliver = true;
  assert.equal(
    (
      await post(path, data, {
        Origin: "null",
        "Sec-Fetch-Site": "same-origin",
      })
    ).status,
    303,
  );
  assert.equal((await post(path, data)).status, 303);
  assert.equal(outbound.length, 2);
  assert.deepEqual(outbound[1].to, ["host@example.test"]);
  assert.equal((await post(path, { ...data, topic: "Different" })).status, 409);
  assert.equal(
    sql.prepare("select count(*) n from guest_appearances").get().n,
    1,
  );
  const privatePath = new URL(outbound[1].text.split("\n").at(-1)).pathname;
  assert.equal((await get(path + "/review/" + "0".repeat(64))).status, 404);
  const review = await get(privatePath);
  assert.equal(review.headers.get("X-Robots-Tag"), "noindex, noarchive");
  assert.match(await review.text(), /&lt;New media&gt;/);
  assert.equal((await post(privatePath, { decision: "approved" })).status, 303);
  assert.equal((await post(privatePath, { decision: "approved" })).status, 303);
  assert.equal((await post(privatePath, { decision: "declined" })).status, 409);
  assert.match(
    await (await get(privatePath)).text(),
    /<strong>Approved<\/strong>/,
  );
  assert.equal((await get(path + "/received")).status, 200);
  for (let i = 0; i < 4; i++)
    assert.equal(
      (await post(path, { ...data, id: crypto.randomUUID() })).status,
      303,
    );
  assert.equal(
    (await post(path, { ...data, id: crypto.randomUUID() })).status,
    429,
  );
  available = true;
  assert.match(await (await get(handle)).text(), /<h1>Claimed profile<\/h1>/);
});
