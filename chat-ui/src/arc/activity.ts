/**
 * What the page keeps of ArcActivity.swift (its checks in ArcActivityCheck.swift): the Mac kept awake
 * while Arc works, and whether quitting asks first. Arc's notices (job finished or failed, needs an
 * answer, approvals, the test) and the services' watch and recovery run in the shell (session 7,
 * core notices.rs and services.rs, ported from the same Swift), which keeps working when the page is
 * closed or broken: the page never posts a notice or restarts a service itself, or they would come twice.
 */

/**
 * `started`: Arc began working (keep the Mac awake). `fewer`: some turns ended while others go on.
 * `finished`: every turn ended (let the Mac sleep). `lost`: the host stopped answering while Arc
 * worked (let the Mac sleep without claiming a result).
 */
export type ArcActivityEvent = "started" | "fewer" | "finished" | "lost";

/** Running-work counts (null for a failed read) into start and finish events. */
export class ArcActivity {
  /** Reads that may fail in a row before running work counts as lost (about 15 s at 5 s each). */
  static readonly lostAfterFailures = 3;
  running = 0;
  private failures = 0;

  get busy() {
    return this.running > 0;
  }

  observe(now: number | null): ArcActivityEvent | null {
    if (now === null) {
      if (!this.busy) return null;
      if (++this.failures < ArcActivity.lostAfterFailures) return null;
      this.running = 0;
      this.failures = 0;
      return "lost";
    }
    this.failures = 0;
    const before = this.running;
    this.running = now;
    if (before === 0) return now > 0 ? "started" : null;
    if (now === 0) return "finished";
    return now < before ? "fewer" : null;
  }
}

/** Whether quitting asks first: every running turn ends with the app; «Restart now» does not ask. */
export function quitNeedsQuestion(runningTurns: number, relaunching: boolean) {
  return runningTurns > 0 && !relaunching;
}

/**
 * The shell's keep-awake (`keepAwake(on)` on session 7's bridge), under the person's
 * `keepMacAwakeWhileArcWorks` (6b's preference, `wantsAwake`). The caller feeds it how much Arc is
 * running (answers and jobs under way), or null when it could not tell.
 */
export class ArcKeepAwake {
  readonly activity = new ArcActivity();

  constructor(private readonly ports: { keepAwake: (on: boolean) => void; wantsAwake: () => boolean }) {}

  observe(running: number | null): ArcActivityEvent | null {
    const event = this.activity.observe(running);
    if (event === "started" && this.ports.wantsAwake()) this.ports.keepAwake(true);
    if (event === "finished" || event === "lost") this.ports.keepAwake(false);
    return event;
  }
}
