import { describe, expect, it } from "vitest";
import { failureOf } from "./failure";

const ENGINE = /engine isn't running/;

describe("a failed answer says why in a sentence; the host's code only goes under Details", () => {
  it("the engine is down and the host sent «ValueError: local_model_failed» (its 503): the engine sentence, the code kept", () => {
    const f = failureOf("ValueError: local_model_failed", true);
    expect(f.text).toMatch(ENGINE);
    expect(f.code).toBe("ValueError: local_model_failed");
  });

  it("a refused connection is the engine being down, whatever the status says", () => {
    expect(failureOf("OSError: [Errno 61] Connection refused", false).text).toMatch(ENGINE);
  });

  it("no error text at all while the engine is down: the engine sentence, no empty Details", () => {
    expect(failureOf(null, true)).toEqual({ text: expect.stringMatching(ENGINE), code: null });
  });

  it.each([
    ["ValueError: local_model_failed", /stopped with an error/],
    ["TimeoutError: local_model_timeout", /took too long/],
    ["ValueError: local_model_truncated", /cut off/],
    ["ValueError: local_model_incomplete", /cut off/],
    ["ValueError: local_model_invalid", /could not be read/],
    ["ValueError: invalid_upstream_response", /could not be read/],
    ["ValueError: model_output_too_large", /too long to keep/],
    ["ValueError: model_repeating", /repeating itself/],
    ["ValueError: engine_silent", /stopped responding/],
    ["ValueError: thinking_budget", /thinking time/],
    ["ValueError: project_context_too_large", /too long for the model/],
    ["cloud_response_limit", /answer length/],
    ["cloud_auth", /denied access/],
    ["cloud_credit", /credit/],
    ["cloud_rate_limit", /usage limit/],
    ["cloud_unavailable", /unavailable/],
    ["cloud_rejected", /rejected/],
    ["cloud_budget", /daily budget/],
    ["cloud_not_sent", /could not be sent/],
    ["local_model_unreachable", ENGINE],
  ])("engine up, %s: its own sentence, never the code", (raw, sentence) => {
    const f = failureOf(raw, false);
    expect(f.text).toMatch(sentence);
    expect(f.text).not.toContain(raw);
    expect(f.code).toBe(raw);
  });

  it("a code nobody gave a sentence yet: the plain «Arc could not answer.», the code under Details", () => {
    expect(failureOf("ValueError: some_new_code", false)).toEqual({ text: "Arc could not answer.", code: "ValueError: some_new_code" });
  });

  it("a broken turn («turn: …») is technical: the generic sentence, the text under Details", () => {
    expect(failureOf("turn: stream closed", false)).toEqual({ text: "Arc could not answer.", code: "turn: stream closed" });
  });

  it.each(["UnicodeEncodeError: 'ascii' codec can't encode", "object: callback failed", "ValueError: invalid literal for int() with base 10: 'x'"])(
    "the host's rarer technical texts (%s): the generic sentence, the text under Details",
    (raw) => expect(failureOf(raw, false)).toEqual({ text: "Arc could not answer.", code: raw }),
  );

  it("the engine refused the connection («OSError: 61 Connect call failed»): the engine sentence", () => {
    expect(failureOf("OSError: 61 Connect call failed ('127.0.0.1', 11434)", false).text).toMatch(ENGINE);
  });

  it("a sentence the host wrote for the person is shown as it is, with no Details", () => {
    const said = "Earendel restarted while Arc was answering. Send the message again.";
    expect(failureOf(said, false)).toEqual({ text: said, code: null });
  });
});
