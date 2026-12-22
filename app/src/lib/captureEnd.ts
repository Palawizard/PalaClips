import type { EngineEvent } from "./ipc.ts";

// A replay that starts again says so with its new capture: "idle" only comes when it stops.
export function endsLastCapture(event: EngineEvent): boolean {
  return event.type === "capture_started" || (event.type === "state_changed" && event.state === "idle");
}
