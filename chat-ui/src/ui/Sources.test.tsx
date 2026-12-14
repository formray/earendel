import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { onCommand } from "@/frame/shell";
import { currentRoute, navigate } from "@/state/route";
import { displayTitle, sourcesOf, type AnswerSource } from "@/state/sources";
import { useStore } from "@/state/store";
import { Markdown } from "./Markdown";
import { SourcesRow } from "./Sources";

const sources: AnswerSource[] = [
  { index: 1, kind: "file", attachment_id: "a1", title: "notes.txt" },
  { index: 2, kind: "chat", conversation_id: "c7", title: "Greeter" },
  {
    index: 3,
    kind: "chat",
    conversation_id: "c8",
    title: "A very long chat title about the trip to Lisbon",
  },
];

describe("an answer's [n] (protocol 1.38.0, files 1.42.0), as today's citation chips", () => {
  afterEach(() => {
    cleanup();
    navigate(null);
  });

  it("draws each [n] that names a source as a chip with its title; code, links and an [n] naming none keep their brackets", () => {
    render(
      <Markdown
        text={
          "The word is heliotrope [1]. Greeter says hello [2][3].\n\n`a[1]` and [9] stay.\n\n```\nx = y[1]\n```"
        }
        sources={sources}
      />,
    );
    expect(
      screen.getByRole("button", { name: "View source: notes.txt" })
        .textContent,
    ).toBe("notes.txt");
    expect(
      screen.getByRole("button", { name: "Greeter +1 more sources" })
        .textContent,
    ).toBe("Greeter +1");
    expect(screen.getByText("a[1]")).toBeTruthy();
    expect(document.body.textContent).toContain("[9] stay.");
    expect(document.querySelector("pre")?.textContent).toContain("x = y[1]");
  });

  it("an answer without sources is drawn as written", () => {
    render(<Markdown text="Plain [1] text." />);
    expect(screen.queryByRole("button")).toBeNull();
    expect(document.body.textContent).toContain("Plain [1] text.");
  });

  it("a chat source opens that chat; the others of [n, m] open from the chip's list", async () => {
    render(<Markdown text="See [2, 3]." sources={sources} />);
    fireEvent.click(
      screen.getByRole("button", { name: "Greeter +1 more sources" }),
    );
    fireEvent.click(
      await screen.findByRole("button", {
        name: "View source: A very long chat title about the trip to Lisbon",
      }),
    );
    expect(currentRoute()).toBe("c8");
  });

  it("a file source opens the file as its card does: the side panel when it can, else a preview here", async () => {
    const opened = vi.fn();
    const off = onCommand("open-attachment", opened);
    render(<Markdown text="The word [1]." sources={sources} />);
    fireEvent.click(
      screen.getByRole("button", { name: "View source: notes.txt" }),
    );
    expect(opened).toHaveBeenCalledWith("a1");
    off();
    cleanup();
    useStore.setState({
      api: {
        contentUrl: (id: string) => `/c/${id}`,
        attachment: () =>
          Promise.resolve({
            id: "a1",
            name: "notes.txt",
            media_type: "text/plain",
            size: 30,
          }),
      } as unknown as ChatApi,
      attachments: {},
    });
    render(
      <Tooltip.Provider>
        <Markdown text="The word [1]." sources={sources} />
      </Tooltip.Provider>,
    );
    fireEvent.click(
      screen.getByRole("button", { name: "View source: notes.txt" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "notes.txt" })).toBeTruthy(),
    );
  });

  it("under the answer, «N Sources» lists them by number; one opens as its chip does", () => {
    render(<SourcesRow sources={sources} messageId="m1" />);
    const toggle = screen.getByRole("button", { name: "Toggle 3 sources" });
    expect(toggle.textContent).toBe("3 Sources");
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const rows = screen.getAllByRole("button", { name: /^View source:/ });
    expect(rows.map((r) => r.textContent)).toEqual([
      "1notes.txt",
      "2Greeter",
      "3A very long chat title about the trip to Lisbon",
    ]);
    fireEvent.click(rows[1]!);
    expect(currentRoute()).toBe("c7");
  });

  it("a source with passages (1.45.0) opens today's citation dialog: what was read, in order; its title opens the source", async () => {
    const opened = vi.fn();
    const off = onCommand("open-attachment", opened);
    const read: AnswerSource[] = [
      {
        ...sources[0]!,
        passages: [
          "The word is **heliotrope**.\n\n\n\nChosen in Lisbon.",
          "Porto has azulejo.",
        ],
      },
    ];
    render(
      <Tooltip.Provider>
        <Markdown text="The word [1]." sources={read} />
      </Tooltip.Provider>,
    );
    fireEvent.click(
      screen.getByRole("button", { name: "View source: notes.txt" }),
    );
    const dialog = await screen.findByRole("dialog", { name: "notes.txt" });
    expect(opened).not.toHaveBeenCalled();
    expect(dialog.querySelectorAll("strong")[0]?.textContent).toBe(
      "heliotrope",
    );
    expect(dialog.textContent).toMatch(
      /ContentThe word is heliotrope\.\nChosen in Lisbon\.ContentPorto has azulejo\.$/,
    );
    expect(screen.getAllByText("Content")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "notes.txt" }));
    expect(opened).toHaveBeenCalledWith("a1");
    expect(screen.queryByRole("dialog")).toBeNull();
    off();
  });

  it("a «#» knowledge source (1.48.0) shows what was read of it; its title is not a link (Open WebUI's knowledge opens in Open WebUI)", async () => {
    const read: AnswerSource[] = [
      { index: 1, kind: "knowledge", knowledge_kind: "collection", knowledge_id: "kb1", title: "Warehouses", passages: ["W1 is Milan.", "W2 is Turin."] },
    ];
    render(
      <Tooltip.Provider>
        <Markdown text="Codes [1]." sources={read} />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "View source: Warehouses" }));
    const dialog = await screen.findByRole("dialog", { name: "Warehouses" });
    expect(dialog.textContent).toMatch(/ContentW1 is Milan\.ContentW2 is Turin\.$/);
    expect(screen.queryByRole("button", { name: "Warehouses" })).toBeNull();
  });

  it("a web page source (1.49.0) shows what was read; its title opens the page in the browser, and without passages its chip does", async () => {
    const opened = vi.spyOn(window, "open").mockImplementation(() => null);
    const read: AnswerSource[] = [
      { index: 1, kind: "web", url: "https://example.com/", title: "Example Domain", passages: ["This domain is for use in examples."] },
      { index: 2, kind: "web", url: "https://example.org/", title: "Example Org" },
    ];
    render(
      <Tooltip.Provider>
        <Markdown text="Examples [1] and [2]." sources={read} />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "View source: Example Domain" }));
    const dialog = await screen.findByRole("dialog", { name: "Example Domain" });
    expect(dialog.textContent).toContain("This domain is for use in examples.");
    fireEvent.click(screen.getByRole("button", { name: "Example Domain" }));
    expect(opened).toHaveBeenLastCalledWith("https://example.com/", "_blank", "noopener");
    fireEvent.click(screen.getByRole("button", { name: "View source: Example Org" }));
    expect(opened).toHaveBeenLastCalledWith("https://example.org/", "_blank", "noopener");
    opened.mockRestore();
  });

  it("a long passage shows its first 10,000 characters until «Show all»; a chat source's title opens the chat", async () => {
    const long = "a".repeat(10_005) + "END";
    render(
      <Tooltip.Provider>
        <SourcesRow
          sources={[{ ...sources[1]!, passages: [long] }]}
          messageId="m1"
        />
      </Tooltip.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Toggle 1 source" }));
    fireEvent.click(
      screen.getByRole("button", { name: "View source: Greeter" }),
    );
    const dialog = await screen.findByRole("dialog", { name: "Greeter" });
    expect(dialog.textContent).not.toContain("END");
    fireEvent.click(
      screen.getByRole("button", { name: "Show all (10,008 characters)" }),
    );
    expect(dialog.textContent).toContain("END");
    fireEvent.click(screen.getByRole("button", { name: "Greeter" }));
    expect(currentRoute()).toBe("c7");
  });

  it("two sources under one number (an imported b17 answer: big.csv and small.csv both [1]) are both kept: the [1] names both, the list shows both", () => {
    const shared: AnswerSource[] = [
      { index: 1, kind: "file", attachment_id: "b", title: "big.csv" },
      { index: 1, kind: "file", attachment_id: "s", title: "small.csv" },
    ];
    const read = sourcesOf({
      parts: [{ type: "sources", sources: [...shared, shared[0]] }] as never,
    });
    expect(read.map((s) => s.title)).toEqual(["big.csv", "small.csv"]);
    render(<Markdown text="Both [1]." sources={read} />);
    expect(
      screen.getByRole("button", { name: "big.csv +1 more sources" }),
    ).toBeTruthy();
    cleanup();
    render(<SourcesRow sources={read} messageId="m1" />);
    fireEvent.click(screen.getByRole("button", { name: "Toggle 2 sources" }));
    expect(
      screen
        .getAllByRole("button", { name: /^View source:/ })
        .map((r) => r.textContent),
    ).toEqual(["1big.csv", "1small.csv"]);
  });

  it("reads the answer's sources part in order, the same value while its text grows; titles shorten as today's", () => {
    const part = { type: "sources", sources: [sources[1], sources[0]] };
    const a = sourcesOf({
      parts: [part, { type: "text", text: "a" }] as never,
    });
    const b = sourcesOf({
      parts: [part, { type: "text", text: "ab" }] as never,
    });
    expect(a.map((s) => s.index)).toEqual([1, 2]);
    expect(b).toBe(a);
    expect(
      sourcesOf({ parts: [{ type: "text", text: "x" }] as never }),
    ).toEqual([]);
    // 1.45.2: host steps (view_file, search_document) may come before the sources part.
    const step = {
      type: "tool_call",
      call_id: "search-document-a1",
      name: "search_document",
      status: "ok",
    };
    expect(
      sourcesOf({
        parts: [step, part, { type: "text", text: "abc" }] as never,
      }),
    ).toBe(a);
    expect(
      displayTitle("A very long chat title about the trip to Lisbon"),
    ).toBe("A very long cha... to Lisbon");
  });
});
