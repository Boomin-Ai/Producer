import { describe, expect, it } from "vitest";
import {
  dedupeSeatRows,
  isModSourceId,
  modSourceIdsFor,
  modSourceLabel,
  seatRoleLabel,
  sourceIdsFor,
  wantedModSourceIds,
  wantedSourceIds,
} from "../guest/src/participants";

const guest = (id: string, grants?: Record<string, boolean>) => ({ id, render_url: "https://x/render", grants, monitor: false });
const seat = (id: string, uid: string, grants: Record<string, boolean>, extra: Record<string, unknown> = {}) => ({
  id,
  render_url: "https://x/render",
  monitor: true,
  producer_ref: `monitor:${uid}`,
  display_name: "Jamie · monitor",
  grants: { "media.return_feed": true, ...grants },
  state: "admitted",
  ...extra,
});

describe("mod source ids", () => {
  it("are their own prefix, never a guest id", () => {
    const ids = modSourceIdsFor("0123456789abcdef");
    expect(ids).toEqual({ camera: "mod-01234567", screen: "mod-01234567-screen" });
    expect(isModSourceId(ids.camera)).toBe(true);
    expect(isModSourceId(ids.screen)).toBe(true);
    expect(isModSourceId(sourceIdsFor("0123456789abcdef").camera)).toBe(false);
  });
  it("label: '<name> — mod camera' / '— mod screen'", () => {
    const s = seat("s1", "u1", { "media.camera": true });
    expect(modSourceLabel(s, "camera")).toBe("Jamie — mod camera");
    expect(modSourceLabel(s, "screen")).toBe("Jamie — mod screen");
  });
});

describe("wantedSourceIds vs wantedModSourceIds", () => {
  const g = guest("g1");
  const gScreen = guest("g2", { "media.camera": true, "media.mic": true, "media.screen": true, "media.return_feed": true });
  const sCam = seat("s1", "u1", { "media.camera": true });
  const sMic = seat("s2", "u2", { "media.mic": true });
  const sScr = seat("s3", "u3", { "media.screen": true });
  const sAll = seat("s4", "u4", { "media.camera": true, "media.mic": true, "media.screen": true });
  const sNone = seat("s5", "u5", {});

  it("guest sources: guests only — a seat with media is NOT a guest source", () => {
    const w = wantedSourceIds([g, gScreen, sCam, sScr, sAll, sNone]);
    expect([...w.keys()].sort()).toEqual(["guest-g1", "guest-g2", "guest-g2-screen"]);
    for (const k of w.keys()) expect(isModSourceId(k)).toBe(false);
  });
  it("mod sources: camera page for camera OR mic, screen page for media.screen; nothing for a bare monitor or a guest", () => {
    const w = wantedModSourceIds([g, gScreen, sCam, sMic, sScr, sAll, sNone]);
    expect([...w.keys()].sort()).toEqual(["mod-member-u1", "mod-member-u2", "mod-member-u3-screen", "mod-member-u4", "mod-member-u4-screen"]);
    expect(w.get("mod-member-u1")).toMatchObject({ seat: sCam, track: "camera" });
    expect(w.get("mod-member-u3-screen")).toMatchObject({ seat: sScr, track: "screen" });
    expect(w.has("mod-member-u5")).toBe(false);
    expect(w.has("mod-g1")).toBe(false);
  });
  it("preserves a member's source identity when its session changes", () => {
    expect(modSourceIdsFor("old-session", "monitor:member-123")).toEqual(modSourceIdsFor("new-session", "monitor:member-123"));
    expect(modSourceIdsFor("old-session", "monitor:member-123")).not.toEqual(modSourceIdsFor("new-session", "monitor:other-member"));
  });
  it("the two sets never overlap", () => {
    const rows = [g, gScreen, sCam, sAll];
    const a = new Set(wantedSourceIds(rows).keys());
    for (const k of wantedModSourceIds(rows).keys()) expect(a.has(k)).toBe(false);
  });
});

