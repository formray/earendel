import type { PatchSettings } from "@/contract";
import { api, errorText, toast, useStore } from "@/state/store";

/** Saves chat settings through v1 at once; shows the change before the answer and undoes it on refusal. */
export async function saveSettings(p: PatchSettings) {
  const before = useStore.getState().settings;
  if (before) useStore.setState({ settings: { ...before, ...(p as object) } as typeof before });
  try {
    useStore.setState({ settings: await api().patchSettings(p) });
  } catch (e) {
    useStore.setState({ settings: before });
    toast(errorText(e));
  }
}
