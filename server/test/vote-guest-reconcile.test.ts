import { describe, expect, it } from "vitest";
import { guestReconcileIds, wantedSourceIds } from "../guest/src/participants";

describe("the vote bar overlay and the guest reconcile", () => {
  const items = [
    { id: "guest-aaaaaaaa", kind: "guest" },
    { id: "overlay-vote01", kind: "overlay" },
    { id: "mod-bbbbbbbb", kind: "mod" },
    { id: "window-cccccc", kind: "window" },
  ];
  it("only guest-kind items are the roster's to add or remove", () => {
    const present = guestReconcileIds(items);
    expect([...present]).toEqual(["guest-aaaaaaaa"]);
    expect(present.has("overlay-vote01")).toBe(false);
  });
  it("wantedSourceIds never names an overlay id", () => {
    const wanted = wantedSourceIds([
      { id: "dddddddd-0000-4000-8000-000000000000", render_url: "https://x/y", kind: "guest", grants: ["media.camera"] } as never,
    ]);
    for (const id of wanted.keys()) expect(id.startsWith("overlay")).toBe(false);
    // a guest who left is removed; the closed-vote overlay is never on the list
    const present = guestReconcileIds(items);
    const doomed = [...present].filter((id) => !wanted.has(id));
    expect(doomed).toEqual(["guest-aaaaaaaa"]);
  });
});
