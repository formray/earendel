# rc.20 live use: a game made by Arc (2026-12-12)

Build 0.6.0-rc.20 7b8151c2c, installed in /Applications. Model Qwen4 35B-A3B Q8, reasoning High, open terminal level.
Two requests typed into the native chat as a person would: an 8-bit cyberpunk game (17:58–19:07), then a
top-down three.js cyberpunk game (19:25, three rounds: 19:25–20:28, 20:32–20:49, from 21:26). The founder stopped the
exercise at 22:30 («non ce la stiamo facendo»); the recordings and video material were not kept. This file records the
defects seen, with the evidence read at the time. Nothing here is fixed yet.

## Earendel defects

1. **A view_image call waited 4 min 22 s on the OCR helper, idle.** 20:05:48–20:10:10. `earendel-media ocr` sat at 0 % CPU;
   a `sample` showed it inside `VNExecuteBlock` waiting on an ANE semaphore (`ANEServicesThreadStart`), and the host thread
   in `earendel_media::ocr_image_bytes` → `Child::wait`. The OCR had been warmed at app start («OCR warmed in 48.7 s»,
   task-loop.log written 17:49), so this was not the cold compile. Killing the helper let the job go on; the same image read again took 6 s. The limit is
   `OCR_COLD_SECONDS + 1` = 301 s (`host/crates/media/src/lib.rs:170`), sized for the cold compile, so a warm hang costs
   five minutes of a job. (Said wrongly in chat at the time as «no limit».)
2. **The job stopped at the 80-step limit just before delivering** (round 1, 20:28): «it used all the steps a job can
   take». The founder's rule is that no time cap cuts a slow model's job; a step cap is a different limit with the same
   effect here. For the founder to decide; not changed.
3. **The final checks ran while the job's last command was still running**: the stopped card lists about 20 lines
   «syntax check: no — workspace_busy» and «project tests: no — workspace_busy»; the command (`npm run build && node
   tools/shots.mjs`) was killed with -9 at the same instant (journal seq 473–475).
4. **The chat view did not update** after sending the round-2 message: only the round-1 card and an empty area were shown
   while Arc worked and after it delivered, until View › Reload (20:52). On first launch of rc.20 the window was blank
   for more than 2 minutes until View › Reload.
5. **The delivery card says «1 command ended with an error»** while the command shown printed pass 21 / fail 0 three
   times (8-bit job); round 2 says «2 commands ended with an error», one of them Arc's own `sleep 50` killed at the end.
6. **«Starting work» appears three times** at the start of a job (card, live line, composer chip;
   `chat-ui/src/state/blocks.ts:105`). Reported by Giuseppe with a screenshot.
7. **The delivered game kept playing sound** with the browser panel not visible; Giuseppe heard it. A WebKit content
   process started at 19:07:19 (the delivery) was the one stopped; that it was the source was not confirmed.

## Model behaviour (Qwen4 35B-A3B, for LEARNINGS)

- 8-bit game: 21 Node tests passed while the real screen was almost black, the player and pedestrians not visible and
  the menu over the logo. The tests teleported the player; Arc's own note said no full human playthrough.
- Three.js game: after being told to look at real screenshots it produced a readable neon city, missions, shop,
  save/load; checked by Claude with real key presses (no state writes): walking, car, bike, DATA DROP, BLACKWALL hack,
  a shop purchase and save/reload worked. NEON CHASE was close to unwinnable (interceptor spawned 60–140 m away, the
  job failed at 150 m, player must start on foot; 1 win in 12 tries) and could not be retried after a failure (the
  escaped car stayed in the world). In 2 of the tries the job failed at once with no earlier chase; cause not found.
- Round 3 (chase fix): code edited in 10 minutes, then about 45 minutes rewriting and rerunning its own play script
  (8 launches, each followed by `sleep` 60–180 s), at step 65 of 80 at 22:24 without delivering.
