import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Job } from "@/contract";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { onCommand } from "@/frame/shell";
import { setViewMode } from "@/state/viewMode";
import { setPref } from "@/settings/prefs";
import { deliveredThreeJsGame as real } from "./fixtures/deliveredThreeJsGame";
import { JobCard } from "./JobCard";

const PAGE = "0123456789abcdef0123456789abcdef";
const job = (status: Job["status"]): Job => ({
  id: "j1", conversation_id: "c1", message_id: "a1", project: "greeter", project_dir: "/p/greeter", status, started_at: Date.now(),
  progress: { phase: "checking", checks_completed: 3, checks_passed: 2, checks_failed: 1 }, steps: [], changes: [],
});

function show(j: Job) {
  useStore.setState({ conv: null, app: { ...emptyApp(), jobs: { j1: j } } });
  render(<JobCard jobId="j1" approvals={[]} files={[]} />);
}

describe("job card in the Advanced view (N1.12)", () => {
  afterEach(() => {
    cleanup();
    setViewMode("simple");
  });

  it("adds how the checks went while the job runs, only in Advanced", () => {
    show(job("running"));
    expect(screen.queryByText(/Checks:/)).toBeNull();
    act(() => setViewMode("advanced"));
    expect(screen.getByText("Checks: 2 passed, 1 failed")).toBeTruthy();
  });

  it("leaves it out once the job has ended", () => {
    setViewMode("advanced");
    show(job("delivered"));
    expect(screen.queryByText(/Checks:/)).toBeNull();
  });
});

describe("job card after an undo (C1)", () => {
  afterEach(cleanup);

  it("says «Undone» instead of how the job ended, until a redo", () => {
    const delivered: Job = { ...job("delivered"), delivery: { summary: "Added a --json flag.", files: [], commands: [], checks: [] } };
    show({ ...delivered, undone: true });
    expect(screen.getByText("Undone")).toBeTruthy();
    expect(screen.queryByText("Delivered")).toBeNull();
    cleanup();
    show(delivered);
    expect(screen.getByText("Delivered")).toBeTruthy();
    expect(screen.queryByText("Undone")).toBeNull();
  });
});

describe("job card of a job stopped at a limit (1.58.0, study 2026-12-09 point 6)", () => {
  afterEach(() => {
    cleanup();
    useStore.setState({ settings: { language: "en" } as never });
  });
  const stopped = (limit: string | undefined, headline: string): Job => ({
    ...job("delivered"),
    delivery: { headline, summary: "", files: [], commands: [], checks: [], limit },
  });

  it("says it stopped and at which limit, never «Delivered», in English and Italian", () => {
    const head = "I stopped at the job's turn limit before finishing: here are the files as they are, with what ran.";
    for (const [lang, turns, time, other] of [
      ["en", "Stopped at the turn limit", "Stopped at the time limit", "Stopped before finishing"],
      ["it", "Fermato al limite dei turni", "Fermato al limite di tempo", "Fermato prima di finire"],
    ] as const) {
      useStore.setState({ settings: { language: lang } as never });
      show(stopped("turn_limit", head));
      expect(screen.getByText(turns)).toBeTruthy();
      expect(screen.queryByText(lang === "en" ? "Delivered" : "Consegnato")).toBeNull();
      expect(screen.getByText(head)).toBeTruthy();
      cleanup();
      show(stopped("time_limit", head));
      expect(screen.getByText(time)).toBeTruthy();
      cleanup();
      show(stopped("no_progress", head));
      expect(screen.getByText(other)).toBeTruthy();
      cleanup();
    }
  });

  it("a job that finished still says «Delivered»", () => {
    show(stopped(undefined, "Done. It's a project in Python."));
    expect(screen.getByText("Delivered")).toBeTruthy();
    expect(screen.queryByText(/^Stopped/)).toBeNull();
  });
});

