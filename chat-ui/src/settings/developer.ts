import { useEffect, useState } from "react";
import { api, errorText } from "@/state/store";
import { isMissingRoute, obj } from "./host";

// The developer job's engine (today's «One-plan-per-round development», Advanced): the host's
// developer-settings.json through `GET/PATCH /developer-settings` (contract 1.19.0, session 2), never kept
// in the browser. `engine` is "tools" unless the host reads "plan". Turning it on or off gives Arc no more
// room, so nothing waits for the app's confirmation.

export const DEVELOPER_PATH = "/developer-settings";

const onePlan = (raw: unknown) => obj(raw).engine === "plan";

/** The engine as a job reads it: true for one plan per round, null when the host cannot say. */
export async function readOnePlan(): Promise<boolean | null> {
  try {
    return onePlan(await api().request<unknown>("GET", DEVELOPER_PATH));
  } catch {
    return null;
  }
}

/** Saves the engine; the host's answer, or why it was not saved. */
export async function writeOnePlan(on: boolean): Promise<{ saved: boolean | null; reason: string | null }> {
  try {
    return { saved: onePlan(await api().request<unknown>("PATCH", DEVELOPER_PATH, { engine: on ? "plan" : "tools" })), reason: null };
  } catch (e) {
    return { saved: null, reason: errorText(e) };
  }
}

export type OnePlanState = { on?: boolean; missing: boolean; error?: string };

/** The switch's state from the host; `missing` on a host without the route. */
export function useOnePlan() {
  const [state, setState] = useState<OnePlanState>({ missing: false });
  useEffect(() => {
    let live = true;
    api()
      .request<unknown>("GET", DEVELOPER_PATH)
      .then((v) => live && setState({ on: onePlan(v), missing: false }))
      .catch((e) => live && setState({ missing: isMissingRoute(e), error: isMissingRoute(e) ? undefined : errorText(e) }));
    return () => {
      live = false;
    };
  }, []);
  /** Shows the change at once; back to before when the host did not save it. Returns why, or null. */
  const set = async (on: boolean): Promise<string | null> => {
    const before = state.on;
    setState((s) => ({ ...s, on }));
    const r = await writeOnePlan(on);
    setState((s) => ({ ...s, on: r.saved ?? before }));
    return r.reason;
  };
  return { ...state, set };
}
