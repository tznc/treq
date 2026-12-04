import { beforeEach, describe, expect, it, vi } from "vitest";
import { Composer, codeTarget, type Memory, type Target } from "./composer";

const at = {
  repo: "tznc/treq",
  ref: "main",
  path: "src/a.rs",
  lines: [
    { line: 10, text: "a" },
    { line: 11, text: "b" },
  ],
};
const box = { top: 100, bottom: 120, left: 10, right: 500 } as DOMRect;

/** `chrome.storage.local` in memory. */
function memory(): Memory & { saved: Map<string, string> } {
  const saved = new Map<string, string>();
  return {
    saved,
    get: async (key) => saved.get(key),
    set: async (key, value) => {
      if (value === null) saved.delete(key);
      else saved.set(key, value);
    },
  };
}
const settle = () => new Promise((r) => setTimeout(r, 0));

describe("Composer", () => {
  let open: ReturnType<typeof vi.fn>;
  beforeEach(() => {
    document.body.innerHTML = "";
    open = vi.fn();
  });

  const icons = () => [
    ...document.querySelectorAll<HTMLButtonElement>(".treq-line__icons button"),
  ];
  const input = () =>
    document.querySelector<HTMLTextAreaElement>(".treq-composer textarea")!;
  const send = () =>
    document.querySelector<HTMLButtonElement>(".treq-composer__send")!;
  const agent = () =>
    document.querySelector<HTMLButtonElement>(".treq-composer__agent")!;
  const type = (text: string) => {
    input().value = text;
    input().dispatchEvent(new Event("input"));
  };
  const key = (init: KeyboardEventInit) =>
    input().dispatchEvent(new KeyboardEvent("keydown", init));

  it("shows an icon button with a tooltip per provider on a hovered line", () => {
    new Composer(document, open, ["claude", "treq"]).hover(codeTarget(at), box);
    expect(
      icons().map((b) => [
        b.getAttribute("aria-label"),
        b.dataset.tip,
        !!b.querySelector("svg"),
      ]),
    ).toEqual([
      ["Prompt Claude about src/a.rs:10-11", "Prompt Claude", true],
      ["Prompt Treq about src/a.rs:10-11", "Prompt Treq", true],
    ]);
  });

  it("shows only Treq by default", () => {
    new Composer(document, open).hover(codeTarget(at), box);
    expect(icons().map((b) => b.dataset.tip)).toEqual(["Prompt Treq"]);
  });

  it("opens a composer naming the lines, agent and a send button", () => {
    new Composer(document, open).hover(codeTarget(at), box);
    icons()[0].click();
    expect(document.querySelector(".treq-line__icons")).toBeNull();
    expect(input().getAttribute("aria-label")).toBe("Prompt for Treq");
    expect(document.querySelector(".treq-composer__context")?.textContent).toBe(
      "src/a.rs:10-11",
    );
    expect(agent().textContent).toBe("Treq");
    expect(send().getAttribute("aria-label")).toBe("Send");
    expect(send().disabled).toBe(true);
    type("why?");
    expect(send().disabled).toBe(false);
  });

  it("sends the prompt with its code on Cmd or Ctrl + Enter", () => {
    const ui = new Composer(document, open, ["codex", "treq"]);
    ui.hover(codeTarget(at), box);
    icons()[1].click();
    type("why?");
    key({ key: "Enter" });
    expect(open).not.toHaveBeenCalled();
    key({ key: "Enter", metaKey: true });
    expect(open).toHaveBeenCalledWith(
      `treq://agent/start?repo=tznc%2Ftreq&branch=main&prompt=${encodeURIComponent("src/a.rs:10-11 (tznc/treq@main)\n```\n10  a\n11  b\n```\n\nwhy?")}`,
    );
    expect(document.querySelector(".treq-composer")).toBeNull();
    ui.hover(codeTarget(at), box);
    icons()[0].click();
    type("go");
    key({ key: "Enter", ctrlKey: true });
    expect(open).toHaveBeenLastCalledWith(
      expect.stringMatching(/^codex:\/\/new\?prompt=/),
    );
  });

  it("sends with the send button, never an empty prompt unless the target stands alone", () => {
    const ui = new Composer(document, open);
    ui.hover(codeTarget(at), box);
    icons()[0].click();
    type("   ");
    key({ key: "Enter", metaKey: true });
    expect(open).not.toHaveBeenCalled();
    type("go");
    send().click();
    expect(open).toHaveBeenCalledTimes(1);

    const fix: Target = {
      repo: "tznc/treq",
      branch: null,
      label: "review on src/a.rs:4",
      key: "review:1",
      optional: true,
      prompt: (text) => `Address it.${text ? ` ${text}` : ""}`,
    };
    ui.open("treq", fix, box);
    expect(send().disabled).toBe(false);
    send().click();
    expect(open).toHaveBeenLastCalledWith(
      "treq://agent/start?repo=tznc%2Ftreq&prompt=Address%20it.",
    );
  });

  it("closes on Escape and keeps a composer open while hovering other lines", () => {
    const ui = new Composer(document, open);
    ui.hover(codeTarget(at), box);
    icons()[0].click();
    ui.hover(null, null);
    expect(input()).not.toBeNull();
    key({ key: "Escape" });
    expect(document.querySelector(".treq-composer")).toBeNull();
    ui.hover(codeTarget(at), box);
    ui.hover(null, null);
    expect(icons()).toHaveLength(0);
  });

  it("puts icon buttons in the page that open the composer under them", () => {
    const ui = new Composer(document, open, ["claude", "treq"]);
    const bar = ui.icons(codeTarget(at));
    document.body.append(bar);
    expect(bar.classList.contains("treq-icons--inline")).toBe(true);
    bar.querySelectorAll("button")[0].click();
    expect(agent().textContent).toBe("Claude");
  });

  it("switches agent from the composer and remembers the last one sent", async () => {
    const mem = memory();
    const ui = new Composer(document, open, ["claude", "codex", "treq"], mem);
    ui.open("treq", codeTarget(at), box);
    agent().click();
    expect(agent().textContent).toBe("Claude");
    expect(input().getAttribute("aria-label")).toBe("Prompt for Claude");
    type("why?");
    send().click();
    expect(open).toHaveBeenLastCalledWith(
      expect.stringMatching(/^https:\/\/claude\.ai\/code\?/),
    );
    await settle();
    expect(mem.saved.get("agent")).toBe("claude");
    await ui.open(null, codeTarget(at), box);
    expect(agent().textContent).toBe("Claude");
  });

  it("keeps a draft until it is sent", async () => {
    const mem = memory();
    const ui = new Composer(document, open, ["treq"], mem);
    await ui.open("treq", codeTarget(at), box);
    type("half a thought");
    key({ key: "Escape" });
    await settle();
    await ui.open("treq", codeTarget(at), box);
    expect(input().value).toBe("half a thought");
    expect(send().disabled).toBe(false);
    send().click();
    await settle();
    expect([...mem.saved.keys()].some((k) => k.startsWith("draft:"))).toBe(
      false,
    );
  });
});
