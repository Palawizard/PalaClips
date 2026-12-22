import { describe, expect, test } from "vitest";
import { endsLastCapture } from "./captureEnd.ts";

describe("end of a capture", () => {
  test("a_new_capture_or_a_stop_ends_the_last_one", () => {
    const screen = { width: 1920, height: 1080, refresh_hz: 60 };
    expect(
      endsLastCapture({
        type: "capture_started",
        source: { code: "source_primary_screen", params: {} },
        width: 1920,
        height: 1080,
        fps: 60,
        source_mode: screen,
        tracks: [],
      }),
    ).toBe(true);
    expect(endsLastCapture({ type: "state_changed", state: "idle" })).toBe(true);
  });

  test("a_recording_goes_on_with_the_same_capture", () => {
    expect(endsLastCapture({ type: "state_changed", state: "recording" })).toBe(false);
    expect(endsLastCapture({ type: "state_changed", state: "replay_armed" })).toBe(false);
    expect(endsLastCapture({ type: "tracks_renamed", tracks: [] })).toBe(false);
  });
});
