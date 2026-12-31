import { expect, it } from "vitest";
import { bundledReleaseNotes, resolveNotesFor } from "@/lib/bundled-notes";

it("keeps current release notes out of a different update target", () => {
  const notes = bundledReleaseNotes()!;
  const latest = `${notes.version}-fixture`;
  const update = { ok: true, current: notes.version, latest, hasUpdate: true };
  expect(resolveNotesFor(update)).toBeNull();
  expect(resolveNotesFor({ ...update, notes })).toBeNull();
  expect(resolveNotesFor({ ...update, notes: { ...notes, version: latest } })?.version).toBe(latest);
  expect(resolveNotesFor({ ok: true, current: notes.version, hasUpdate: false })).toBe(notes);
});