describe("job card: the delivery's page and the review (N7.5)", () => {
  afterEach(cleanup);
  const ended: Job = {
    ...job("delivered"),
    changes: [{ path: "index.html", change: "added", diff: "+<h1>Hi</h1>", diff_truncated: false }],
    delivery: { summary: "Done.", files: [], commands: [], checks: [], open_url: `/earendel/artifacts/${PAGE}/live` },
  };

  it("«Review or undo…» on an ended job's changes asks for that job's review; not while it runs", () => {
    const undo = vi.fn();
    const off = onCommand("undo-job", undo);
    show(ended);
    fireEvent.click(screen.getByRole("button", { name: "Review or undo…" }));
    expect(undo).toHaveBeenCalledWith("j1");
    cleanup();
    show({ ...ended, status: "running", delivery: undefined });
    expect(screen.queryByRole("button", { name: "Review or undo…" })).toBeNull();
    off();
  });

  it("«Open the delivered page» posts the host's route and opens the served page in the Browser panel", async () => {
    const request = vi.fn(() => Promise.resolve({ url: "http://127.0.0.1:52011/x/index.html" }));
    const open = vi.fn();
    const off = onCommand("open-url", open);
    show(ended);
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
    fireEvent.click(screen.getByRole("button", { name: "Open the delivered page" }));
    await vi.waitFor(() => expect(open).toHaveBeenCalledWith("http://127.0.0.1:52011/x/index.html"));
    expect(request).toHaveBeenCalledWith("POST", `/artifacts/${PAGE}/live`);
    off();
  });

  it("a link to the project's own server on this Mac opens the same live preview, at the same path; others stay links", async () => {
    const request = vi.fn(() => Promise.resolve({ url: "http://127.0.0.1:52011/s3cr3t/index.html" }));
    const open = vi.fn();
    const off = onCommand("open-url", open);
    show({
      ...ended,
      delivery: {
        ...ended.delivery!,
        summary: "Opened with `open http://127.0.0.1:8123`: see [the game](http://127.0.0.1:8123/) or [the docs](https://threejs.org/docs/).",
        how_to_run: "npm start, then open http://localhost:8123/levels/2.html",
      },
    });
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
    fireEvent.click(screen.getByRole("button", { name: /^What Arc did/ }));
    fireEvent.click(screen.getByRole("link", { name: "the game" }));
    await vi.waitFor(() => expect(open).toHaveBeenCalledWith("http://127.0.0.1:52011/s3cr3t/index.html"));
    fireEvent.click(screen.getByRole("link", { name: "http://localhost:8123/levels/2.html" }));
    await vi.waitFor(() => expect(open).toHaveBeenLastCalledWith("http://127.0.0.1:52011/s3cr3t/levels/2.html"));
    expect(request).toHaveBeenCalledTimes(2);
    // A site on the internet is an ordinary link.
    const docs = screen.getByRole("link", { name: "the docs" });
    expect(fireEvent.click(docs)).toBe(true);
    expect(open).toHaveBeenCalledTimes(2);
    off();
  });
});

