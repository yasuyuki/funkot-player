export type ObservationInput = {
  visible: boolean;
  phase: string;
  paused: boolean;
  auditioning: boolean;
  skipPending: boolean;
};

export type ObservationSchedule = {
  pollMs: number | null;
  tickMs: number | null;
};

export function observationSchedule(input: ObservationInput): ObservationSchedule {
  if (!input.visible) return { pollMs: null, tickMs: null };
  if (
    input.skipPending ||
    input.auditioning ||
    input.phase === "starting" ||
    input.phase === "stalled" ||
    input.phase === "disconnected"
  ) {
    return { pollMs: 500, tickMs: null };
  }
  if (input.phase === "playing" && !input.paused) {
    return { pollMs: 2000, tickMs: 1000 };
  }
  return { pollMs: 5000, tickMs: null };
}
