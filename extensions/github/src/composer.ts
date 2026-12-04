import { ICONS } from "./icons";
import { claudePromptUrl, codexAppUrl, treqAgentUrl } from "./links";
import { type CodeAt, codePrompt } from "./prompt";

export type Provider = "claude" | "codex" | "treq";

/** What a prompt is about, and how to build it from what the user types. */
export type Target = {
  repo: string;
  /** The branch to start on; `null` for the repository's home. */
  branch: string | null;
  /** Shown in the composer and the buttons' names, e.g. `src/a.rs:4`. */
  label: string;
  /** Names the target's draft. */
  key: string;
  /** The prompt stands without typed text (e.g. "address this comment"). */
  optional?: boolean;
  prompt: (text: string) => string;
};

/** `chrome.storage.local`: the last agent sent to, and drafts. */
export type Memory = {
  get(key: string): Promise<string | undefined>;
  set(key: string, value: string | null): Promise<void>;
};

const forget: Memory = { get: async () => undefined, set: async () => {} };

const AGENTS: Record<
  Provider,
  { label: string; url: (t: Target, prompt: string) => string }
> = {
  claude: { label: "Claude", url: (t, p) => claudePromptUrl(t.repo, p) },
  codex: { label: "Codex", url: (_, p) => codexAppUrl(p) },
  treq: { label: "Treq", url: (t, p) => treqAgentUrl(t.repo, t.branch, p) },
};

/** Opens a web link in a new tab and an app link (`treq://`, `codex://`) in place. */
export function openUrl(url: string): void {
  if (url.startsWith("https:")) window.open(url, "_blank", "noopener");
  else location.href = url;
}

const SEND_HINT = /Mac|iPhone|iPad/.test(navigator.platform)
  ? "⌘ + Enter"
  : "Ctrl + Enter";

/** Lines of a file: their prompt starts with the file, line numbers and code. */
export function codeTarget(at: CodeAt): Target {
  const [first, last] = [at.lines[0].line, at.lines[at.lines.length - 1].line];
  const label = `${at.path}:${first === last ? first : `${first}-${last}`}`;
  return {
    repo: at.repo,
    branch: at.ref,
    label,
    key: `${at.repo}@${at.ref}:${label}`,
    prompt: (text) => codePrompt(at, text),
  };
}

/**
 * Icon buttons per agent (beside a hovered line, or placed in the page),
 * and the composer one opens under them, laid out like the desktop app's.
 * Drawn over the page, so GitHub's re-renders leave it alone.
 */
export class Composer {
  readonly root: HTMLElement;
  private composing = false;

  constructor(
    private doc: Document,
    private open_: (url: string) => void = openUrl,
    public providers: Provider[] = ["treq"],
    private memory: Memory = forget,
  ) {
    this.root = doc.createElement("div");
    this.root.className = "treq-line";
  }

  /** Shows the buttons for `target`, drawn at `box`; null hides them. Ignored while composing. */
  hover(target: Target | null, box: DOMRect | null): void {
    if (this.composing) return;
    this.root.replaceChildren();
    if (!target || !box) return;
    const bar = this.place(
      this.bar(target, () => box),
      box.top,
      box.right,
    );
    this.mount(bar);
  }

  /** Icon buttons for `target` to put in the page; each opens the composer under them. */
  icons(target: Target): HTMLElement {
    const bar = this.bar(target, () => bar.getBoundingClientRect());
    bar.classList.add("treq-icons--inline");
    return bar;
  }

  /** Opens the composer for `target` under `box`, with `provider`, else the last one sent to. */
  async open(
    provider: Provider | null,
    target: Target,
    box: DOMRect,
  ): Promise<void> {
    const chosen = provider ?? (await this.lastAgent());
    const input = this.compose(chosen, target, box);
    const draft = await this.memory.get(`draft:${target.key}`);
    if (draft && !input.value && input.isConnected) {
      input.value = draft;
      input.dispatchEvent(new Event("input"));
    }
  }