describe("a finished job's report as 0.5's: the result on top, the rest in one closed row", () => {
  afterEach(() => {
    cleanup();
    setPref("EarendelTranscriptView", "reasoning");
  });
  const api = { contentUrl: (id: string) => `/content/${id}`, host: () => ({ request: vi.fn() }) } as unknown as ChatApi;
  const showReal = () => {
    useStore.setState({ api, conv: null, app: { ...emptyApp(), jobs: { j1: real } } });
    return render(<JobCard jobId="j1" approvals={[]} files={[]} />);
  };

  it("Giuseppe's three.js delivery: on top only the result, Open, the facts, the zip and Review or undo", () => {
    const { container } = showReal();
    expect(screen.getByText(/^NEON HORIZON — piccolo gioco three\.js con estetica vaporwave:/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open the delivered page" }).textContent).toBe("Open");
    expect(screen.getByText(/^some commands ran in the Mac's open terminal/)).toBeTruthy();
    expect(screen.getByText(/^Cosa Arc non ha eseguito:/)).toBeTruthy();
    expect(screen.getByText("progetto.zip")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Review or undo…" })).toBeTruthy();
    const row = screen.getByRole("button", { name: "What Arc did · 15 steps · 13 min 59 s" });
    expect(row.getAttribute("aria-expanded")).toBe("false");
    // Everything else waits in the closed row.
    for (const hidden of [/Raccogli gli orbi/, /^How to run it$/, /^Changed 6 files$/, /^Progetto: verifico gli artefatti\.$/, /node_check main\.js/, /What ran/]) {
      expect(screen.queryByText(hidden)).toBeNull();
    }
    fireEvent.click(row);
    expect(row.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText(/Raccogli gli orbi ottaedrici ciano/)).toBeTruthy();
    expect(screen.getByText("How to run it")).toBeTruthy();
    expect(screen.getByText(/^npm start e apri/)).toBeTruthy();
    expect(screen.getAllByText("node_check main.js").length).toBeGreaterThanOrEqual(2); // the command and the check
    expect(screen.getByText(/added 1 package, and audited/)).toBeTruthy(); // a command's output
    expect(screen.getByText("Changed 6 files")).toBeTruthy();
    expect(screen.getByText("Progetto: verifico gli artefatti.")).toBeTruthy();
    // After delivery no step looks like it is still waiting.
    expect(container.querySelector(".lucide-circle-dot")).toBeNull();
  });

  it("the Detailed view shows the row open, as 0.5's did", () => {
    setPref("EarendelTranscriptView", "detailed");
    showReal();
    expect(screen.getByRole("button", { name: /^What Arc did · 15 steps/ }).getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("How to run it")).toBeTruthy();
  });

  it("with the host's sentence (1.54.0) it leads, as 0.5's «Fatto. …», and Arc's own words wait in the row", () => {
    const headline = "Fatto. È una pagina web: si apre da sola nel browser accanto alla chat; «Apri» la riapre, e la trovi anche in Artifacts.";
    useStore.setState({ api, conv: null, app: { ...emptyApp(), jobs: { j1: { ...real, delivery: { ...real.delivery!, headline } } } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    expect(screen.getByText(headline)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open the delivered page" })).toBeTruthy();
    expect(screen.getByText(/^some commands ran in the Mac's open terminal/)).toBeTruthy();
    expect(screen.queryByText(/NEON HORIZON/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^What Arc did · 15 steps/ }));
    expect(screen.getByText(/^NEON HORIZON — piccolo gioco three\.js con estetica vaporwave:/)).toBeTruthy();
    expect(screen.getByText(/Raccogli gli orbi ottaedrici ciano/)).toBeTruthy();
  });

  it("a short summary under the host's sentence still shows in the row", () => {
    useStore.setState({ api, conv: null, app: { ...emptyApp(), jobs: { j1: { ...real, delivery: { ...real.delivery!, headline: "Fatto. È un progetto in Python.", summary: "Pagina pronta" } } } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    expect(screen.queryByText("Pagina pronta")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^What Arc did · 15 steps/ }));
    expect(screen.getByText("Pagina pronta")).toBeTruthy();
  });

  it("a run-only job's answer is under the host's sentence, as 0.5's, and the row does not repeat it (C4)", () => {
    const answer = "Result: 7 passed, 0 failed.";
    const delivery = { ...real.delivery!, headline: `Done.\n\n${answer}`, summary: answer };
    useStore.setState({ api, conv: null, app: { ...emptyApp(), jobs: { j1: { ...real, delivery } } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    expect(screen.getByText(answer)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^What Arc did · 15 steps/ }));
    expect(screen.getAllByText(answer)).toHaveLength(1);
  });

  it("a run-only answer that ends in a list shows the list once (C4)", () => {
    const answer = "Two tests failed:\n\n- parse_empty\n- parse_unicode";
    const delivery = { ...real.delivery!, checks: [], commands: [], headline: `Done.\n\n${answer}`, summary: answer };
    useStore.setState({ api, conv: null, app: { ...emptyApp(), jobs: { j1: { ...real, delivery } } } });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    expect(screen.getAllByText("parse_empty")).toHaveLength(1);
  });

  it("a failed check and a command that failed stay on top", () => {
    const d = real.delivery!;
    useStore.setState({
      api,
      conv: null,
      app: {
        ...emptyApp(),
        jobs: { j1: { ...real, delivery: { ...d, checks: [...d.checks, { name: "npm test", ok: false, detail: "2 failed" }], commands: [...d.commands, { command: "npm run build", exit_code: 1 }] } } },
      },
    });
    render(<JobCard jobId="j1" approvals={[]} files={[]} />);
    expect(screen.getByText(/npm test/)).toBeTruthy();
    expect(screen.getByText("1 command ended with an error")).toBeTruthy();
  });
});

describe("job card: command outcomes and printed test results", () => {
  afterEach(() => {
    cleanup();
    useStore.setState({ settings: { language: "en" } as never });
  });

  // sandbox::exec can stop a test runner after its final summary. The delivery retains the
  // negative process status, but neither the stop reason nor the result inferred by the sandbox.
  it.each(["# pass 21\n# fail 0", "# pass 20\n# fail 1"])("reports an abnormal stop without judging the printed summary %s", (output) => {
    const run = { command: "node --test", output, exit_code: -9 };
    show({ ...job("delivered"), delivery: { summary: "Done.", files: [], checks: [], commands: [run], runs: [run] } });
    expect(screen.queryByText(/command.*ended with an error/)).toBeNull();
    const block = screen.getByRole("figure", { name: "A run after the last change" });
    expect(block.textContent).toContain(output);
    expect(block.textContent).toContain("No normal exit (status -9)");
    expect(screen.getAllByText("No normal exit (status -9)")).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: /^What Arc did/ }));
    expect(screen.queryByText("exit -9")).toBeNull();
  });

  it("names the failed command even when a different command printed a passing suite", () => {
    const good = { command: "node --test", output: "# pass 21\n# fail 0", exit_code: 0 };
    const commands = [good, { command: "sleep 50", exit_code: -9 }, { command: "npm run build", exit_code: 2 }, { command: "not started", exit_code: null }, { command: "no code" }];
    show({ ...job("delivered"), delivery: { summary: "Done.", files: [], checks: [], commands, runs: [good] } });
    expect(screen.getByText("1 command ended with an error")).toBeTruthy();
    expect(screen.getByText("npm run build").closest("li")?.textContent).toContain("exit 2");
    expect(screen.getByText("sleep 50").closest("li")?.textContent).toContain("No normal exit (status -9)");
    expect(screen.queryByText("not started")).toBeNull();
    expect(screen.queryByText("no code")).toBeNull();
    expect(screen.getByRole("figure").textContent).toContain("exit 0");
  });

  it("keeps a failed check and a command error visible even beside a successful run", () => {
    const run = { command: "node --test", output: "# pass 21\n# fail 0", exit_code: 0 };
    const commands = [{ command: "node --test", exit_code: 1 }, { command: "npm run build", exit_code: 2 }];
    show({ ...job("delivered"), delivery: { summary: "Done.", files: [], checks: [{ name: "host check", ok: false }], commands, runs: [run] } });
    expect(screen.getByText("host check")).toBeTruthy();
    expect(screen.getByText("2 commands ended with an error")).toBeTruthy();
    expect(screen.getByText("node --test").closest("li")?.textContent).toContain("exit 1");
    expect(screen.getByRole("figure").textContent).toContain("exit 0");
  });

  it("reports a negative fallback status in Italian without guessing a signal", () => {
    useStore.setState({ settings: { language: "it" } as never });
    show({ ...job("delivered"), delivery: { summary: "Fatto.", files: [], checks: [], commands: [{ command: "make", exit_code: -1 }] } });
    expect(screen.getByText("Uscita anomala (stato -1)")).toBeTruthy();
    expect(screen.queryByText(/comando.*errore/)).toBeNull();
  });
});

describe("job card header in a narrow chat (B5)", () => {
  afterEach(cleanup);

  it("keeps the time and the state on one line each: they never wrap a word per line", () => {
    // Walk 2026-12-09: in a narrow card «4 min 03 s» went one word per line.
    const started = Date.now() - 243_000;
    show({ ...job("delivered"), started_at: started, finished_at: started + 243_000 });
    for (const text of ["4 min 03 s", "Delivered"]) {
      const el = screen.getByText(text);
      expect(el.className).toContain("whitespace-nowrap");
      expect(el.className).toContain("shrink-0");
    }
  });
});

describe("job card: the model's reasoning (B13)", () => {
  afterEach(() => {
    cleanup();
    setPref("EarendelTranscriptView", "normal");
  });
  const thought = (seq: number, status: "running" | "ok", title: string, detail: string) =>
    ({ seq, at: Date.now(), kind: "thinking", title, detail, status }) as Job["steps"][number];
  const working: Job = {
    ...job("running"),
    steps: [
      thought(1, "ok", "The page needs a grid.", "The page needs a grid. Then a header."),
      { seq: 2, at: Date.now(), kind: "note", title: "Wrote index.html", status: "ok" },
      thought(3, "running", "Now the tests.", "Now the tests. They check the header."),
    ],
  };

  it("shows each turn's reasoning as the chat shows an answer's: its first sentence, folded in Normal", () => {
    show(working);
    expect(screen.getByText("Reasoning")).toBeTruthy(); // the turn under way
    expect(screen.getByText("Thought")).toBeTruthy(); // the turn before
    expect(screen.getByText("The page needs a grid.")).toBeTruthy();
    expect(screen.queryByText("Now the tests. They check the header.")).toBeNull();
    fireEvent.click(screen.getByText("Reasoning"));
    expect(screen.getByText("Now the tests. They check the header.")).toBeTruthy();
    expect(screen.getByText("Wrote index.html")).toBeTruthy();
  });

  it("opens it in the Detailed view, and a reasoning left running ends with the job", () => {
    setPref("EarendelTranscriptView", "detailed");
    show({ ...working, status: "stopped" });
    expect(screen.getByText("The page needs a grid. Then a header.")).toBeTruthy();
    expect(screen.getByText("Now the tests. They check the header.")).toBeTruthy();
    expect(screen.queryByText("Thinking")).toBeNull();
    expect(screen.queryByText("Reasoning")).toBeNull();
  });
});

describe("job card: «Changed N files +X −Y» is the whole change (1.57.0)", () => {
  afterEach(cleanup);
  // rc.17 walk, 2026-12-09: 41 files showed «+12 −0», the 12 diffs kept for display, where the files held 45 lines.
  const many: Job["changes"] = [
    ...Array.from({ length: 15 }, (_, i) => ({ path: `part${String(i).padStart(2, "0")}.txt`, change: "added" as const, diff: i < 12 ? "+a\n+b\n+c\n" : undefined, diff_truncated: i >= 12, plus: 3, minus: 0 })),
    { path: "app.js", change: "modified", diff_truncated: true, plus: 1, minus: 1 },
  ];
  const totals = () => {
    const header = screen.getByText("Changed 16 files").closest("button")!;
    return [...header.querySelectorAll("span.font-mono")].map((s) => s.textContent);
  };

  it("sums the host's counts of every file, beyond the diffs kept", () => {
    show({ ...job("running"), changes: many });
    expect(totals()).toEqual(["+46", "−1"]);
  });

  it("each file shows its own counts, also without a diff", () => {
    show({ ...job("running"), changes: many });
    if (!screen.queryByText("app.js")) fireEvent.click(screen.getByText("Changed 16 files"));
    const row = screen.getByText("app.js").closest("button")!;
    expect(row.textContent).toContain("+1 −1");
  });

  it("while the counts are not known and a diff is cut, it gives no total rather than a wrong one", () => {
    show({ ...job("running"), changes: many.map(({ plus: _p, minus: _m, ...c }) => c) });
    expect(totals()).toEqual([]);
  });

  it("with every diff whole and no counts yet, the diffs give the total", () => {
    show({ ...job("running"), changes: [{ path: "a.txt", change: "added", diff: "+a\n+b\n", diff_truncated: false }, { path: "b.txt", change: "added", diff: "+c\n", diff_truncated: false }] });
    expect(screen.getByText("Changed 2 files").closest("button")!.textContent).toContain("+3");
  });
});

describe("job card: a delivered program's output on its face (1.59.0, rc.18 gate point 9)", () => {
  afterEach(cleanup);
  // «…mostrami l'output»: the job's run printed a table, and the card showed it only inside «What Arc did».
  const table = ["Livello    Righe", "---------  -----", ...Array.from({ length: 16 }, (_, i) => `LIV${String(i).padStart(2, "0")}          ${i}`), "Totale       120"];
  const delivered = (run?: { command: string; output: string }): Job => ({
    ...job("delivered"),
    finished_at: Date.now(),
    delivery: { headline: "Done. It is a command-line program in Python.", summary: "Counted the log.", files: [], commands: [], checks: [], ...(run ? { run } : {}) },
  });

  it("shows the command and the first lines with the row closed, the rest one click away", () => {
    show(delivered({ command: "python3 conteggio_log.py esempio.log", output: table.join("\n") }));
    expect(screen.getByRole("button", { name: /^What Arc did/ }).getAttribute("aria-expanded")).toBe("false");
    const block = screen.getByRole("figure", { name: "What the run printed" });
    expect(block.textContent).toContain("$ python3 conteggio_log.py esempio.log");
    expect(block.textContent).toContain("Livello    Righe"); // columns as printed
    expect(block.textContent).toContain("LIV11");
    expect(block.textContent).not.toContain("LIV12");
    fireEvent.click(screen.getByRole("button", { name: "Show all (5 more lines)" }));
    expect(block.textContent).toContain("Totale       120");
    expect(screen.queryByRole("button", { name: /^Show all/ })).toBeNull();
  });

  it("a short output shows whole, with no button", () => {
    show(delivered({ command: "python3 saluta.py", output: "Ciao!" }));
    expect(screen.getByRole("figure", { name: "What the run printed" }).textContent).toContain("Ciao!");
    expect(screen.queryByRole("button", { name: /^Show all/ })).toBeNull();
  });

  it("shows nothing when the run printed nothing, or no run was quoted", () => {
    show(delivered({ command: "python3 quiet.py", output: "  \n" }));
    expect(screen.queryByRole("figure", { name: "What the run printed" })).toBeNull();
    cleanup();
    show(delivered());
    expect(screen.queryByRole("figure", { name: "What the run printed" })).toBeNull();
  });
});

describe("job card: the runs after the last edit, open on its face (1.61.0, G2, founder 2026-12-10)", () => {
  afterEach(cleanup);
  // «All runs open, at most 5, as Hermes»: each distinct command run after the last edit with its last
  // lines, all visible; past 5, the rest folded under «What ran».
  const runs = (n: number) => Array.from({ length: n }, (_, i) => ({ command: `python3 app.py ${i + 1}`, output: `out ${i + 1}`, exit_code: i === 1 ? 2 : 0 }));
  const delivered = (list: { command: string; output: string; exit_code?: number }[], run?: { command: string; output: string }): Job => ({
    ...job("delivered"),
    finished_at: Date.now(),
    delivery: { headline: "Done.", summary: "Built it.", files: [], commands: [], checks: [], runs: list, ...(run ? { run } : {}) },
  });
  const blocks = () => screen.queryAllByRole("figure", { name: "A run after the last change" });

  it("shows up to 5 runs open, each with its command, its lines and how it ended", () => {
    show(delivered(runs(3)));
    expect(blocks().map((b) => b.textContent)).toEqual(["$ python3 app.py 1exit 0\nout 1", "$ python3 app.py 2exit 2\nout 2", "$ python3 app.py 3exit 0\nout 3"]);
    expect(screen.queryByRole("button", { name: /^What ran: / })).toBeNull();
  });

  it("past 5, the rest fold under one row that opens them", () => {
    show(delivered(runs(7)));
    expect(blocks()).toHaveLength(5);
    const more = screen.getByRole("button", { name: "What ran: 2 more" });
    expect(more.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(more);
    expect(blocks()).toHaveLength(7);
    expect(blocks()[6]!.textContent).toContain("$ python3 app.py 7");
  });

  it("a run the delivery already quotes is not shown twice", () => {
    show(delivered(runs(2), { command: "python3 app.py 1", output: "out 1" }));
    expect(screen.getAllByRole("figure", { name: "What the run printed" })).toHaveLength(1);
    expect(blocks().map((b) => b.textContent)).toEqual(["$ python3 app.py 2exit 2\nout 2"]);
  });

  it("a run that printed nothing still shows its command and how it ended", () => {
    show(delivered([{ command: "python3 -m py_compile app.py", output: "", exit_code: 0 }]));
    expect(blocks().map((b) => b.textContent)).toEqual(["$ python3 -m py_compile app.pyexit 0"]);
  });
});
