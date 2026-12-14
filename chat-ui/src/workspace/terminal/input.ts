/**
 * Sends a shell's keystrokes in order, one request at a time: what is typed while a request is on
 * the way goes together in the next one, so fast typing and pastes neither reorder nor flood.
 */
export function inputSender(send: (data: string) => Promise<unknown>) {
  let pending = "";
  let busy = false;
  const flush = async () => {
    busy = true;
    while (pending) {
      const data = pending;
      pending = "";
      try {
        await send(data);
      } catch {
        // A refused write means the shell is gone; its stream says so.
      }
    }
    busy = false;
  };
  return (data: string) => {
    pending += data;
    if (!busy) void flush();
  };
}