describe("dedupeSeatRows — one row per (room, member)", () => {
  it("hides ended / left rows and keeps the newest accepted row per user", () => {
    const old = seat("s-old", "u1", { "media.camera": true }, { joined_at: "2026-09-05T10:00:00Z" });
    const gone = seat("s-gone", "u1", {}, { state: "left", render_url: null, joined_at: "2026-09-05T10:30:00Z" });
    const fresh = seat("s-new", "u1", {}, { joined_at: "2026-09-05T11:00:00Z" });
    const other = seat("s-o", "u2", {}, { joined_at: "2026-09-05T09:00:00Z" });
    const out = dedupeSeatRows([gone, old, fresh, other, guest("g1")]);
    expect(out.map((r) => r.id)).toEqual(["s-new", "s-o"]);
  });
  it("a row with a render url beats one without, whatever the clock says", () => {
    const noUrl = seat("s-a", "u1", {}, { render_url: null, joined_at: "2026-09-05T12:00:00Z" });
    const withUrl = seat("s-b", "u1", {}, { joined_at: "2026-09-05T11:00:00Z" });
    expect(dedupeSeatRows([noUrl, withUrl]).map((r) => r.id)).toEqual(["s-b"]);
  });
  it("rows without a user fall back to producer_ref, then the row id", () => {
    const a = { id: "a", monitor: true, producer_ref: "Producer @ x", state: "admitted" };
    const b = { id: "b", monitor: true, producer_ref: "Producer @ x", state: "admitted", joined_at: "2026-09-05T12:00:00Z" };
    const c = { id: "c", monitor: true, state: "admitted" };
    expect(dedupeSeatRows([a, b, c]).map((r) => r.id)).toEqual(["b", "c"]);
  });
  it("never lists a non-monitor", () => {
    expect(dedupeSeatRows([guest("g1")])).toEqual([]);
  });
});

describe("seatRoleLabel — read from truth, never Host by default", () => {
  const s = seat("s1", "u1", {});
  const grantRow = (uid: string, room_role: string, grant_role = "editor") => ({ room_role, grant_role, member: { id: "m", role: "viewer", type: "collaborator" }, user: { id: uid } });
  it("a room grant wins: manager / mod / viewer", () => {
    expect(seatRoleLabel({ seat: s, grants: [grantRow("u1", "manager", "admin")], members: [] })).toBe("Manager");
    expect(seatRoleLabel({ seat: s, grants: [grantRow("u1", "mod")], members: [] })).toBe("Mod");
    expect(seatRoleLabel({ seat: s, grants: [grantRow("u1", "viewer", "viewer")], members: [] })).toBe("Viewer");
  });
  it("no grant: a team member at editor+ is the brand's host standing", () => {
    expect(seatRoleLabel({ seat: s, grants: [], members: [{ user_id: "u1", type: "team", role: "editor" }] })).toBe("Host");
    expect(seatRoleLabel({ seat: s, grants: null, members: [{ user_id: "u1", type: "team", role: "owner" }] })).toBe("Host");
    expect(seatRoleLabel({ seat: s, grants: null, members: [{ user_id: "u1", type: "team", role: "viewer" }] })).toBe("Viewer");
    expect(seatRoleLabel({ seat: s, grants: null, members: [{ user_id: "u1", type: "collaborator", role: "editor" }] })).toBe("Viewer");
  });
  it("unknown seat → Viewer, never Host", () => {
    expect(seatRoleLabel({ seat: s, grants: null, members: null })).toBe("Viewer");
    expect(seatRoleLabel({ seat: { monitor: true }, grants: null, members: null })).toBe("Viewer");
    expect(seatRoleLabel({ seat: s, grants: [grantRow("u9", "manager")], members: [{ user_id: "u9", type: "team", role: "owner" }] })).toBe("Viewer");
  });
});
