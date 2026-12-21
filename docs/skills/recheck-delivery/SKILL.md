---
name: recheck-delivery
description: Recheck an edited app or CLI against the same real inputs, compare saved outputs with independent expectations, and repeat the check on the exact file or bundle intended for delivery.
---

# Recheck an edited delivery

Use this for a change to an existing runnable artifact. For a first version without a saved baseline, test against the request and record that the comparison is unavailable. Run only authorized local programs on disposable copies of inputs. Keep confidential data and captures out of the delivery.

## Establish the comparison

- Pick a case that exposes the requested change and a neighboring behavior that must stay intact. Define expected results from the request, an independent calculation or a trusted reference. Keep these expectations fixed while repairing a regression.
- Before editing, preserve a runnable copy or use an identified prior build. Record the version or digest, input digest, command or UI actions, and relevant environment. Keep captured output in a fresh directory per run. A previous edit snapshot may already include part of the change.
- Run the old artifact. Keep exit code, stdout, stderr and any exported files separately. Reopen exported files with an independent reader. For a UI, use normal controls, capture the same view at the same size, and check the resulting state. Record any missing baseline without recreating it from the candidate.

## Replay after changes

Rebuild after the last relevant edit. Repeat both cases on identical inputs with a clean output directory. Confirm a fresh output was written. Compare against expectations as well as against the previous result. A byte difference alone cannot establish improvement.

For small deterministic outputs, the included [comparison script](scripts/compare.mjs) uses Node.js and reads three files. Run it from the skill folder, substituting the actual paths.

```sh
node scripts/compare.mjs expected.txt before.txt after.txt
```

It prints lengths, SHA-256 digests, exact matches and the first differing byte (zero based). Exit 0 means the new output matches the expected file, 1 means a mismatch, and 2 means the comparison could not run. Check the program's own exit code separately. For images, generated archives or volatile metadata, inspect the relevant content or behavior independently. Avoid interpreting binary equality as a visual assessment.

If a case fails, inspect the first disagreement, make the smallest authorized correction, and replay every affected case. Preserve the failed observation. If repair is outside scope or a safe replay is unavailable, state the remaining discrepancy.

## Check the handoff

Open a fresh copy of the exact delivery outside the source tree, with only the files and dependencies intended for the recipient. Repeat the same actions from a clean working directory. Check for missing assets, stale builds and references to development paths. Record the delivered digest and the observed result for each case before the change, after it and on the delivery copy. Distinguish any unavailable check from observed behavior. Keep the final quality judgment with the person.