  private bar(target: Target, where: () => DOMRect): HTMLElement {
    const bar = this.el("div", "treq-line__icons");
    for (const provider of this.providers) {
      const { label } = AGENTS[provider];
      const button = this.el("button", "treq-line__icon");
      button.type = "button";
      button.innerHTML = ICONS[provider];
      button.dataset.tip = `Prompt ${label}`;
      button.setAttribute(
        "aria-label",
        `Prompt ${label} about ${target.label}`,
      );
      button.addEventListener("click", (event) => {
        event.preventDefault();
        event.stopPropagation();
        this.open(provider, target, where());
      });
      bar.append(button);
    }
    return bar;
  }

  private async lastAgent(): Promise<Provider> {
    const last = (await this.memory.get("agent")) as Provider | undefined;
    return last && this.providers.includes(last)
      ? last
      : this.providers[this.providers.length - 1];
  }

  private compose(
    initial: Provider,
    target: Target,
    box: DOMRect,
  ): HTMLTextAreaElement {
    let provider = initial;
    const draftKey = `draft:${target.key}`;
    this.root.replaceChildren();
    this.composing = true;
    const panel = this.place(
      this.el("div", "treq-composer"),
      box.bottom,
      box.right,
    );
    const input = this.el("textarea");
    const context = this.el("span", "treq-composer__context");
    context.textContent = target.label;
    // The agent: pressing it switches to the next one shown.
    const agent = this.el("button", "treq-composer__agent");
    agent.type = "button";
    agent.dataset.tip = "Switch agent";
    const send = this.el("button", "treq-composer__send");
    send.type = "button";
    send.innerHTML = ICONS.send;
    send.dataset.tip = SEND_HINT;
    send.setAttribute("aria-label", "Send");

    const showAgent = () => {
      const { label } = AGENTS[provider];
      agent.innerHTML = ICONS[provider];
      agent.append(label);
      agent.setAttribute("aria-label", `Agent: ${label}`);
      input.placeholder = target.optional
        ? `Add instructions for ${label} (optional)`
        : `Ask ${label} about ${target.label}`;
      input.setAttribute("aria-label", `Prompt for ${label}`);
    };
    const update = () => {
      send.disabled = !target.optional && !input.value.trim();
    };
    const submit = () => {
      const text = input.value.trim();
      if (!text && !target.optional) return;
      this.open_(AGENTS[provider].url(target, target.prompt(text)));
      this.memory.set("agent", provider);
      this.memory.set(draftKey, null);
      this.close();
    };
    agent.addEventListener("click", () => {
      const shown = this.providers.includes(provider)
        ? this.providers
        : [provider];
      provider = shown[(shown.indexOf(provider) + 1) % shown.length];
      showAgent();
      input.focus();
    });
    input.addEventListener("input", () => {
      update();
      this.memory.set(draftKey, input.value.trim() ? input.value : null);
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Escape") this.close();
      if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
        event.preventDefault();
        submit();
      }
    });
    send.addEventListener("click", submit);

    showAgent();
    update();
    const actions = this.el("div", "treq-composer__actions");
    actions.append(agent, send);
    const footer = this.el("div", "treq-composer__footer");
    footer.append(context, actions);
    panel.append(input, footer);
    this.mount(panel);
    // Opened near the window's bottom (the floating links): above its anchor.
    const view = this.doc.defaultView;
    const height = panel.getBoundingClientRect().height;
    if (view && height && box.bottom + height > view.innerHeight) {
      panel.style.top = `${box.top - height - 8 + view.scrollY}px`;
    }
    input.focus();
    return input;
  }

  private close(): void {
    this.composing = false;
    this.root.replaceChildren();
  }

  private el<K extends keyof HTMLElementTagNameMap>(
    tag: K,
    className = "",
  ): HTMLElementTagNameMap[K] {
    const el = this.doc.createElement(tag);
    el.className = className;
    return el;
  }

  /** Right-aligns `el` at `right`, `top` px down the viewport, in page coordinates. */
  private place<T extends HTMLElement>(el: T, top: number, right: number): T {
    const view = this.doc.defaultView;
    el.style.top = `${top + (view?.scrollY ?? 0)}px`;
    el.style.right = `${(this.doc.documentElement.clientWidth || right) - right - (view?.scrollX ?? 0)}px`;
    return el;
  }

  private mount(el: HTMLElement): void {
    this.root.append(el);
    if (!this.root.isConnected) this.doc.body.append(this.root);
  }
}
